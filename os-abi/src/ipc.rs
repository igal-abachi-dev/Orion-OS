//! Endpoint profile 1. Independent of the frozen v0 IPC page decoder.
use crate::Error;
/// Status bit only on a failed receive following a committed reply.
pub const REPLIED: u64 = 1 << 63;
pub const MODE: u64 = 1 << 63;
pub const MAX: usize = 1024;
pub fn deadline(ns: u64, medium: bool) -> Result<u64, Error> {
    match (medium, ns) {
        (false, u64::MAX) => Ok(ns),
        (false, n) if n < MODE => Ok(n),
        (true, n) if n < MODE - 1 => Ok(n | MODE),
        _ => Err(Error::Invalid),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub send: u8,
    pub accept: u8,
    pub offset: u64,
    pub length: usize,
    pub capacity: usize,
}
impl Header {
    pub fn decode(b: [u8; 16]) -> Result<Self, Error> {
        let word = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
        let (offset, length, capacity) = (word(2), word(4), word(6));
        let prefix = match word(0) {
            1 if b[8..] == [0; 8] => 16,
            2 if b[8] <= 2 && b[9] <= 2 && b[10..] == [0; 6] => 48,
            _ => return Err(Error::Invalid),
        };
        if offset < prefix || length.max(capacity) > MAX || offset + length.max(capacity) > 4096 {
            return Err(Error::Invalid);
        }
        Ok(Self {
            send: b[8],
            accept: b[9],
            offset: offset as u64,
            length,
            capacity,
        })
    }
}
