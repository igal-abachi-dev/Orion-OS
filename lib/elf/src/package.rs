//! Host-planned, fixed-order RX, R and private data segments. The boot
//! archive digest covers both this layout and all initialization bytes.
use super::{Access, Error, PAGE, Plan, Segment, size, word};
use quartz_abi::launch::{MAJOR, PRIVATE_DATA, SELF_WAIT, TYPED};
const MAGIC: &[u8; 8] = b"QZSEG001";
const HEADER: usize = 88;
const ORDER: [Access; 3] = [Access::ReadExecute, Access::Read, Access::ReadWrite];

pub struct Package<'a> {
    pub entry: u64,
    pub rows: [Segment<'a>; 3],
}
impl Package<'_> {
    pub fn manifest(&self, handles: [u64; 3]) -> [u64; 21] {
        let mut words = [0; 21];
        words[..6].copy_from_slice(&[MAJOR, 168, TYPED, self.entry, 0x6000_0000, SELF_WAIT]);
        for (i, segment) in self.rows.iter().enumerate() {
            let p = 6 + i * 5;
            words[p..p + 5].copy_from_slice(&[
                handles[i],
                segment.address,
                0,
                segment.pages() * PAGE,
                [5, 1, PRIVATE_DATA][i],
            ]);
        }
        words
    }
}
pub fn encode(plan: &Plan<'_>, out: &mut [u8]) -> Result<usize, Error> {
    if plan.segments().len() != 3 || out.len() < HEADER {
        return Err(Error::Invalid);
    }
    out[..8].copy_from_slice(MAGIC);
    out[8..16].copy_from_slice(&plan.entry.to_le_bytes());
    let mut cursor = HEADER;
    for (i, s) in plan.segments().iter().enumerate() {
        if s.access != ORDER[i] {
            return Err(Error::Invalid);
        }
        let p = 16 + 24 * i;
        for (dst, value) in out[p..p + 24].as_chunks_mut::<8>().0.iter_mut().zip([
            s.address,
            s.bytes,
            s.data.len() as u64,
        ]) {
            dst.copy_from_slice(&value.to_le_bytes());
        }
        let end = cursor.checked_add(s.data.len()).ok_or(Error::Invalid)?;
        out.get_mut(cursor..end)
            .ok_or(Error::Invalid)?
            .copy_from_slice(s.data);
        cursor = end;
    }
    decode(&out[..cursor])?;
    Ok(cursor)
}
pub fn decode(bytes: &[u8]) -> Result<Package<'_>, Error> {
    if bytes.get(..8) != Some(MAGIC) {
        return Err(Error::Invalid);
    }
    let number = |i| word(bytes, i).map(u64::from_le_bytes);
    let entry = number(8)?;
    let mut cursor = HEADER;
    let mut minimum = 0x400000;
    let mut rows = [Segment {
        address: 0,
        access: Access::Read,
        data: &[],
        bytes: 0,
    }; 3];
    for (i, row) in rows.iter_mut().enumerate() {
        let p = 16 + 24 * i;
        let address = number(p)?;
        let length = number(p + 8)?;
        let file = number(p + 16)?;
        if address < minimum
            || !address.is_multiple_of(PAGE)
            || length == 0
            || file > length
            || (i == 0 && (entry != address || file == 0))
        {
            return Err(Error::Invalid);
        }
        minimum = address
            .checked_add(length)
            .filter(|&end| end <= 0x800000)
            .ok_or(Error::Invalid)?
            .next_multiple_of(PAGE);
        let end = cursor.checked_add(size(file)?).ok_or(Error::Invalid)?;
        *row = Segment {
            address,
            access: ORDER[i],
            data: bytes.get(cursor..end).ok_or(Error::Invalid)?,
            bytes: length,
        };
        cursor = end;
    }
    if bytes.len() != cursor {
        return Err(Error::Invalid);
    }
    Ok(Package { entry, rows })
}
