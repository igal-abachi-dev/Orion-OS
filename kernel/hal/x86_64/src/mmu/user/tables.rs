//! Physical table ownership and the single supervisor-only write window.
use super::*;
use quartz_core::mem::TableFrames;

pub(crate) struct Setup {
    hw: Hardware,
    pub(super) cpu: Option<crate::traps::xstate::Cpu>,
    ledger: &'static mut [u64],
}
impl Setup {
    pub(crate) fn bind<'a>(
        &'a mut self,
        pool: &'a Pool<'static>,
        budget: &'a Budget<'a>,
    ) -> Checked<User<'a>> {
        Ok(User {
            roots: core::array::from_fn(|_| None),
            hw: &mut self.hw,
            cpu: self.cpu.as_ref(),
            frames: TableFrames::new(pool, budget, self.ledger)?,
            #[cfg(feature = "lab")]
            fault_copy: core::cell::Cell::new(None),
        })
    }
}

pub(super) struct Hardware {
    pub(super) t: Tables,
    pub(super) child: u64,
    spans: &'static [quartz_boot::Region],
    metadata: core::ops::Range<u64>,
    window: u64,
    direct: u64,
}

impl Hardware {
    pub(super) fn owns(&self, p: u64) -> bool {
        p.is_multiple_of(PAGE)
            && !self.metadata.contains(&p)
            && self
                .spans
                .iter()
                .any(|r| p >= r.base.0 && p - r.base.0 < r.bytes)
    }

    // None clears a fresh lease. Some writes an aligned table or clock word.
    fn write(&mut self, p: u64, entry: Option<(usize, u64)>) -> Checked<()> {
        if !self.owns(p) || entry.is_some_and(|(i, _)| i >= 512) {
            return Err(Error::Denied);
        }
        if self.t.load(self.window, ZERO, 12) != Ok(0) {
            return Err(Error::Busy);
        }
        self.t
            .store(self.window, ZERO, 12, p | RW)
            .map_err(|_| Error::Invalid)?;
        invalidate(ZERO);
        // SAFETY: On the masked BSP this scratch page is the only writable
        // alias of a fresh lease, verified table or stopped reader's clock
        // frame. All writes are aligned and within the frame.
        unsafe {
            let ptr = ZERO as *mut u64;
            match entry {
                Some((i, v)) => ptr.add(i).write_volatile(v),
                None => ptr.write_bytes(0, 512),
            }
        }
        self.t
            .store(self.window, ZERO, 12, 0)
            .expect("reserved zero slot");
        invalidate(ZERO);
        Ok(())
    }
}

