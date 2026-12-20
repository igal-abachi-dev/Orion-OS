mod bitmap;
mod runs;
use crate::hal::PAGE_BYTES;
use quartz_abi::Error;
pub use runs::PageRuns;

/// Page-aligned direct-map leaves contained in one normalized RAM span.
pub fn ram_leaves(
    h: u64,
    mut base: u64,
    end: u64,
) -> Result<impl Iterator<Item = (u64, u64)>, Error> {
    if base >= end
        || [base, end, h].iter().any(|x| !x.is_multiple_of(PAGE_BYTES))
        || h.checked_add(end - 1).is_none()
    {
        return Err(Error::Invalid);
    }
    Ok(core::iter::from_fn(move || {
        if base == end {
            return None;
        }
        let p = base;
        let big = 512 * PAGE_BYTES;
        let len = if p.is_multiple_of(big) && h.is_multiple_of(big) && end - p >= big {
            big
        } else {
            PAGE_BYTES
        };
        base += len;
        Some((p, len))
    }))
}

/// Worst case for a contiguous 4-level mapping. Exclude the existing
/// root, charge each intersected child table once even at a boundary.
pub fn table_pages(base: u64, bytes: u64) -> Result<u64, Error> {
    let end = base.checked_add(bytes).ok_or(Error::Invalid)?;
    if bytes == 0 || !base.is_multiple_of(PAGE_BYTES) || !bytes.is_multiple_of(PAGE_BYTES) {
        return Err(Error::Invalid);
    }
    Ok([21, 30, 39]
        .into_iter()
        .map(|n| ((end - 1) >> n) - (base >> n) + 1)
        .sum())
}
pub use bitmap::Bitmap;
mod budget;
pub(crate) use budget::{Backing, Label, MappingCharge};
/// Reserve before publication so no allocation is needed on rollback.
pub(crate) fn vacant<T>(
    rows: &mut alloc::vec::Vec<Option<T>>,
    limit: usize,
) -> Result<usize, Error> {
    if let Some(i) = rows.iter().position(Option::is_none) {
        return Ok(i);
    }
    if rows.len() >= limit {
        return Err(Error::Quota);
    }
    rows.try_reserve(1).map_err(|_| Error::Quota)?;
    rows.push(None);
    Ok(rows.len() - 1)
}
pub use budget::{Allocation, Budget, Charge, Cost, Pages, Pool, TableFrames, Usage};
mod slab;
pub use slab::{ObjectId, Pin, Slab};
