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
use alloc::vec::Vec;
pub use budget::{Allocation, Budget, Charge, Cost, Pages, Pool, TableFrames, Usage};
pub(crate) use budget::{Backing, Label};
mod index;
pub(crate) use index::{Indexed, Keys};
mod slab;
pub use slab::{ObjectId, Pin, Slab};
/// The only heap growth site in the core. Build an empty buffer with its
/// final capacity and a debit covering all guest allocator pages. Callers
/// initialize no more than count items and retain the debit until drop.
pub(crate) fn reserve<'a, T>(
    payer: &'a Budget<'a>,
    count: usize,
    mut cost: Cost,
) -> Result<(Vec<T>, Charge<'a>), Error> {
    let bytes = size_of::<T>().checked_mul(count).ok_or(Error::Quota)?;
    if bytes == 0 || align_of::<T>() > 4096 {
        return Err(Error::Invalid);
    }
    cost.tables = cost
        .tables
        .checked_add(bytes.div_ceil(4096) as u64)
        .ok_or(Error::Quota)?;
    let charge = payer.charge(cost)?;
    let mut buf = Vec::new();
    buf.try_reserve_exact(count).map_err(|_| Error::Quota)?;
    Ok((buf, charge))
}

#[test]
fn user_e9_rounding_and_size_overflow() {
    let b = Budget::new(
        Cost {
            tables: 2,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    for (bytes, pages) in [(1, 1), (4096, 1), (4097, 2)] {
        let pair = reserve::<u8>(&b, bytes, Cost::default()).unwrap();
        assert_eq!(b.used().tables, pages);
        drop(pair);
    }
    assert!(matches!(
        reserve::<u8>(&b, 8193, Cost::default()),
        Err(Error::Quota)
    ));
    assert!(matches!(
        reserve::<u64>(&b, usize::MAX, Cost::default()),
        Err(Error::Quota)
    ));
    assert_eq!(b.used(), Cost::default());
}

/// Exercise every byte of a multiword allocation, including its final
/// page. Distinct patterns also catch duplicate page-table leaves.
#[cfg(feature = "lab")]
pub fn verify_arena(payer: &Budget<'_>) -> Result<usize, Error> {
    const COUNT: usize = 129;
    let (mut data, _cost) = reserve::<[u8; 4096]>(payer, COUNT, Cost::default())?;
    for i in 0..COUNT {
        data.push([i as u8; 4096]);
    }
    for (i, page) in core::hint::black_box(data.as_slice()).iter().enumerate() {
        if *page != [i as u8; 4096] {
            return Err(Error::Invalid);
        }
    }
    Ok(data.len())
}
