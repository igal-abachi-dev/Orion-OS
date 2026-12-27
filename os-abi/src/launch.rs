//! V1 image and startup envelopes. Always parse a private snapshot.
use crate::{CapId, Error};
pub const MAJOR: u64 = 1;
pub const TYPED: u64 = 1;
pub const SELF_WAIT: u64 = 1;
pub const MAX: usize = 368;

pub fn negotiate(major: u64, features: u64) -> Result<(), Error> {
    if (major, features) == (MAJOR, TYPED) {
        Ok(())
    } else {
        Err(Error::Unsupported)
    }
}
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Segment {
    pub handle: u64,
    pub address: u64,
    pub offset: u64,
    pub bytes: u64,
    pub mode: u64,
}
#[repr(C)]
pub struct Image {
    major: u64,
    bytes: u64,
    features: u64,
    pub entry: u64,
    pub stack: u64,
    pub grant: u64,
    pub rows: [Segment; 8],
}
fn words<const N: usize>(bytes: &[u8]) -> Result<[u64; N], Error> {
    let mut data = [0; N];
    for (dst, word) in data.iter_mut().zip(bytes.as_chunks::<8>().0) {
        *dst = u64::from_le_bytes(*word);
    }
    if bytes.len() != N * 8 {
        return Err(Error::Invalid);
    }
    Ok(data)
}
impl Image {
    pub fn decode(snapshot: &[u8]) -> Result<Self, Error> {
        if !(88..=MAX).contains(&snapshot.len()) {
            return Err(Error::Invalid);
        }
        let [major, bytes, features, entry, stack, grant] = words(&snapshot[..48])?;
        negotiate(major, features)?;
        if grant > SELF_WAIT {
            return Err(Error::Denied);
        }
        let (rows, rest) = snapshot[48..].as_chunks::<40>();
        if bytes != snapshot.len() as u64 || !rest.is_empty() {
            return Err(Error::Invalid);
        }
        let mut image = Self {
            major,
            bytes,
            features,
            entry,
            stack,
            grant,
            rows: [Segment::default(); 8],
        };
        for (dst, row) in image.rows.iter_mut().zip(rows) {
            let [handle, address, offset, bytes, mode] = words(row)?;
            *dst = Segment {
                handle,
                address,
                offset,
                bytes,
                mode,
            };
        }
        Ok(image)
    }
    pub fn segments(&self) -> &[Segment] {
        &self.rows[..(self.bytes as usize - 48) / 40]
    }
}
pub fn startup(grant: Option<CapId>) -> [u8; 40] {
    let mut bytes = [0; 40];
    for (dst, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip([
        MAJOR,
        40,
        TYPED,
        u64::from(grant.is_some()),
        grant.map_or(0, CapId::raw),
    ]) {
        dst.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}
pub fn decode_startup(page: &[u8]) -> Result<Option<CapId>, Error> {
    if page.len() != 4096 || page[40..].iter().any(|&x| x != 0) {
        return Err(Error::Invalid);
    }
    let [major, len, features, tag, id] = words(&page[..40])?;
    negotiate(major, features)?;
    match (len, tag, id) {
        (40, 0, 0) => Ok(None),
        (40, SELF_WAIT, raw) => Ok(Some(raw.try_into()?)),
        _ => Err(Error::Invalid),
    }
}

/// ProcLoad mode for a sealed read-only initializer copied into fresh,
/// private RW/NX pages. The original VMO never gains write authority.
pub const PRIVATE_DATA: u64 = 11;
