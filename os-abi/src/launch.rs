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

/// Negotiated at ProcCreateEmpty. The image manifest remains byte-for-byte
/// unchanged. Tags 2..=5 are local names defined by the service protocol.
pub const NAMED: u64 = TYPED | 2;
pub const SERVICE: u64 = 2;
pub const DATA: u64 = 3;
pub const AUX: u64 = 4;
pub const CONTROL: u64 = 5;
fn index(tag: u64) -> Result<usize, Error> {
    if !(SERVICE..=CONTROL).contains(&tag) {
        return Err(Error::Invalid);
    }
    Ok((tag - SERVICE) as usize)
}
#[derive(Default)]
pub struct Offers([Option<(CapId, u64)>; 4]);
impl Offers {
    pub fn decode(bytes: &[u8], count: usize) -> Result<Self, Error> {
        if !(1..=4).contains(&count) || bytes.len() != count * 24 {
            return Err(Error::Invalid);
        }
        let mut out = Self::default();
        for chunk in bytes.as_chunks::<24>().0 {
            let [tag, raw, bits] = words(chunk)?;
            let slot = &mut out.0[index(tag)?];
            if slot.is_some() || bits == 0 {
                return Err(Error::Invalid);
            }
            *slot = Some((raw.try_into()?, bits));
        }
        Ok(out)
    }
    pub fn iter(&self) -> impl Iterator<Item = (u64, CapId, u64)> + '_ {
        self.0
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.map(|(h, bits)| (SERVICE + i as u64, h, bits)))
    }
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Names([Option<CapId>; 4]);
impl Names {
    pub fn get(&self, tag: u64) -> Option<CapId> {
        self.0[index(tag).ok()?]
    }
    pub fn insert(&mut self, tag: u64, id: CapId) -> Result<(), Error> {
        let slot = &mut self.0[index(tag)?];
        if slot.is_some() {
            return Err(Error::Invalid);
        }
        *slot = Some(id);
        Ok(())
    }
    pub fn encode(self, me: Option<CapId>) -> [u8; 72] {
        let mut b = [0; 72];
        let mut header = startup(me);
        header[8..16].copy_from_slice(&72u64.to_le_bytes());
        header[16..24].copy_from_slice(&NAMED.to_le_bytes());
        b[..40].copy_from_slice(&header);
        for (dst, h) in b[40..].as_chunks_mut::<8>().0.iter_mut().zip(self.0) {
            dst.copy_from_slice(&h.map_or(0, CapId::raw).to_le_bytes());
        }
        b
    }
    pub fn decode(page: &[u8]) -> Result<(Option<CapId>, Self), Error> {
        if page.len() != 4096 || page[72..].iter().any(|&v| v != 0) {
            return Err(Error::Invalid);
        }
        let [MAJOR, 72, NAMED, tag, raw] = words(&page[..40])? else {
            return Err(Error::Invalid);
        };
        let me = match (tag, raw) {
            (0, 0) => None,
            (SELF_WAIT, v) => Some(v.try_into()?),
            _ => return Err(Error::Invalid),
        };
        let mut names = Self::default();
        for (dst, raw) in names.0.iter_mut().zip(words::<4>(&page[40..72])?) {
            if raw != 0 {
                *dst = Some(raw.try_into()?);
            }
        }
        if names.0.iter().all(Option::is_none) {
            return Err(Error::Invalid);
        }
        Ok((me, names))
    }
}
