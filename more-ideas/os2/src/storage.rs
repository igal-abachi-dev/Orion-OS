//! The sandbox disk contains a GPT ESP and a two-slot copy-on-write volume.
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
pub type Sector = [u8; 512];
pub const DATA: u32 = 100352;
pub const SECTORS: u32 = 131072;
pub const FILE_SIZE: usize = 192;
const TARGET: &[u8; 12] = b"ORION-TARGET";
const SOURCE: &[u8; 12] = b"ORION-SOURCE";
const SYSTEM: &[u8; 12] = b"ORION-SYSTEM";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Fault {
    Io,
    Unmarked,
    Corrupt,
    Full,
}
pub trait Disk {
    fn read(&mut self, lba: u32) -> Result<Sector, Fault>;
    fn write(&mut self, lba: u32, data: &Sector) -> Result<(), Fault>;
    fn flush(&mut self) -> Result<(), Fault>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct File {
    bytes: [u8; FILE_SIZE],
    len: u8,
}
impl Default for File {
    fn default() -> Self {
        Self {
            bytes: [0; FILE_SIZE],
            len: 0,
        }
    }
}
impl File {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
    pub fn push(&mut self, c: u8) {
        if (32..=126).contains(&c) && (self.len as usize) < FILE_SIZE {
            self.bytes[self.len as usize] = c;
            self.len += 1;
        }
    }
    pub fn pop(&mut self) {
        if self.len > 0 {
            self.len -= 1;
            self.bytes[self.len as usize] = 0
        }
    }
}

#[derive(Clone)]
pub struct Volume {
    generation: u64,
    salt: [u8; 16],
    verifier: [u8; 32],
    pub files: [File; 2],
}
fn derive(pass: &[u8], salt: &[u8]) -> [u8; 32] {
    // Low demo cost to keep TCG usable. Never reuse a real password here.
    pbkdf2::pbkdf2_hmac_array::<Sha256, 32>(pass, salt, 20000)
}
impl Volume {
    fn new(salt: [u8; 16], pass: &[u8]) -> Self {
        Self {
            generation: 1,
            salt,
            verifier: derive(pass, &salt),
            files: [File::default(); 2],
        }
    }
    pub fn unlock(&self, pass: &[u8]) -> bool {
        bool::from(self.verifier.ct_eq(&derive(pass, &self.salt)))
    }
    pub fn live() -> Self {
        Self {
            generation: 1,
            salt: [0; 16],
            verifier: [0; 32],
            files: [File::default(); 2],
        }
    }
    fn encode(&self) -> Sector {
        let mut b = [0; 512];
        b[..8].copy_from_slice(b"ORIONFS1");
        b[8..16].copy_from_slice(&self.generation.to_le_bytes());
        b[16..32].copy_from_slice(&self.salt);
        b[32..64].copy_from_slice(&self.verifier);
        for (i, f) in self.files.iter().enumerate() {
            b[64 + i] = f.len;
            let start = 80 + i * FILE_SIZE;
            b[start..start + FILE_SIZE].copy_from_slice(&f.bytes);
        }
        let digest = Sha256::digest(&b[..480]);
        b[480..].copy_from_slice(&digest);
        b
    }
    fn decode(b: &Sector) -> Option<Self> {
        if &b[..8] != b"ORIONFS1" || Sha256::digest(&b[..480])[..] != b[480..] {
            return None;
        }
        let mut v = Self::live();
        v.generation = u64::from_le_bytes(b[8..16].try_into().ok()?);
        v.salt.copy_from_slice(&b[16..32]);
        v.verifier.copy_from_slice(&b[32..64]);
        for i in 0..2 {
            let len = b[64 + i] as usize;
            if len > FILE_SIZE {
                return None;
            }
            let start = 80 + i * FILE_SIZE;
            for c in &b[start..start + len] {
                v.files[i].push(*c)
            }
            if v.files[i].len as usize != len {
                return None;
            }
        }
        Some(v)
    }
    fn commit(&self, disk: &mut impl Disk) -> Result<(), Fault> {
        let lba = DATA + (self.generation % 2) as u32;
        let sector = self.encode();
        disk.write(lba, &sector)?;
        disk.flush()?;
        if disk.read(lba)? != sector {
            return Err(Fault::Corrupt);
        }
        Ok(())
    }
    pub fn save(&mut self, disk: &mut impl Disk, index: usize, file: File) -> Result<(), Fault> {
        let mut next = self.clone();
        *next.files.get_mut(index).ok_or(Fault::Full)? = file;
        next.generation = self.generation.checked_add(1).ok_or(Fault::Full)?;
        next.commit(disk)?;
        *self = next;
        Ok(())
    }
}
#[expect(
    clippy::large_enum_variant,
    reason = "single stack-owned mount, no heap"
)]
pub enum Mount {
    Setup,
    Ready(Volume),
}
pub fn mount(disk: &mut impl Disk) -> Result<Mount, Fault> {
    let header = disk.read(0)?;
    if &header[..12] == TARGET {
        return Ok(Mount::Setup);
    }
    if &header[..12] != SYSTEM {
        return Err(Fault::Unmarked);
    }
    let slots = [disk.read(DATA)?, disk.read(DATA + 1)?];
    slots
        .iter()
        .filter_map(Volume::decode)
        .max_by_key(|v| v.generation)
        .map(Mount::Ready)
        .ok_or(Fault::Corrupt)
}
/// Publish sector zero last. Installation can be retried while the target
/// marker exists. Only the launcher-created empty drive has that marker.
pub fn install(src: &mut impl Disk, dst: &mut impl Disk, pass: &[u8]) -> Result<Volume, Fault> {
    let marker = dst.read(0)?;
    let mut boot = src.read(0)?;
    if &marker[..12] != TARGET || &boot[..12] != SOURCE {
        return Err(Fault::Unmarked);
    }
    let end = u32::from_le_bytes(boot[16..20].try_into().unwrap());
    if !(3620..=8192).contains(&end) || pass.len() < 8 {
        return Err(Fault::Corrupt);
    }
    let salt = marker[32..48].try_into().unwrap();
    let volume = Volume::new(salt, pass);
    for lba in (1..end).chain(SECTORS - 33..SECTORS) {
        dst.write(lba, &src.read(lba)?)?;
    }
    dst.write(DATA, &[0; 512])?;
    volume.commit(dst)?;
    boot[..12].copy_from_slice(SYSTEM);
    dst.write(0, &boot)?;
    dst.flush()?;
    Ok(volume)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Fake {
        broken: bool,
    }
    impl Disk for Fake {
        fn read(&mut self, lba: u32) -> Result<Sector, Fault> {
            let mut b = [0; 512];
            if lba == 0 {
                b[..12].copy_from_slice(SYSTEM)
            }
            Ok(b)
        }
        fn write(&mut self, _: u32, _: &Sector) -> Result<(), Fault> {
            self.broken = true;
            Err(Fault::Io)
        }
        fn flush(&mut self) -> Result<(), Fault> {
            Ok(())
        }
    }
    #[test]
    fn never_reinstall_or_reset_on_corruption() {
        let mut d = Fake::default();
        assert!(matches!(mount(&mut d), Err(Fault::Corrupt)));
        assert!(matches!(
            install(&mut Fake::default(), &mut d, b"passphrase"),
            Err(Fault::Unmarked)
        ));
        assert!(!d.broken);
    }
    #[test]
    fn detects_tears_and_failed_writes() {
        let mut v = Volume::live();
        let mut f = File::default();
        f.push(b'X');
        assert_eq!(v.save(&mut Fake::default(), 0, f), Err(Fault::Io));
        assert_eq!(v.files[0].bytes(), b"");
        v.files[0] = f;
        let mut b = v.encode();
        assert_eq!(Volume::decode(&b).unwrap().files[0], f);
        b[80] ^= 1;
        assert!(Volume::decode(&b).is_none());
    }
}
