use super::Bitmap;
use crate::hal::{Frame, Frames};
use alloc::vec::Vec;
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
            pages, tables, objects, slots, pinned, queued, threads
        ))
    }
    fn excess(self, floor: Self) -> Self {
        macro_rules! delta{($($field:ident),*)=>{Self{$($field:self.$field.saturating_sub(floor.$field)),*}}}
        delta!(pages, tables, objects, slots, pinned, queued, threads)
    }
    fn pressure(self, limit: Self, high: bool) -> bool {
        let over = |used: u64, max: u64| {
            max != 0
                && if high {
                    u128::from(used) * 5 > u128::from(max) * 3
                } else {
                    u128::from(used) * 5 >= u128::from(max) * 4
                }
        };
        over(self.pages, limit.pages)
            || over(self.tables, limit.tables)
            || over(self.slots, limit.slots)
            || over(self.objects, limit.objects)
            || over(self.pinned, limit.pinned)
            || over(self.queued, limit.queued)
            || over(self.threads, limit.threads)
    }
}

mod accounting;
pub(crate) use accounting::Label;
pub use accounting::{Allocation, Usage};

/// Under the kernel lock each parent holds max(guarantee, actual) per
/// resource. Debit ancestors first so refusal never changes a descendant.
pub struct Budget<'p> {
    limit: Cost,
    used: Cell<Cost>,
    reservation: Option<Charge<'p>>,
    depth: u8,
    high: Cell<bool>,
    changed: Cell<bool>,
    closed: Cell<bool>,
    stats: [Cell<Usage>; accounting::KINDS],
}
#[must_use]
pub struct Charge<'a> {
    owner: &'a Budget<'a>,
    cost: Cost,
}
impl Charge<'_> {
    pub(crate) fn payer_key(&self) -> u64 {
        core::ptr::from_ref(self.owner).addr() as u64
    }
    pub(crate) fn billed_to(&self, budget: &Budget<'_>) -> bool {
        core::ptr::eq(self.owner, budget)
    }
}
impl Drop for Charge<'_> {
    fn drop(&mut self) {
        self.owner.refund(self.cost);
    }
}
impl Budget<'static> {
    pub fn new(limit: Cost, reserve: Cost) -> Result<Self, Error> {
        Ok(Self {
            limit: limit.subtract(reserve)?,
            used: Cell::default(),
            reservation: None,
            depth: 0,
            high: Cell::new(false),
            changed: Cell::new(false),
            closed: Cell::new(false),
            stats: Default::default(),
        })
    }
}
impl Budget<'_> {
    pub(crate) fn under(&self, root: &Budget<'_>) -> bool {
        core::iter::successors(Some(self), |b| b.reservation.as_ref().map(|c| c.owner))
            .any(|b| core::ptr::eq(b, root))
    }
    pub fn used(&self) -> Cost {
        self.used.get()
    }
    pub fn available(&self) -> Cost {
        self.limit.subtract(self.used()).expect("budget invariant")
    }
    fn commit(&self, next: Cost) {
        self.used.set(next);
        let pressure = next.pressure(self.limit, self.high.get());
        if self.high.replace(pressure) != pressure {
            self.changed.set(true);
        }
    }
    /// Edge notifications coalesce. Consumers always re-read the latest level.
    pub fn take_pressure_change(&self) -> Option<bool> {
        self.changed.replace(false).then(|| self.high.get())
    }
    pub fn under_pressure(&self) -> bool {
        self.high.get()
    }
    fn debit(&self, cost: Cost) -> Result<(), Error> {
        let next = self.limit.subtract(self.available().subtract(cost)?)?;
        if let Some(r) = &self.reservation {
            let extra = next.excess(r.cost).subtract(self.used().excess(r.cost))?;
            if extra != Cost::default() {
                r.owner.debit(extra)?;
            }
        }
        self.commit(next);
        Ok(())
    }
    fn refund(&self, cost: Cost) {
        if cost == Cost::default() {
            return;
        }
        let next = self.used().subtract(cost).expect("live charge");
        if let Some(r) = &self.reservation {
            let extra = self
                .used()
                .excess(r.cost)
                .subtract(next.excess(r.cost))
                .expect("monotone refund");
            r.owner.refund(extra);
        }
        self.commit(next);
    }
    pub(crate) fn close_admission(&self) {
        self.closed.set(true);
    }
    pub fn charge(&self, cost: Cost) -> Result<Charge<'_>, Error> {
        if core::iter::successors(Some(self), |b| b.reservation.as_ref().map(|c| c.owner))
            .any(|b| b.closed.get())
        {
            return Err(Error::Denied);
        }
        self.debit(cost)?;
        Ok(Charge { owner: self, cost })
    }
    pub fn child(&self, limit: Cost) -> Result<Budget<'_>, Error> {
        self.child_with_limits(limit, limit)
    }
    pub fn child_with_limits(&self, guarantee: Cost, maximum: Cost) -> Result<Budget<'_>, Error> {
        maximum.subtract(guarantee)?;
        self.limit.subtract(maximum)?;
        // Bound stack use for propagation while on the single BSP stack.
        if self.depth >= 16 {
            return Err(Error::Quota);
        }
        Ok(Budget {
            limit: maximum,
            used: Cell::default(),
            reservation: Some(self.charge(guarantee)?),
            depth: self.depth + 1,
            high: Cell::new(false),
            changed: Cell::new(false),
            closed: Cell::new(false),
            stats: Default::default(),
        })
    }
}

