//! RIG-A3: marked, owned, disposable virtual disks.
//!
//! Every writable VM image is created exclusively inside a run directory with a
//! nonce marker at LBA 0 (bytes 0..64, inside the protective-MBR boot-code area that
//! GPT writers must preserve) and an immutable sidecar. A disk is only ever reopened
//! through the sidecar, so an unowned or substituted image is never written.

use crate::hashing::{hex, sha256_file};
use crate::qemu::argv::DriveSpec;
use crate::runroot::RunRoot;
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"ORIONLAB";
const MARKER_LEN: usize = 64;
const MAX_CANARY: u64 = 64 << 20;

/// What a lab disk is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskKind {
    /// Blank target that a test may format.
    Scratch,
    /// Filled with a deterministic pattern; any unrelated write is detectable.
    Canary,
}

impl DiskKind {
    fn name(self) -> &'static str {
        match self {
            DiskKind::Scratch => "scratch",
            DiskKind::Canary => "canary",
        }
    }
}

/// An owned lab disk. Holds an exclusive lock until dropped.
#[derive(Debug)]
pub struct LabDisk {
    path: PathBuf,
    lock: PathBuf,
    kind: DiskKind,
    size: u64,
    nonce: [u8; 16],
    seed: u64,
    name: String,
}

fn pattern_byte(seed: u64, offset: u64) -> u8 {
    // SplitMix64 over the 8-byte word index keeps the pattern cheap and position-dependent.
    let mut z = seed.wrapping_add((offset / 8).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    z.to_le_bytes()[(offset % 8) as usize]
}

fn marker(kind: DiskKind, nonce: &[u8; 16], size: u64) -> [u8; MARKER_LEN] {
    let mut m = [0u8; MARKER_LEN];
    m[..8].copy_from_slice(MAGIC);
    m[8..12].copy_from_slice(&1u32.to_le_bytes());
    m[12] = if kind == DiskKind::Scratch { 1 } else { 2 };
    m[16..32].copy_from_slice(nonce);
    m[32..40].copy_from_slice(&size.to_le_bytes());
    m
}

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("invalid disk name `{name}`"));
    }
    Ok(())
}

impl LabDisk {
    fn paths(run: &RunRoot, name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let d = run.sub("disks");
        (
            d.join(format!("{name}.img")),
            d.join(format!("{name}.disk.json")),
            d.join(format!("{name}.lock")),
        )
    }

