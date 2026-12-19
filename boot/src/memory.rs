//! Bounded sweep over physical byte intervals. Reserved ranges win all ties.
use crate::{Phys, Region, Virt};

pub const PAGE: u64 = 4096;
#[derive(Debug, PartialEq, Eq)]
pub enum MapError {
    Overflow,
    Empty,
    InvalidMap,
    Capacity,
}

impl Region {
    pub fn end(self) -> Result<u64, MapError> {
        if self.bytes == 0 {
            return Err(MapError::Empty);
        }
        self.base
            .0
            .checked_add(self.bytes)
            .ok_or(MapError::Overflow)
    }
    /// The initial x86 profile uses four-level translation.
    pub fn direct(self, offset: Virt) -> Result<Virt, MapError> {
        if offset.0 < 0xffff800000000000 || !offset.0.is_multiple_of(PAGE) {
            return Err(MapError::InvalidMap);
        }
        let last = self.end()? - 1;
        offset.0.checked_add(last).ok_or(MapError::Overflow)?;
        Ok(Virt(offset.0 + self.base.0))
    }
}

/// Supply all non-usable firmware ranges plus reservations for the boot
/// archive, image, page tables, loader, stacks and any framebuffer. Output
/// is valid only on success. Bounds on the loader arrays limit the O(n²) sweep.
pub fn normalize<'a>(
    ram: &[Region],
    reserved: &[Region],
    direct: Virt,
    out: &'a mut [Region],
) -> Result<&'a [Region], MapError> {
    Region {
        base: Phys(0),
        bytes: 1,
    }
    .direct(direct)?;
    for range in ram {
        range.direct(direct)?;
    }
    for range in reserved {
        range.end()?;
    }
    let mut cursor = 0;
    let mut count = 0;
    let mut start = None;
    loop {
        let mut next = u64::MAX;
        let mut usable = false;
        for (ranges, allow) in [(ram, true), (reserved, false)] {
            for r in ranges {
                let end = r.base.0 + r.bytes;
                if cursor < r.base.0 {
                    next = next.min(r.base.0);
                } else if cursor < end {
                    next = next.min(end);
                    usable = allow;
                }
            }
        }
        if usable {
            start.get_or_insert(cursor);
        } else if let Some(lo) = start.take() {
            let base = lo
                .checked_next_multiple_of(PAGE)
                .ok_or(MapError::Overflow)?;
            let end = cursor & !(PAGE - 1);
            if end > base {
                *out.get_mut(count).ok_or(MapError::Capacity)? = Region {
                    base: Phys(base),
                    bytes: end - base,
                };
                count += 1;
            }
        }
        if next == u64::MAX {
            break;
        }
        cursor = next;
    }
    Ok(&out[..count])
}