impl Frames for User<'_> {
    fn zero(&mut self, f: Frame) -> Checked<()> {
        if !self.frames.is_data(f) {
            return Err(Error::Denied);
        }
        self.hw.write(f.address(), None)
    }
}
impl<'a> User<'a> {
    pub(super) fn write_clock(&mut self, s: Space, m: Mapping, now: u64) -> Checked<()> {
        use core::sync::atomic::{AtomicU64, Ordering};
        static VERSION: AtomicU64 = AtomicU64::new(2);
        if !m.user
            || m.access != Access::Read
            || !self.frames.is_data(m.frame)
            || self.leaf_in(s, quartz_abi::time::PAGE).map(|x| x & !0x60)
                != Some(self.encode(Some(m))?)
        {
            return Err(Error::Denied);
        }
        let sequence = VERSION.fetch_add(2, Ordering::Relaxed);
        let p = m.frame.address();
        self.hw.write(p, Some((0, sequence | 1)))?;
        self.hw.write(p, Some((1, now)))?;
        self.hw.write(p, Some((0, sequence)))
    }
    pub(super) fn index(s: Space) -> Checked<usize> {
        usize::try_from(s.0.checked_sub(3).ok_or(Error::Denied)?).map_err(|_| Error::Denied)
    }
    pub(crate) fn attach(&mut self, s: Space, payer: &'a Budget<'a>) -> Checked<()> {
        let slot = self.roots.get_mut(Self::index(s)?).ok_or(Error::Quota)?;
        if slot.is_some() {
            return Err(Error::Busy);
        }
        let reservation = payer.charge(quartz_core::mem::Cost {
            tables: 1,
            ..Default::default()
        })?;
        let frame = self.frames.take(|f| {
            self.hw.write(f.address(), None)?;
            // Share only the immutable upper-half links, including the
            // supervisor scratch window. Publish after the entire copy.
            for i in 256..512 {
                let entry = self
                    .hw
                    .t
                    .load(self.hw.t.root, (i as u64) << 39, 39)
                    .map_err(|_| Error::Invalid)?;
                if entry & 4 != 0 {
                    return Err(Error::Denied);
                }
                if entry != 0 {
                    self.hw.write(f.address(), Some((i, entry)))?;
                }
            }
            Ok(())
        })?;
        *slot = Some(Root {
            frame,
            payer,
            _reservation: reservation,
        });
        Ok(())
    }
    #[cfg(feature = "lab")]
    pub(crate) fn empty_root(&self, s: Space) -> bool {
        self.root(s)
            .is_ok_and(|p| (0..256).all(|i| self.load(p, i << 39, 39) == Ok(0)))
    }
    pub(super) fn detach(&mut self, s: Space) -> Checked<()> {
        let index = Self::index(s)?;
        let p = self.root(s)?;
        if p == controls().0 {
            return Err(Error::Busy);
        }
        for i in 0..256 {
            if self.load(p, i << 39, 39)? != 0 {
                return Err(Error::Busy);
            }
        }
        self.frames.release(Frame::from_address(p)?)?;
        self.roots[index] = None;
        Ok(())
    }
    /// Also called on partial construction, after dropping the VM.
    pub(crate) fn cleanup(&mut self) -> Checked<()> {
        self.activate(LAB)?;
        for i in 0..self.roots.len() {
            if self.roots[i].is_some() {
                self.detach(Space(i as u64 + 3))?;
            }
        }
        if self.frames.count() != 0 {
            return Err(Error::Busy);
        }
        Ok(())
    }
    pub(super) fn owns(&self, p: u64) -> bool {
        self.hw.owns(p) && Frame::from_address(p).is_ok_and(|f| self.frames.is_data(f))
    }
    fn load(&self, p: u64, va: u64, shift: u32) -> Checked<u64> {
        if p == self.hw.t.root || p == self.hw.child {
            return self.hw.t.load(p, va, shift).map_err(|_| Error::Invalid);
        }
        if !self.frames.contains(Frame::from_address(p)?) {
            return Err(Error::Denied);
        }
        let addr = self.hw.direct + p + ((va >> shift) & 511) * 8;
        // SAFETY: Active lease in normalized, directly mapped RAM. Read
        // one aligned entry through the read-only alias, observing A/D.
        Ok(unsafe { (addr as *const u64).read_volatile() })
    }
    fn store(&mut self, p: u64, va: u64, shift: u32, v: u64) {
        if p == self.hw.t.root || p == self.hw.child {
            self.hw.t.store(p, va, shift, v).expect("bootstrap root");
        } else {
            assert!(
                self.frames
                    .contains(Frame::from_address(p).expect("aligned table"))
            );
            let i = ((va >> shift) & 511) as usize;
            self.hw
                .write(p, Some((i, v)))
                .expect("exclusive table window");
        }
    }
    fn release(&mut self, p: u64) {
        self.frames
            .release(Frame::from_address(p).expect("aligned table"))
            .expect("detached table");
    }
    // Build the missing tail in private, then publish with one parent store.
    fn grow(&mut self, path: &mut [u64; 4], i: usize, va: u64, new: u64) -> Checked<()> {
        let shifts = [39, 30, 21];
        for j in i + 1..4 {
            match self.frames.take(|f| self.hw.write(f.address(), None)) {
                Ok(f) => path[j] = f.address(),
                Err(e) => {
                    for &p in &path[i + 1..j] {
                        self.release(p);
                    }
                    return Err(e);
                }
            }
        }
        self.store(path[3], va, 12, new);
        for j in (i..3).rev() {
            self.store(path[j], va, shifts[j], path[j + 1] | 7);
        }
        invalidate(va);
        Ok(())
    }
    pub(super) fn install(&mut self, space: Space, va: u64, old: u64, new: u64) -> Checked<()> {
        let mut path = [self.root(space)?; 4];
        let shifts = [39, 30, 21];
        for (i, s) in shifts.into_iter().enumerate() {
            let parent = path[i];
            let v = self.load(parent, va, s)?;
            if v == 0 {
                if old != 0 {
                    return Err(Error::Stale);
                }
                if new == 0 {
                    return Ok(());
                }
                return self.grow(&mut path, i, va, new);
            } else {
                if v & (NX | 0x87) != 7 {
                    return Err(Error::Denied);
                }
                path[i + 1] = v & MASK;
            }
        }
        let pt = path[3];
        if self.load(pt, va, 12)? & !0x60 != old {
            return Err(Error::Stale);
        }
        self.store(pt, va, 12, new);
        invalidate(va);
        if new == 0 {
            // Each empty table has a single parent. Reclaim bottom-up, detaching
            // it before reuse. All its former leaves have been invalidated.
            for i in (0..3).rev() {
                let p = path[i + 1];
                if (0..512).any(|j| self.load(p, j << 12, 12).expect("table") != 0) {
                    break;
                }
                self.store(path[i], va, shifts[i], 0);
                invalidate(va);
                self.release(p);
            }
        }
        Ok(())
    }

