use super::Bitmap;
use crate::hal::{Frame, Frames};
use core::cell::{Cell, RefCell};
use quartz_abi::Error;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub pages: u64,
    pub tables: u64,
    pub objects: u64,
    pub slots: u64,
    pub pinned: u64,
    pub queued: u64,
    pub threads: u64,
    pub cpu_ns: u64,
}
impl Cost {
    pub fn pages(n: u64) -> Self {
        Self {
            pages: n,
            ..Self::default()
        }
    }
    fn subtract(self, n: Self) -> Result<Self, Error> {
        macro_rules! checked{($($field:ident),*)=>{Self{$($field:self.$field.checked_sub(n.$field).ok_or(Error::Quota)?),*}}}
        Ok(checked!(
            pages, tables, objects, slots, pinned, queued, threads, cpu_ns
        ))
    }
}

/// Single-kernel-lock accounting. Each child holds its entire limit against
/// the parent. The parent cannot disappear while descendants retain charges.
pub struct Budget<'p> {
    limit: Cost,
    used: Cell<Cost>,
    _parent: Option<Charge<'p>>,
}
#[must_use]
pub struct Charge<'a> {
    used: &'a Cell<Cost>,
    cost: Cost,
}
impl Drop for Charge<'_> {
    fn drop(&mut self) {
        self.used
            .set(self.used.get().subtract(self.cost).expect("live charge"));
    }
}
impl Budget<'static> {
    pub fn new(limit: Cost, reserve: Cost) -> Result<Self, Error> {
        Ok(Self {
            limit: limit.subtract(reserve)?,
            used: Cell::default(),
            _parent: None,
        })
    }
}
impl Budget<'_> {
    pub fn used(&self) -> Cost {
        self.used.get()
    }
    pub fn available(&self) -> Cost {
        self.limit.subtract(self.used()).expect("budget invariant")
    }
    pub fn charge(&self, cost: Cost) -> Result<Charge<'_>, Error> {
        let remaining = self.available().subtract(cost)?;
        self.used.set(self.limit.subtract(remaining)?);
        Ok(Charge {
            used: &self.used,
            cost,
        })
    }
    pub fn child(&self, limit: Cost) -> Result<Budget<'_>, Error> {
        Ok(Budget {
            limit,
            used: Cell::default(),
            _parent: Some(self.charge(limit)?),
        })
    }
}

/// Owns its bitmap, preventing external raw free while a lease is live.
/// Access is serialized on the BSP. Never call a HAL method under a borrow.
pub struct Pool<'b> {
    reserve: u64,
    bitmap: RefCell<Bitmap<'b>>,
}
#[must_use]
pub struct Pages<'a, 'b, const N: usize> {
    pool: &'a Pool<'b>,
    frames: [Frame; N],
    _charge: Charge<'a>,
}
impl<const N: usize> Pages<'_, '_, N> {
    pub fn frames(&self) -> &[Frame; N] {
        &self.frames
    }
}
impl<const N: usize> Drop for Pages<'_, '_, N> {
    fn drop(&mut self) {
        self.pool.rollback(&self.frames);
    }
}
impl<'b> Pool<'b> {
    pub fn new(bitmap: Bitmap<'b>) -> Self {
        Self::with_reserve(bitmap, 1)
    }
    pub fn with_reserve(bitmap: Bitmap<'b>, reserve: u64) -> Self {
        Self {
            reserve,
            bitmap: RefCell::new(bitmap),
        }
    }
    pub fn remaining(&self) -> u64 {
        self.bitmap.borrow().remaining()
    }
    fn rollback(&self, frames: &[Frame]) {
        let mut map = self.bitmap.borrow_mut();
        for &frame in frames {
            map.free(frame).expect("exclusive lease");
        }
    }
    pub fn take_zeroed<'a, const N: usize>(
        &'a self,
        budget: &'a Budget<'_>,
        hal: &mut impl Frames,
    ) -> Result<Pages<'a, 'b, N>, Error> {
        if N == 0 {
            return Err(Error::Invalid);
        }
        if self.remaining().saturating_sub(self.reserve) < N as u64 {
            return Err(Error::Quota);
        }
        let charge = budget.charge(Cost::pages(N as u64))?;
        let mut frames = [Frame::from_address(0)?; N];
        for i in 0..N {
            let next = self.bitmap.borrow_mut().allocate();
            match next {
                Ok(frame) => frames[i] = frame,
                Err(e) => {
                    self.rollback(&frames[..i]);
                    return Err(e);
                }
            }
        }
        for &frame in &frames {
            if let Err(e) = hal.zero(frame) {
                self.rollback(&frames);
                return Err(e);
            }
        }
        Ok(Pages {
            pool: self,
            frames,
            _charge: charge,
        })
    }
    pub fn release<const N: usize>(&self, pages: Pages<'_, 'b, N>) -> Result<(), Error> {
        if !core::ptr::eq(self, pages.pool) {
            return Err(Error::Denied);
        }
        drop(pages);
        Ok(())
    }
}
