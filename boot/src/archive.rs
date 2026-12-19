//! QZAR v0. LE header, sorted fixed-width descriptors, 16-byte payload
//! alignment. Digests detect corruption. Authentication is a later boot stage.
use sha2::{Digest, Sha256};
const MAGIC: &[u8; 8] = b"QZAR\0\0\0\0";
const HEADER: usize = 16;
const ROW: usize = 80;
const LIMIT: usize = 64;
pub const MAX_BYTES: usize = 16 << 20;
pub const INIT: &[u8] = b"Quartz init fixture v0\n";

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Bounds,
    Name,
    Corrupt,
}

fn valid(name: &str) -> bool {
    name.len() < 32
        && name.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

pub fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn encode(files: &[(&str, &[u8])], out: &mut [u8]) -> Result<usize, Error> {
    if files.is_empty() || files.len() > LIMIT {
        return Err(Error::Bounds);
    }
    let mut sorted = [("", &[][..]); LIMIT];
    let entries = &mut sorted[..files.len()];
    entries.copy_from_slice(files);
    entries.sort_unstable_by_key(|f| f.0);
    let mut cursor = HEADER + files.len() * ROW;
    out.get_mut(..cursor).ok_or(Error::Bounds)?.fill(0);
    out[..8].copy_from_slice(MAGIC);
    out[8..12].copy_from_slice(&(files.len() as u32).to_le_bytes());
    let mut prev = "";
    for (i, &(name, data)) in entries.iter().enumerate() {
        if !valid(name) || name == prev {
            return Err(Error::Name);
        }
        prev = name;
        let end = cursor
            .checked_add(data.len())
            .filter(|&n| n <= MAX_BYTES)
            .ok_or(Error::Bounds)?;
        let next = end.next_multiple_of(16);
        if data.is_empty() || next > out.len() {
            return Err(Error::Bounds);
        }
        let p = HEADER + i * ROW;
        out[p..p + name.len()].copy_from_slice(name.as_bytes());
        out[p + 32..p + 36].copy_from_slice(&(cursor as u32).to_le_bytes());
        out[p + 36..p + 40].copy_from_slice(&(data.len() as u32).to_le_bytes());
        out[p + 40..p + 72].copy_from_slice(&digest(data));
        out[cursor..end].copy_from_slice(data);
        out[end..next].fill(0);
        cursor = next;
    }
    out[12..16].copy_from_slice(&(cursor as u32).to_le_bytes());
    Ok(cursor)
}

fn number(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}
pub struct Archive<'a> {
    rows: &'a [[u8; ROW]],
    bytes: &'a [u8],
}
impl<'a> Archive<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if !(HEADER..=MAX_BYTES).contains(&bytes.len())
            || &bytes[..8] != MAGIC
            || number(bytes, 12) != bytes.len()
        {
            return Err(Error::Bounds);
        }
        let count = number(bytes, 8);
        if !(1..=LIMIT).contains(&count) {
            return Err(Error::Bounds);
        }
        let mut cursor = HEADER + count * ROW;
        let rows = bytes
            .get(HEADER..cursor)
            .ok_or(Error::Bounds)?
            .as_chunks::<ROW>()
            .0;
        let mut prev = "";
        for row in rows {
            let n = row[..32].iter().position(|&b| b == 0).ok_or(Error::Name)?;
            let name = core::str::from_utf8(&row[..n]).map_err(|_| Error::Name)?;
            if !valid(name) || name <= prev || row[n..32].iter().any(|&b| b != 0) {
                return Err(Error::Name);
            }
            prev = name;
            let len = number(row, 36);
            if number(row, 32) != cursor || len == 0 || len > MAX_BYTES {
                return Err(Error::Bounds);
            }
            let end = cursor + len;
            let data = bytes.get(cursor..end).ok_or(Error::Bounds)?;
            cursor = end.next_multiple_of(16);
            let pad = bytes.get(end..cursor).ok_or(Error::Bounds)?;
            if row[40..72] != digest(data) || row[72..].iter().chain(pad).any(|&b| b != 0) {
                return Err(Error::Corrupt);
            }
        }
        if cursor != bytes.len() {
            return Err(Error::Bounds);
        }
        Ok(Self { rows, bytes })
    }
    pub fn get(&self, name: &str) -> Option<&'a [u8]> {
        if !valid(name) {
            return None;
        }
        let row = self
            .rows
            .iter()
            .find(|r| r.starts_with(name.as_bytes()) && r[name.len()] == 0)?;
        let off = number(row, 32);
        Some(&self.bytes[off..off + number(row, 36)])
    }
}