    pub(super) fn leaf_in(&self, s: Space, va: u64) -> Option<u64> {
        let mut t = self.root(s).ok()?;
        for s in [39, 30, 21] {
            let v = self.load(t, va, s).ok()?;
            if v & (NX | 0x87) != 7 {
                return None;
            }
            t = v & MASK;
        }
        self.load(t, va, 12)
            .ok()
            .map(|v| v & !0x60)
            .filter(|v| v & 5 == 5)
    }
}

pub(super) fn setup(mut t: Tables, state: &'static State) -> Checked<(Setup, Pool<'static>)> {
    let spans = &state.spans[..state.info.range_count as usize];
    let r = spans.iter().max_by_key(|r| r.bytes).ok_or(Error::Quota)?;
    let end = spans
        .last()
        .ok_or(Error::Invalid)?
        .end()
        .map_err(|_| Error::Invalid)?;
    let words = Bitmap::words_for(end)?;
    // A third bit plane tracks only leased table frames. Exclude the
    // page-rounded plane from usable RAM before seeding the allocator.
    let ledger_bytes = (words as u64 * 4)
        .checked_next_multiple_of(PAGE)
        .ok_or(Error::Invalid)?;
    // Reserve whole frame chunks before seeding the pool. The arena
    // precedes the table ledger and bitmap in both address spaces.
    let arena = crate::heap::capacity(r.bytes);
    if arena == 0 {
        return Err(Error::Quota);
    }
    let prefix_bytes = arena.checked_add(ledger_bytes).ok_or(Error::Quota)?;
    let bytes = (words as u64 * 8)
        .checked_next_multiple_of(PAGE)
        .and_then(|n| n.checked_add(prefix_bytes))
        .ok_or(Error::Invalid)?;
    if bytes >= r.bytes || bytes > isize::MAX as u64 {
        return Err(Error::Quota);
    }
    let base = r.base.0;
    let start = base + bytes;
    for p in (base..start).step_by(4096) {
        let va = METADATA.checked_add(p - base).ok_or(Error::Invalid)?;
        t.map(va, p, RW).map_err(|_| Error::Quota)?;
        invalidate(va);
    }
    // Reserve a walk to a non-present leaf before cloning the upper half.
    t.map(ZERO, 0, 0).map_err(|_| Error::Invalid)?;
    let mut window = t.root;
    for shift in [39, 30, 21] {
        window = t.load(window, ZERO, shift).map_err(|_| Error::Invalid)? & MASK;
    }
    let prefix = (ledger_bytes / 8) as usize;
    // SAFETY: The unique Tables token is consumed exactly once after boot.
    // Both disjoint planes and the bitmap are excluded from the pool.
    let slice = unsafe {
        let ptr = (METADATA + arena) as *mut u64;
        ptr.write_bytes(0, prefix + words);
        core::slice::from_raw_parts_mut(ptr, prefix + words)
    };
    let (ledger, slice) = slice.split_at_mut(prefix);
    let mut ram = [(0, 0); handoff::MAX * 2];
    for (row, r) in ram.iter_mut().zip(spans) {
        *row = if r.base.0 == base {
            (base + prefix_bytes, r.bytes - prefix_bytes)
        } else {
            (r.base.0, r.bytes)
        };
    }
    let bitmap = Bitmap::seed(
        slice,
        Frame::from_address(base + prefix_bytes)?,
        &ram[..spans.len()],
    )?;
    if bitmap.remaining() != spans.iter().map(|r| r.bytes / PAGE).sum::<u64>() - bytes / PAGE {
        return Err(Error::Invalid);
    }
    // Reserve one reusable process root. Never copy user entries.
    let child = t.next().map_err(|_| Error::Quota)?;
    for index in 256..512u64 {
        let va = index << 39;
        let entry = t.load(t.root, va, 39).map_err(|_| Error::Invalid)?;
        if entry & 4 != 0 {
            return Err(Error::Denied);
        }
        t.store(child, va, 39, entry).map_err(|_| Error::Invalid)?;
    }
    // SAFETY: The one-shot BSP setup owns the entire mapped range and
    // excluded it from all frame leases. The allocator prefix does not
    // overlap either borrowed bit plane. The direct alias is read-only.
    unsafe {
        crate::heap::publish(METADATA as *mut u8, arena);
    }
    Ok((
        Setup {
            cpu: None,
            ledger,
            hw: Hardware {
                direct: state.info.direct_map.0,
                child,
                t,
                spans,
                metadata: base..start,
                window,
            },
        },
        Pool::new(bitmap),
    ))
}