/// Owns its bitmap, preventing external raw free while a lease is live.
/// Access is serialized on the BSP. Never call a HAL method under a borrow.
pub struct Pool<'b> {
    reserve: u64,
    bitmap: RefCell<Bitmap<'b>>,
}

/// A single VMO lease over independently allocated physical frames.
pub(crate) struct Backing<'a, 'b> {
    pool: &'a Pool<'b>,
    pub frames: Vec<Frame>,
    _charge: Charge<'a>,
    _usage: Label<'a>,
}
impl Drop for Backing<'_, '_> {
    fn drop(&mut self) {
        self.pool.rollback(&self.frames);
    }
}
impl<'b> Pool<'b> {
    pub(crate) fn backing<'a>(
        &'a self,
        b: &'a Budget<'_>,
        count: u64,
        hal: &mut impl Frames,
    ) -> Result<Backing<'a, 'b>, Error> {
        if count == 0 || count > self.remaining().saturating_sub(self.reserve) {
            return Err(Error::Quota);
        }
        let storage = count
            .checked_mul(size_of::<Frame>() as u64)
            .ok_or(Error::Quota)?;
        let (frames, charge) = super::reserve(
            b,
            usize::try_from(count).map_err(|_| Error::Quota)?,
            Cost {
                pages: count,
                ..Cost::default()
            },
        )?;
        let mut pages = Backing {
            pool: self,
            frames,
            _charge: charge,
            _usage: b.label(
                Allocation::Data,
                count.checked_mul(4096).ok_or(Error::Quota)?,
                storage,
            )?,
        };
        for _ in 0..count {
            let frame = self.bitmap.borrow_mut().allocate()?;
            pages.frames.push(frame);
        }
        // Complete the reservation before any reentrant HAL callback.
        for &frame in &pages.frames {
            hal.zero(frame)?;
        }
        pages._usage.publish();
        Ok(pages)
    }
}

