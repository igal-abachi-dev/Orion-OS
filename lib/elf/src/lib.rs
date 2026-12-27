//! Restricted static ET_EXEC policy shared by the bootstrap loader and
//! the unprivileged process manager. All program bytes borrow the input.
#![no_std]
#![forbid(unsafe_code)]
// Both current static executable profiles use 4 KiB pages.
const PAGE: u64 = 4096;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    ReadWrite,
    ReadExecute,
}
use quartz_abi::Error;
const MAX: usize = 8;
#[derive(Clone, Copy)]
#[repr(u16)]
pub enum Machine {
    X86_64 = 62,
    Aarch64 = 183,
}
#[derive(Clone, Copy, Debug)]
pub struct Segment<'a> {
    pub address: u64,
    pub access: Access,
    pub data: &'a [u8],
    pub bytes: u64,
}
impl Segment<'_> {
    pub fn pages(&self) -> u64 {
        self.bytes.div_ceil(PAGE)
    }
    pub fn zero_fill(&self) -> u64 {
        self.bytes - self.data.len() as u64
    }
}
#[derive(Debug)]
pub struct Plan<'a> {
    pub entry: u64,
    segments: [Segment<'a>; MAX],
    len: usize,
}
impl<'a> Plan<'a> {
    /// Canonical v0 rows relative to the archive containing this image.
    pub fn archive_rows(&self, archive: &[u8]) -> Result<[[u64; 5]; MAX], Error> {
        let mut segments = [[0u64; 5]; 8];
        for (dst, s) in segments.iter_mut().zip(self.segments()) {
            let offset = (s.data.as_ptr() as usize)
                .checked_sub(archive.as_ptr() as usize)
                .ok_or(Error::Invalid)?;
            let end = offset.checked_add(s.data.len()).ok_or(Error::Invalid)?;
            if !archive
                .get(offset..end)
                .is_some_and(|bytes| core::ptr::eq(bytes, s.data))
            {
                return Err(Error::Invalid);
            }
            *dst = [
                s.address,
                s.bytes,
                offset as u64,
                s.data.len() as u64,
                match s.access {
                    Access::Read => 1,
                    Access::ReadWrite => 3,
                    Access::ReadExecute => 5,
                },
            ];
        }
        Ok(segments)
    }
    pub fn segments(&self) -> &[Segment<'a>] {
        &self.segments[..self.len]
    }
}
fn word<const N: usize>(data: &[u8], i: usize) -> Result<[u8; N], Error> {
    data.get(i..i + N)
        .ok_or(Error::Invalid)?
        .try_into()
        .map_err(|_| Error::Invalid)
}
fn size(n: u64) -> Result<usize, Error> {
    usize::try_from(n).map_err(|_| Error::Invalid)
}
pub fn plan(data: &[u8], machine: Machine) -> Result<Plan<'_>, Error> {
    let h = data.get(..64).ok_or(Error::Invalid)?;
    let field = |i| u16::from_le_bytes([h[i], h[i + 1]]);
    if h[..7] != *b"\x7fELF\x02\x01\x01"
        || field(16) != 2
        || field(18) != machine as u16
        || u32::from_le_bytes(word(h, 20)?) != 1
        || field(52) != 64
        || field(54) != 56
    {
        return Err(Error::Invalid);
    }
    let entry = u64::from_le_bytes(word(h, 24)?);
    let start = size(u64::from_le_bytes(word(h, 32)?))?;
    let count = field(56) as usize;
    if start < 64 || !start.is_multiple_of(8) || !(1..=MAX + 1).contains(&count) {
        return Err(Error::Invalid);
    }
    let ph = data
        .get(start..start.checked_add(56 * count).ok_or(Error::Invalid)?)
        .ok_or(Error::Invalid)?;
    let mut plan = Plan {
        entry,
        len: 0,
        segments: [Segment {
            address: 0,
            data: &[],
            access: Access::Read,
            bytes: 0,
        }; MAX],
    };
    let mut stack = false;
    let mut executable = false;
    for p in ph.as_chunks::<56>().0 {
        let kind = u32::from_le_bytes(word(p, 0)?);
        let flags = u32::from_le_bytes(word(p, 4)?);
        // Accept a single RW, non-executable stack declaration. Dynamic, TLS,
        // interpreter and all other program headers are outside this profile.
        if kind == 0x6474e551 && flags == 6 && !stack {
            stack = true;
            continue;
        }
        if kind != 1 || plan.len == MAX {
            return Err(Error::Invalid);
        }
        let access = match flags {
            4 => Access::Read,
            5 => Access::ReadExecute,
            6 => Access::ReadWrite,
            _ => return Err(Error::Denied),
        };
        let offset = u64::from_le_bytes(word(p, 8)?);
        let address = u64::from_le_bytes(word(p, 16)?);
        let filesz = u64::from_le_bytes(word(p, 32)?);
        let bytes = u64::from_le_bytes(word(p, 40)?);
        let align = u64::from_le_bytes(word(p, 48)?);
        if align < PAGE
            || !align.is_power_of_two()
            || address % align != offset % align
            || address < PAGE
            || !address.is_multiple_of(PAGE)
            || filesz > bytes
            || bytes == 0
            || address.checked_add(bytes).ok_or(Error::Invalid)? > 1 << 47
        {
            return Err(Error::Invalid);
        }
        let end = address + bytes.div_ceil(PAGE) * PAGE;
        for s in plan.segments() {
            if s.address < end && address < s.address + s.pages() * PAGE {
                return Err(Error::Denied);
            }
        }
        let source = data
            .get(size(offset)?..size(offset.checked_add(filesz).ok_or(Error::Invalid)?)?)
            .ok_or(Error::Invalid)?;
        let first = match machine {
            Machine::X86_64 => 1,
            Machine::Aarch64 => 4,
        };
        executable |= access == Access::ReadExecute
            && entry.is_multiple_of(first)
            && entry >= address
            && entry
                .checked_add(first)
                .is_some_and(|e| e <= address + filesz);
        plan.segments[plan.len] = Segment {
            address,
            access,
            data: source,
            bytes,
        };
        plan.len += 1;
    }
    if !executable {
        return Err(Error::Denied);
    }
    Ok(plan)
}