    fn acquire(lock: &Path) -> Result<(), String> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock)
            .map_err(|e| format!("disk is in use or locked ({}): {e}", lock.display()))?;
        let _ = writeln!(f, "{}", std::process::id());
        Ok(())
    }

    /// Create a new disk. Fails if any file with the name already exists.
    pub fn create(
        run: &RunRoot,
        name: &str,
        size: u64,
        kind: DiskKind,
        seed: u64,
    ) -> Result<LabDisk, String> {
        check_name(name)?;
        if size < 4096 || !size.is_multiple_of(512) {
            return Err(format!(
                "disk size {size} must be a multiple of 512 and at least 4096"
            ));
        }
        if kind == DiskKind::Canary && size > MAX_CANARY {
            return Err("canary disks are limited to 64 MiB".into());
        }
        let (img, side, lock) = LabDisk::paths(run, name);
        run.confine(&img)?;
        LabDisk::acquire(&lock)?;
        let result = (|| -> Result<LabDisk, String> {
            let (_, mut f) =
                run.create_new_file(&Path::new("disks").join(format!("{name}.img")))?;
            f.set_len(size).map_err(|e| e.to_string())?;
            if kind == DiskKind::Canary {
                let mut off = 0u64;
                let mut buf = vec![0u8; 1 << 16];
                while off < size {
                    let n = buf.len().min((size - off) as usize);
                    for (i, b) in buf[..n].iter_mut().enumerate() {
                        *b = pattern_byte(seed, off + i as u64);
                    }
                    f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    off += n as u64;
                }
            }
            let mut nonce = [0u8; 16];
            nonce.copy_from_slice(&crate::util::random_bytes(16));
            f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
            f.write_all(&marker(kind, &nonce, size))
                .map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
            let meta = json!({
                "name": name, "kind": kind.name(), "size": size, "nonce": hex(&nonce), "seed": seed,
                "run_id": run.run_id(), "path": img.display().to_string(),
            });
            let mut sf = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&side)
                .map_err(|e| e.to_string())?;
            sf.write_all(
                serde_json::to_string_pretty(&meta)
                    .map_err(|e| e.to_string())?
                    .as_bytes(),
            )
            .map_err(|e| e.to_string())?;
            Ok(LabDisk {
                path: img.clone(),
                lock: lock.clone(),
                kind,
                size,
                nonce,
                seed,
                name: name.to_string(),
            })
        })();
        if result.is_err() {
            let _ = fs::remove_file(&lock);
        }
        result
    }

    /// Reopen an existing disk of this run (for example after a cold reboot).
    pub fn open(run: &RunRoot, name: &str) -> Result<LabDisk, String> {
        check_name(name)?;
        let (img, side, lock) = LabDisk::paths(run, name);
        run.confine(&img)?;
        let meta_text = fs::read_to_string(&side).map_err(|_| {
            format!(
                "{}: no ownership sidecar; refusing to use an unowned image",
                img.display()
            )
        })?;
        let meta: Value =
            serde_json::from_str(&meta_text).map_err(|e| format!("{}: {e}", side.display()))?;
        if meta["run_id"].as_str() != Some(run.run_id()) {
            return Err(format!(
                "{}: belongs to run {:?}, not {}",
                img.display(),
                meta["run_id"],
                run.run_id()
            ));
        }
        if meta["path"].as_str() != Some(&img.display().to_string()) {
            return Err(format!(
                "{}: recorded path {:?} differs (path substitution)",
                img.display(),
                meta["path"]
            ));
        }
        let kind = match meta["kind"].as_str() {
            Some("scratch") => DiskKind::Scratch,
            Some("canary") => DiskKind::Canary,
            other => return Err(format!("{}: unknown disk kind {other:?}", side.display())),
        };
        let size = meta["size"].as_u64().ok_or("sidecar has no size")?;
        let nonce_hex = meta["nonce"].as_str().ok_or("sidecar has no nonce")?;
        let mut nonce = [0u8; 16];
        if nonce_hex.len() != 32 {
            return Err("sidecar nonce malformed".into());
        }
        for i in 0..16 {
            nonce[i] =
                u8::from_str_radix(&nonce_hex[2 * i..2 * i + 2], 16).map_err(|e| e.to_string())?;
        }
        // Read-only checks happen before taking the lock or opening for write.
        let mut f = File::open(&img).map_err(|e| format!("{}: {e}", img.display()))?;
        if f.metadata().map_err(|e| e.to_string())?.len() != size {
            return Err(format!("{}: size differs from the sidecar", img.display()));
        }
        let mut head = [0u8; MARKER_LEN];
        f.read_exact(&mut head).map_err(|e| e.to_string())?;
        if head != marker(kind, &nonce, size) {
            return Err(format!(
                "{}: LBA 0 marker does not match the sidecar (wrong marker or substituted image)",
                img.display()
            ));
        }
        drop(f);
        LabDisk::acquire(&lock)?;
        Ok(LabDisk {
            path: img,
            lock,
            kind,
            size,
            nonce,
            seed: meta["seed"].as_u64().unwrap_or(0),
            name: name.to_string(),
        })
    }

    /// Image path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Disk size in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Hex nonce, an identity a guest-side formatter must check before writing.
    pub fn nonce_hex(&self) -> String {
        hex(&self.nonce)
    }

    /// SHA-256 of the whole image.
    pub fn sha256(&self) -> Result<String, String> {
        sha256_file(&self.path).map_err(|e| e.to_string())
    }

    /// QEMU drive description.
    pub fn drive_spec(&self, readonly: bool) -> DriveSpec {
        DriveSpec {
            id: self.name.clone(),
            path: self.path.clone(),
            readonly,
        }
    }

    /// For a canary: confirm every byte except the marker is still the pattern.
    pub fn verify_canary(&self) -> Result<(), String> {
        if self.kind != DiskKind::Canary {
            return Err("not a canary disk".into());
        }
        let mut f = File::open(&self.path).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 1 << 16];
        let mut off = 0u64;
        while off < self.size {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("canary shorter than recorded".into());
            }
            for (i, b) in buf[..n].iter().enumerate() {
                let pos = off + i as u64;
                if pos >= MARKER_LEN as u64 && *b != pattern_byte(self.seed, pos) {
                    return Err(format!("canary {} modified at byte {pos}", self.name));
                }
            }
            off += n as u64;
        }
        Ok(())
    }
}

impl Drop for LabDisk {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock);
    }
}

/// Reboot bookkeeping kept with the run (`state.json`).
pub struct RebootState;

impl RebootState {
    fn file(run: &RunRoot) -> PathBuf {
        run.path().join("state.json")
    }

