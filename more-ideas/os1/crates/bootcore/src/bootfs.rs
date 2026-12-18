//! The boot archive: a flat, page-aligned list of named files that carries the
//! root task and every other program until a real file system is mounted.
use crate::{u32_at, u64_at};

const MAGIC: &[u8; 8] = b"ORIONBFS";
const NAME: usize = 48;
const ENTRY: usize = 64;
pub const MAX_FILES: usize = 63;
const DATA: usize = 4096;

pub struct BootFs<'a> {
    raw: &'a [u8],
    n: usize,
}

impl<'a> BootFs<'a> {
    pub fn new(raw: &'a [u8]) -> Option<BootFs<'a>> {
        let n = u32_at(raw, 8)? as usize;
        (raw.get(..8)? == MAGIC && n <= MAX_FILES).then_some(BootFs { raw, n })
    }
    pub fn iter(&self) -> impl Iterator<Item = (&'a str, &'a [u8])> + '_ {
        (0..self.n).filter_map(|i| {
            let e = self.raw.get(ENTRY * (i + 1)..ENTRY * (i + 2))?;
            let l = e[..NAME].iter().position(|&c| c == 0).unwrap_or(NAME);
            let (off, len) = (u64_at(e, NAME)? as usize, u64_at(e, NAME + 8)? as usize);
            Some((core::str::from_utf8(&e[..l]).ok()?, self.raw.get(off..off.checked_add(len)?)?))
        })
    }
    pub fn find(&self, name: &str) -> Option<&'a [u8]> {
        self.iter().find(|(n, _)| *n == name).map(|(_, d)| d)
    }
}

pub fn image_size(lens: impl Iterator<Item = usize>) -> usize {
    DATA + lens.map(|l| l.next_multiple_of(4096)).sum::<usize>()
}

/// Build an archive in `out`, which must be zeroed and `image_size` long.
pub fn write(out: &mut [u8], files: &[(&str, &[u8])]) -> Option<()> {
    if files.len() > MAX_FILES {
        return None;
    }
    out.get_mut(..8)?.copy_from_slice(MAGIC);
    out[8..12].copy_from_slice(&(files.len() as u32).to_le_bytes());
    let mut at = DATA;
    for (i, (name, data)) in files.iter().enumerate() {
        if name.len() > NAME {
            return None;
        }
        let e = out.get_mut(ENTRY * (i + 1)..ENTRY * (i + 2))?;
        e[..name.len()].copy_from_slice(name.as_bytes());
        e[NAME..NAME + 8].copy_from_slice(&(at as u64).to_le_bytes());
        e[NAME + 8..].copy_from_slice(&(data.len() as u64).to_le_bytes());
        out.get_mut(at..at + data.len())?.copy_from_slice(data);
        at += data.len().next_multiple_of(4096);
    }
    Some(())
}
