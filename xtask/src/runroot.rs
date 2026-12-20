//! LAB-B3: disposable run directories.
//!
//! Every lab case gets a brand-new directory. All writable state (variable stores,
//! disk images, logs, evidence) lives inside it, created exclusively. Paths that
//! alias, escape through a junction or symlink, or name a device are refused.

use crate::hashing::sha256_file;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

/// A unique per-case directory.
#[derive(Debug)]
pub struct RunRoot {
    root: PathBuf,
    case: String,
    run_id: String,
}

/// Reserved Windows device names, which must never be used as image names.
const DEVICE_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Standard subdirectories created in every run.
pub const SUBDIRS: &[&str] = &["vars", "disks", "logs", "evidence", "scratch"];

pub(crate) fn is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Drop the `\\?\` verbatim prefix from a canonical drive path (QEMU and tools prefer plain paths).
pub fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.len() > 2 && rest.as_bytes()[1] == b':' => {
            PathBuf::from(rest.to_string())
        }
        _ => p,
    }
}

/// Reject names that refer to devices rather than files.
pub fn reject_device_path(p: &Path) -> Result<(), String> {
    let s = p.to_string_lossy();
    let norm = s.replace('/', "\\");
    let lower = norm.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("\\\\.\\")
        .or_else(|| lower.strip_prefix("\\\\?\\"))
    {
        let drive = rest.len() >= 2
            && rest.as_bytes()[1] == b':'
            && rest.as_bytes()[0].is_ascii_alphabetic();
        if !drive && !rest.starts_with("unc\\") {
            return Err(format!("{}: device path refused", p.display()));
        }
    }
    if lower.contains("physicaldrive") || lower.starts_with("\\dev\\") {
        return Err(format!("{}: device path refused", p.display()));
    }
    for comp in p.components() {
        if let Component::Normal(c) = comp {
            let c = c.to_string_lossy();
            let stem = c.split('.').next().unwrap_or("").to_ascii_uppercase();
            if DEVICE_NAMES.contains(&stem.as_str()) {
                return Err(format!(
                    "{}: reserved device name `{c}` refused",
                    p.display()
                ));
            }
        }
    }
    Ok(())
}

impl RunRoot {
    /// Create `<base>/<case>/<stamp>-<pid>-<random>` and its standard subdirectories.
    pub fn create(base: &Path, case: &str) -> Result<RunRoot, String> {
        if case.is_empty()
            || !case
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("invalid case name `{case}`"));
        }
        // Canonicalizing first would silently bless a redirected output directory.
        let requested = base.join(case);
        reject_device_path(&requested)?;
        if requested.components().any(|c| c == Component::ParentDir) {
            return Err("parent traversal in run base".into());
        }
        let absolute = std::path::absolute(requested).map_err(|e| e.to_string())?;
        for dir in absolute.ancestors().collect::<Vec<_>>().into_iter().rev() {
            if !matches!(dir.components().next_back(), Some(Component::Normal(_))) {
                continue;
            }
            if let Err(e) = fs::create_dir(dir)
                && e.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(format!("cannot create {}: {e}", dir.display()));
            }
            let meta = fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
            if is_reparse(&meta) || !meta.is_dir() {
                return Err(format!(
                    "{}: expected a directory without redirection",
                    dir.display()
                ));
            }
        }
        let case_dir = plain(fs::canonicalize(absolute).map_err(|e| e.to_string())?);
        let run_id = format!(
            "{}-{}-{}",
            crate::util::utc_stamp(),
            std::process::id(),
            crate::util::random_hex(4)
        );
        let root = case_dir.join(&run_id);
        // `create_dir` (not `create_dir_all`) fails if the directory already exists.
        fs::create_dir(&root)
            .map_err(|e| format!("cannot create run directory {}: {e}", root.display()))?;
        let root = plain(fs::canonicalize(&root).map_err(|e| e.to_string())?);
        if root != case_dir.join(&run_id) {
            return Err("run directory was redirected".into());
        }
        if root.to_string_lossy().contains(',') {
            return Err(format!(
                "{}: QEMU option syntax cannot carry ',' in paths; choose another output directory",
                root.display()
            ));
        }
        for s in SUBDIRS {
            fs::create_dir(root.join(s)).map_err(|e| e.to_string())?;
        }
        Ok(RunRoot {
            root,
            case: case.to_string(),
            run_id,
        })
    }

    /// Absolute, canonical run directory.
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Case name.
    pub fn case(&self) -> &str {
        &self.case
    }

    /// Unique run identifier.
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Path of a standard subdirectory.
    pub fn sub(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// Validate that `p` is a not-yet-escaping path inside this run and return it absolute.
    ///
    /// Refuses `..`, device paths, anything outside the run root, and any existing
    /// component that is a symlink or junction.
    pub fn confine(&self, p: &Path) -> Result<PathBuf, String> {
        reject_device_path(p)?;
        let abs = if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.root.join(p)
        };
        if abs.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(format!("{}: `..` is not allowed", p.display()));
        }
        // Compare in verbatim-normalized form: canonicalize on Windows yields \\?\X:\...
        let strip = |x: &Path| -> PathBuf {
            let s = x.to_string_lossy();
            PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s).to_string())
        };
        let lexical_root = strip(&self.root);
        let lexical = strip(&abs);
        if !lexical.starts_with(&lexical_root) {
            return Err(format!(
                "{}: outside run root {}",
                p.display(),
                self.root.display()
            ));
        }
        // Walk existing components from the root down looking for reparse points.
        let rel = lexical
            .strip_prefix(&lexical_root)
            .map_err(|e| e.to_string())?;
        let mut cur = self.root.clone();
        for comp in rel.components() {
            cur.push(comp);
            match fs::symlink_metadata(&cur) {
                Ok(meta) if is_reparse(&meta) => {
                    return Err(format!(
                        "{}: component {} is a symlink or junction",
                        p.display(),
                        cur.display()
                    ));
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(e) => return Err(format!("{}: {e}", cur.display())),
            }
        }
        // Final defence: the deepest existing ancestor must canonicalize inside the root.
        let mut probe = abs.clone();
        while !probe.exists() {
            if !probe.pop() {
                break;
            }
        }
        let canon = fs::canonicalize(&probe).map_err(|e| e.to_string())?;
        if !strip(&canon).starts_with(&lexical_root) {
            return Err(format!("{}: resolves outside the run root", p.display()));
        }
        Ok(abs)
    }

    /// Create a brand-new file inside the run. Fails if it already exists.
    pub fn create_new_file(&self, rel: &Path) -> Result<(PathBuf, File), String> {
        let path = self.confine(rel)?;
        if let Some(parent) = path.parent() {
            self.confine(parent)?;
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            // The directories we just made may be new; re-check after creation.
            self.confine(parent)?;
        }
        let file = OpenOptions::new()
            .write(true)
            .read(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("{}: {e} (existing files are never reused)", path.display()))?;
        Ok((path, file))
    }

    /// Copy a variable-store template into `vars/` and return the private copy.
    ///
    /// The template is opened read-only and never modified.
    pub fn copy_vars(&self, template: &Path, name: &str) -> Result<PathBuf, String> {
        let mut src = File::open(template)
            .map_err(|e| format!("cannot open vars template {}: {e}", template.display()))?;
        let (dest, mut out) = self.create_new_file(&Path::new("vars").join(name))?;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = src.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        out.sync_all().map_err(|e| e.to_string())?;
        Ok(dest)
    }
}

/// Records a read-only input's hash so the run can prove it was not modified.
#[derive(Clone, Debug)]
pub struct HashGuard {
    path: PathBuf,
    sha256: String,
}

impl HashGuard {
    /// Hash `path` now.
    pub fn new(path: &Path) -> io::Result<HashGuard> {
        Ok(HashGuard {
            path: path.to_path_buf(),
            sha256: sha256_file(path)?,
        })
    }

    /// Recompute and compare.
    pub fn verify(&self) -> Result<(), String> {
        let now = sha256_file(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        if now == self.sha256 {
            Ok(())
        } else {
            Err(format!(
                "{} changed during the run (was {}, now {now})",
                self.path.display(),
                self.sha256
            ))
        }
    }

    /// Recorded hash.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmp::TempDir;

    fn template(dir: &Path) -> PathBuf {
        let t = dir.join("template.fd");
        fs::write(&t, vec![0xA5u8; 4096]).unwrap();
        t
    }

    #[test]
    fn lab_b3_two_runs_have_independent_vars_and_disks() {
        let base = TempDir::with_space("runroot");
        let t = template(base.path());
        let before = sha256_file(&t).unwrap();
        let a = RunRoot::create(&base.path().join("runs"), "LAB-B3").unwrap();
        let b = RunRoot::create(&base.path().join("runs"), "LAB-B3").unwrap();
        assert_ne!(a.path(), b.path());
        let va = a.copy_vars(&t, "OVMF_VARS.fd").unwrap();
        let vb = b.copy_vars(&t, "OVMF_VARS.fd").unwrap();
        assert_ne!(va, vb);
        fs::write(&va, b"scribble").unwrap();
        assert_eq!(
            fs::read(&vb).unwrap(),
            vec![0xA5u8; 4096],
            "run B must not see run A's writes"
        );
        let (da, _fa) = a.create_new_file(Path::new("disks/scratch.img")).unwrap();
        let (db, _fb) = b.create_new_file(Path::new("disks/scratch.img")).unwrap();
        assert_ne!(da, db);
        assert_eq!(
            sha256_file(&t).unwrap(),
            before,
            "template must be untouched"
        );
    }

    #[test]
    fn lab_b3_existing_files_are_never_reused() {
        let base = TempDir::new("runroot-exist");
        let r = RunRoot::create(base.path(), "LAB-B3").unwrap();
        r.create_new_file(Path::new("disks/a.img")).unwrap();
        assert!(
            r.create_new_file(Path::new("disks/a.img"))
                .unwrap_err()
                .contains("never reused")
        );
    }

    #[test]
    fn lab_b3_paths_outside_the_run_root_are_refused() {
        let base = TempDir::new("runroot-out");
        let r = RunRoot::create(base.path(), "LAB-B3").unwrap();
        let outside = base.path().join("victim.img");
        fs::write(&outside, b"precious").unwrap();
        assert!(
            r.confine(&outside)
                .unwrap_err()
                .contains("outside run root")
        );
        assert!(
            r.confine(Path::new("../victim.img"))
                .unwrap_err()
                .contains("..")
        );
        assert!(
            r.create_new_file(Path::new("disks/../../victim2.img"))
                .is_err()
        );
        assert_eq!(fs::read(&outside).unwrap(), b"precious");
    }

    #[test]
    fn lab_b3_device_paths_are_refused() {
        for bad in [
            r"\\.\PhysicalDrive0",
            r"\\?\GLOBALROOT\Device\Harddisk0",
            "disks/NUL",
            "disks/com1.img",
            "/dev/sda",
        ] {
            assert!(reject_device_path(Path::new(bad)).is_err(), "{bad}");
        }
        assert!(reject_device_path(Path::new(r"\\?\C:\work\run\a.img")).is_ok());
        assert!(reject_device_path(Path::new("disks/scratch.img")).is_ok());
    }

    #[test]
    fn lab_b3_case_and_base_must_not_redirect_run_creation() {
        let dir = TempDir::new("runroot-case");
        let target = dir.path().join("outside");
        fs::create_dir(&target).unwrap();
        let link = dir.path().join("LAB-B3");
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .output()
                .unwrap()
                .status
                .success()
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(RunRoot::create(dir.path(), "LAB-B3").is_err());
        assert!(RunRoot::create(&link.join("runs"), "LAB-B3").is_err());
        assert!(fs::read_dir(target).unwrap().next().is_none());
    }

    #[test]
    fn lab_b3_junction_escape_is_refused() {
        let base = TempDir::new("runroot-junction");
        let r = RunRoot::create(base.path(), "LAB-B3").unwrap();
        let target = base.path().join("elsewhere");
        fs::create_dir(&target).unwrap();
        let link = r.path().join("disks").join("alias");
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        #[cfg(not(windows))]
        let made = std::os::unix::fs::symlink(&target, &link).is_ok();
        if !made {
            eprintln!("cannot create a junction or symlink here; skipping");
            return;
        }
        let err = r
            .create_new_file(Path::new("disks/alias/escape.img"))
            .unwrap_err();
        assert!(
            err.contains("symlink or junction") || err.contains("outside"),
            "{err}"
        );
        assert!(!target.join("escape.img").exists());
    }

    #[test]
    fn lab_b3_invalid_case_names_and_comma_bases_are_refused() {
        let base = TempDir::new("runroot-names");
        assert!(RunRoot::create(base.path(), "../x").is_err());
        assert!(RunRoot::create(base.path(), "").is_err());
        let comma = base.path().join("a,b");
        assert!(
            RunRoot::create(&comma, "LAB-B3")
                .unwrap_err()
                .contains("','")
        );
    }

    #[test]
    fn lab_b3_hash_guard_detects_modification() {
        let base = TempDir::new("runroot-guard");
        let t = template(base.path());
        let g = HashGuard::new(&t).unwrap();
        assert!(g.verify().is_ok());
        fs::write(&t, b"changed").unwrap();
        assert!(g.verify().unwrap_err().contains("changed during the run"));
    }
}
