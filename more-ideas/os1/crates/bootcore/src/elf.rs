//! Just enough ELF64 to load statically linked x86-64 executables.
use crate::{u16_at, u32_at, u64_at};

pub struct Elf<'a> {
    raw: &'a [u8],
    pub entry: u64,
    phoff: usize,
    phnum: usize,
}

#[derive(Clone, Copy)]
pub struct Segment<'a> {
    pub va: u64,
    pub data: &'a [u8],
    /// Bytes in memory; anything past `data` is zero.
    pub len: u64,
    /// [`abi::prot`] bits.
    pub prot: u64,
}

impl<'a> Elf<'a> {
    pub fn parse(raw: &'a [u8]) -> Option<Elf<'a>> {
        if raw.get(..6)? != b"\x7fELF\x02\x01" || u16_at(raw, 18)? != 62 || u16_at(raw, 16)? != 2 {
            return None; // 64-bit, little endian, x86-64, ET_EXEC only
        }
        if u16_at(raw, 54)? != 56 {
            return None;
        }
        let e = Elf {
            raw,
            entry: u64_at(raw, 24)?,
            phoff: usize::try_from(u64_at(raw, 32)?).ok()?,
            phnum: u16_at(raw, 56)? as usize,
        };
        // Validate every program header up front so `segments` cannot lie.
        (0..e.phnum).all(|i| e.header(i).is_some()).then_some(e)
    }

    fn header(&self, i: usize) -> Option<Option<Segment<'a>>> {
        let h = self.raw.get(self.phoff.checked_add(i * 56)?..)?.get(..56)?;
        if u32_at(h, 0)? != 1 {
            return Some(None);
        }
        let flags = u32_at(h, 4)?;
        let (off, va) = (usize::try_from(u64_at(h, 8)?).ok()?, u64_at(h, 16)?);
        let (filesz, len) = (usize::try_from(u64_at(h, 32)?).ok()?, u64_at(h, 40)?);
        if len < filesz as u64 || va.checked_add(len).is_none() {
            return None;
        }
        let data = self.raw.get(off..off.checked_add(filesz)?)?;
        let prot = abi::prot::R
            | if flags & 2 != 0 { abi::prot::W } else { 0 }
            | if flags & 1 != 0 { abi::prot::X } else { 0 };
        Some(Some(Segment { va, data, len, prot }))
    }

    /// Loadable, non-empty segments.
    pub fn segments(&self) -> impl Iterator<Item = Segment<'a>> + '_ {
        (0..self.phnum).filter_map(|i| self.header(i).flatten()).filter(|s| s.len > 0)
    }
}