/// One ownership bit per physical frame. Detach and invalidate each table
/// before release. Losing the owner must never recycle a live hardware page.
#[must_use]
pub struct TableFrames<'a, 'b> {
    pool: &'a Pool<'b>,
    budget: &'a Budget<'a>,
    owned: &'a mut [u64],
    count: usize,
}
impl<'a, 'b> TableFrames<'a, 'b> {
    pub fn new(
        pool: &'a Pool<'b>,
        budget: &'a Budget<'a>,
        owned: &'a mut [u64],
    ) -> Result<Self, Error> {
        if owned.len() < pool.bitmap.borrow().plane_words() || owned.iter().any(|w| *w != 0) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            pool,
            budget,
            owned,
            count: 0,
        })
    }
    pub fn billed_to(&self, budget: &Budget<'_>) -> bool {
        core::ptr::eq(self.budget, budget)
    }
    pub fn count(&self) -> usize {
        self.count
    }
    fn bit(f: Frame) -> (usize, u64) {
        ((f.index() / 64) as usize, 1 << (f.index() % 64))
    }
    pub fn contains(&self, f: Frame) -> bool {
        let (i, mask) = Self::bit(f);
        self.owned.get(i).is_some_and(|w| w & mask != 0)
    }
    /// A usable span alone cannot establish ownership. Exclude free frames,
    /// bitmap storage, holes and live tables before installing user PTEs.
    pub fn is_data(&self, f: Frame) -> bool {
        self.pool.bitmap.borrow().allocated(f) && !self.contains(f)
    }
    fn cost() -> Cost {
        Cost {
            tables: 1,
            ..Cost::default()
        }
    }
    pub fn take(&mut self, zero: impl FnOnce(Frame) -> Result<(), Error>) -> Result<Frame, Error> {
        if self.pool.remaining() <= self.pool.reserve {
            return Err(Error::Quota);
        }
        let mut charge = self.budget.charge(Self::cost())?;
        let label = self.budget.label(Allocation::Table, 4096, 0)?;
        let frame = self.pool.bitmap.borrow_mut().allocate()?;
        if let Err(e) = zero(frame) {
            self.pool.rollback(&[frame]);
            return Err(e);
        }
        let (i, mask) = Self::bit(frame);
        assert_eq!(self.owned[i] & mask, 0);
        self.owned[i] |= mask;
        self.count += 1;
        // Transfer the debit to the membership bit until explicit release.
        charge.cost = Cost::default();
        label.publish();
        core::mem::forget(label);
        Ok(frame)
    }
    pub fn release(&mut self, frame: Frame) -> Result<(), Error> {
        if !self.contains(frame) {
            return Err(Error::Denied);
        }
        let (i, mask) = Self::bit(frame);
        self.owned[i] &= !mask;
        self.count -= 1;
        self.pool.rollback(&[frame]);
        self.budget.refund(Self::cost());
        self.budget.release_table();
        Ok(())
    }
}
#[must_use]
pub struct Pages<'a, 'b, const N: usize> {
    pool: &'a Pool<'b>,
    frames: [Frame; N],
    _charge: Charge<'a>,
    _label: Label<'a>,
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
        let label = budget.label(
            Allocation::Data,
            (N as u64).checked_mul(4096).ok_or(Error::Quota)?,
            0,
        )?;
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
        label.publish();
        Ok(Pages {
            pool: self,
            frames,
            _charge: charge,
            _label: label,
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

#[test]
fn ipc_c4_closed_ancestor_refuses_even_guaranteed_capacity_but_retains_pins() {
    let limit = Cost {
        pinned: 8,
        ..Cost::pages(8)
    };
    let root = Budget::new(limit, Cost::default()).unwrap();
    let group = root.child_with_limits(Cost::default(), limit).unwrap();
    let child = group.child_with_limits(Cost::pages(2), limit).unwrap();
    let lease = child
        .charge(Cost {
            pinned: 1,
            ..Cost::pages(1)
        })
        .unwrap();
    group.close_admission();
    group.close_admission();
    assert!(child.under(&group));
    assert!(matches!(child.charge(Cost::pages(1)), Err(Error::Denied)));
    assert!(matches!(child.child(Cost::pages(1)), Err(Error::Denied)));
    assert_eq!(root.used().pinned, 1);
    drop(lease);
    assert_eq!(root.used(), Cost::pages(2));
    drop(child);
    assert_eq!(root.used(), Cost::default());
}