    /// Current state, or an empty one.
    pub fn load(run: &RunRoot) -> Value {
        fs::read_to_string(RebootState::file(run))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| json!({"boots": 0, "disks": {}}))
    }

    /// Record that boot N started; returns N.
    pub fn begin_boot(run: &RunRoot) -> Result<u64, String> {
        let mut s = RebootState::load(run);
        let n = s["boots"].as_u64().unwrap_or(0) + 1;
        s["boots"] = json!(n);
        crate::util::write_json(&RebootState::file(run), &s).map_err(|e| e.to_string())?;
        Ok(n)
    }

    /// Record each disk's hash when a boot ended, so the next boot can verify continuity.
    pub fn end_boot(run: &RunRoot, disks: &[&LabDisk]) -> Result<(), String> {
        let mut s = RebootState::load(run);
        for d in disks {
            s["disks"][d.name.as_str()] = json!(d.sha256()?);
        }
        crate::util::write_json(&RebootState::file(run), &s).map_err(|e| e.to_string())
    }

    /// Check that a disk is byte-identical to its recorded state at the previous shutdown.
    pub fn verify_continuity(run: &RunRoot, disk: &LabDisk) -> Result<(), String> {
        let s = RebootState::load(run);
        match s["disks"][disk.name.as_str()].as_str() {
            Some(h) if h == disk.sha256()? => Ok(()),
            Some(h) => Err(format!(
                "{} changed between boots (recorded {h})",
                disk.name
            )),
            None => Err(format!("no recorded state for {}", disk.name)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmp::TempDir;

    fn run() -> (TempDir, RunRoot) {
        let d = TempDir::with_space("disk");
        let r = RunRoot::create(&d.path().join("runs"), "RIG-A3").unwrap();
        (d, r)
    }

    #[test]
    fn rig_a3_cold_reopen_of_the_same_run_works() {
        let (_d, r) = run();
        let nonce;
        {
            let d = LabDisk::create(&r, "scratch0", 1 << 20, DiskKind::Scratch, 1).unwrap();
            nonce = d.nonce_hex();
            assert_eq!(RebootState::begin_boot(&r).unwrap(), 1);
            let mut f = OpenOptions::new().write(true).open(d.path()).unwrap();
            f.seek(SeekFrom::Start(4096)).unwrap();
            f.write_all(b"guest data").unwrap();
            RebootState::end_boot(&r, &[&d]).unwrap();
        }
        let d = LabDisk::open(&r, "scratch0").unwrap();
        assert_eq!(d.nonce_hex(), nonce);
        RebootState::verify_continuity(&r, &d).unwrap();
        assert_eq!(RebootState::begin_boot(&r).unwrap(), 2);
    }

    #[test]
    fn rig_a3_existing_unowned_images_are_rejected_without_writes() {
        let (_d, r) = run();
        let victim = r.sub("disks").join("mine.img");
        fs::write(&victim, b"user data").unwrap();
        assert!(LabDisk::create(&r, "mine", 1 << 20, DiskKind::Scratch, 0).is_err());
        assert!(LabDisk::open(&r, "mine").unwrap_err().contains("unowned"));
        assert_eq!(fs::read(&victim).unwrap(), b"user data");
    }

    #[test]
    fn rig_a3_wrong_marker_and_substitution_fail() {
        let (_d, r) = run();
        let a = LabDisk::create(&r, "a", 1 << 20, DiskKind::Scratch, 0).unwrap();
        let b = LabDisk::create(&r, "b", 1 << 20, DiskKind::Scratch, 0).unwrap();
        let (pa, pb) = (a.path().to_path_buf(), b.path().to_path_buf());
        drop((a, b));
        // Corrupt the marker.
        let mut f = OpenOptions::new().write(true).open(&pa).unwrap();
        f.write_all(b"XXXX").unwrap();
        drop(f);
        assert!(LabDisk::open(&r, "a").unwrap_err().contains("marker"));
        // Substitute disk b's image for disk a's: sizes match but the nonce does not.
        fs::copy(&pb, &pa).unwrap();
        assert!(LabDisk::open(&r, "a").unwrap_err().contains("marker"));
        assert!(LabDisk::open(&r, "b").is_ok());
    }

    #[test]
    fn rig_a3_concurrent_reuse_is_refused_and_unrelated_files_stay_intact() {
        let (_d, r) = run();
        let a = LabDisk::create(&r, "a", 1 << 20, DiskKind::Scratch, 0).unwrap();
        let bystander = r.sub("disks").join("bystander.bin");
        fs::write(&bystander, b"keep").unwrap();
        assert!(LabDisk::open(&r, "a").unwrap_err().contains("in use"));
        assert!(LabDisk::create(&r, "a", 1 << 20, DiskKind::Scratch, 0).is_err());
        assert_eq!(fs::read(&bystander).unwrap(), b"keep");
        drop(a);
        assert!(LabDisk::open(&r, "a").is_ok(), "lock is released on drop");
    }

    #[test]
    fn rig_a3_canary_detects_unrelated_writes() {
        let (_d, r) = run();
        let c = LabDisk::create(&r, "canary", 1 << 20, DiskKind::Canary, 42).unwrap();
        c.verify_canary().unwrap();
        let mut f = OpenOptions::new().write(true).open(c.path()).unwrap();
        f.seek(SeekFrom::Start(777_777)).unwrap();
        f.write_all(&[pattern_byte(42, 777_777) ^ 1]).unwrap();
        drop(f);
        assert!(
            c.verify_canary()
                .unwrap_err()
                .contains("modified at byte 777777")
        );
    }

    #[test]
    fn rig_a3_bad_names_sizes_and_drive_spec() {
        let (_d, r) = run();
        assert!(LabDisk::create(&r, "../x", 1 << 20, DiskKind::Scratch, 0).is_err());
        assert!(LabDisk::create(&r, "tiny", 100, DiskKind::Scratch, 0).is_err());
        let d = LabDisk::create(&r, "ok", 1 << 20, DiskKind::Scratch, 0).unwrap();
        let spec = d.drive_spec(true);
        assert!(spec.readonly && spec.path == d.path());
    }
}
