//! BSP-only user page tables. The allocator sees all
//! normalized usable RAM. Metadata pages are excluded from every user PTE.
use super::*;
mod copy;
use crate::execution;
pub(crate) use copy::controls;
use quartz_abi::{Error, Rights};
use quartz_core::{
    hal::{Access, Frame, Frames, Mapping, Page, Space, Translation},
    mem::{Bitmap, Budget, Cost, Pool},
    vm::{MapGrant, Vm},
};

type Checked<T> = core::result::Result<T, Error>;
const LAB: Space = Space(1);
const CHILD: Space = Space(2);
const A: u64 = 0x400000;
pub(crate) struct User {
    t: Tables,
    #[cfg(feature = "lab")]
    fault_copy: core::cell::Cell<Option<Space>>,
    child: u64,
    spans: &'static [quartz_boot::Region],
    metadata: core::ops::Range<u64>,
    window: u64,
    free: [u64; N],
    count: usize,
}
fn invalidate(va: u64) {
    // SAFETY: CPL0 on sole active CPU, PCID disabled and no global user pages.
    unsafe {
        asm!("invlpg [{}]",in(reg)va,options(nostack));
    }
}
// Dedicated supervisor windows shared by both roots. No writable direct alias.
const ZERO: u64 = 0xffff_fe00_0000_0000;
const METADATA: u64 = ZERO + PAGE;
impl quartz_core::syscall::Platform for &mut User {
    fn active(&self, s: Space) -> bool {
        self.root(s) == Ok(copy::controls().0)
    }
    fn switch(&self, s: Space) -> Checked<()> {
        self.activate(s)
    }
    fn unmapped(&self, s: Space, a: u64) -> bool {
        self.root(s).is_ok() && self.leaf_in(s, a).is_none()
    }
    fn debug(&self, _msg: &str) {
        #[cfg(feature = "lab-log")]
        serial::line(format_args!("[QZ:LOG] {_msg}"));
    }
}

impl User {
    #[cfg(feature = "lab")]
    pub(crate) fn has_init_leaf(&self) -> bool {
        self.leaf(A).is_some()
    }
    #[cfg(feature = "lab")]
    pub(crate) fn table_count(&self) -> usize {
        self.t.used - self.count
    }
    #[cfg(feature = "lab")]
    pub(crate) fn child_empty(&self) -> bool {
        (0..256).all(|i| self.t.load(self.child, i << 39, 39) == Ok(0))
    }
    fn owns(&self, p: u64) -> bool {
        p.is_multiple_of(PAGE)
            && !self.metadata.contains(&p)
            && self
                .spans
                .iter()
                .any(|r| p >= r.base.0 && p - r.base.0 < r.bytes)
    }
    fn allocate(&mut self) -> u64 {
        if self.count == 0 {
            return self.t.next().expect("preflight capacity");
        }
        self.count -= 1;
        self.free[self.count]
    }
    fn root(&self, s: Space) -> Checked<u64> {
        match s {
            LAB => Ok(self.t.root),
            CHILD => Ok(self.child),
            _ => Err(Error::Denied),
        }
    }
    fn activate(&self, s: Space) -> Checked<()> {
        let root = self.root(s)?;
        // SAFETY: Only two arena-owned roots, sharing the entire supervisor
        // half including this stack. PCID and PGE disabled, BSP exclusively
        // owns both spaces. Reload flushes all translations before use.
        unsafe {
            asm!("mov cr3,{}",in(reg)root,options(nostack));
        }
        if copy::controls().0 != root {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    fn install(&mut self, space: Space, va: u64, old: u64, new: u64) -> Checked<()> {
        let mut path = [self.root(space)?; 4];
        let shifts = [39, 30, 21];
        for (i, s) in shifts.into_iter().enumerate() {
            let parent = path[i];
            let v = self.t.load(parent, va, s).map_err(|_| Error::Invalid)?;
            if v == 0 {
                if old != 0 {
                    return Err(Error::Stale);
                }
                if self.count + N - self.t.used < 3 - i {
                    return Err(Error::Quota);
                }
                let child = self.allocate();
                self.t.store(parent, va, s, child | 7).expect("parent");
                path[i + 1] = child;
            } else {
                if v & (NX | 0x87) != 7 {
                    return Err(Error::Denied);
                }
                path[i + 1] = v & MASK;
            }
        }
        let pt = path[3];
        if self.t.load(pt, va, 12).map_err(|_| Error::Invalid)? & !0x60 != old {
            return Err(Error::Stale);
        }
        self.t.store(pt, va, 12, new).expect("checked leaf");
        invalidate(va);
        if new == 0 {
            // Each empty table has a single parent. Reclaim bottom-up, detaching
            // it before reuse. All its former leaves have been invalidated.
            for i in (0..3).rev() {
                let p = path[i + 1];
                if (0..512).any(|j| self.t.load(p, j << 12, 12).expect("table") != 0) {
                    break;
                }
                self.t.store(path[i], va, shifts[i], 0).expect("parent");
                invalidate(va);
                self.free[self.count] = p;
                self.count += 1;
            }
        }
        Ok(())
    }
    fn encode(&self, m: Option<Mapping>) -> Checked<u64> {
        let Some(m) = m else { return Ok(0) };
        let p = m.frame.address();
        if !m.user || !self.owns(p) {
            return Err(Error::Denied);
        }
        Ok(p | 4
            | match m.access {
                Access::Read => RO,
                Access::ReadWrite => RW,
                Access::ReadExecute => RX,
            })
    }
    fn leaf(&self, va: u64) -> Option<u64> {
        self.leaf_in(LAB, va)
    }
    fn leaf_in(&self, s: Space, va: u64) -> Option<u64> {
        let mut t = self.root(s).ok()?;
        for s in [39, 30, 21] {
            let v = self.t.load(t, va, s).ok()?;
            if v & (NX | 0x87) != 7 {
                return None;
            }
            t = v & MASK;
        }
        self.t
            .load(t, va, 12)
            .ok()
            .map(|v| v & !0x60)
            .filter(|v| v & 5 == 5)
    }
}
impl Translation for User {
    fn replace(
        &mut self,
        s: Space,
        p: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Checked<()> {
        let va = p.address();
        if va == 0 || va >= 1 << 47 {
            return Err(Error::Denied);
        }
        self.install(s, va, self.encode(old)?, self.encode(new)?)
    }
}
impl Frames for User {
    fn zero(&mut self, f: Frame) -> Checked<()> {
        let p = f.address();
        if !self.owns(p) {
            return Err(Error::Denied);
        }
        if self.t.load(self.window, ZERO, 12) != Ok(0) {
            return Err(Error::Busy);
        }
        self.t
            .store(self.window, ZERO, 12, p | RW)
            .map_err(|_| Error::Invalid)?;
        invalidate(ZERO);
        // SAFETY: Private HAL owned solely by Vm. Pool has just leased this
        // exclusive usable page. There are no user translations until publication.
        unsafe {
            core::ptr::write_bytes(ZERO as *mut u8, 0, PAGE as usize);
        }
        self.t
            .store(self.window, ZERO, 12, 0)
            .expect("reserved zero slot");
        invalidate(ZERO);
        Ok(())
    }
}
fn setup(mut t: Tables, state: &'static State) -> Checked<(User, Pool<'static>)> {
    let spans = &state.spans[..state.info.range_count as usize];
    let r = spans.iter().max_by_key(|r| r.bytes).ok_or(Error::Quota)?;
    let end = spans
        .last()
        .ok_or(Error::Invalid)?
        .end()
        .map_err(|_| Error::Invalid)?;
    let words = Bitmap::words_for(end)?;
    let bytes = (words as u64 * 8)
        .checked_next_multiple_of(PAGE)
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
    // SAFETY: The unique Tables token is consumed exactly once after boot.
    // This whole aligned, checked usable prefix stays reserved by Bitmap.
    let slice = unsafe {
        let ptr = METADATA as *mut u64;
        ptr.write_bytes(0, words);
        core::slice::from_raw_parts_mut(ptr, words)
    };
    let mut ram = [(0, 0); handoff::MAX * 2];
    for (row, r) in ram.iter_mut().zip(spans) {
        *row = (r.base.0, r.bytes);
    }
    let bitmap = Bitmap::seed(slice, Frame::from_address(base)?, &ram[..spans.len()])?;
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
    Ok((
        User {
            #[cfg(feature = "lab")]
            fault_copy: core::cell::Cell::new(None),
            child,
            t,
            spans,
            metadata: base..start,
            window,
            free: [0; N],
            count: 0,
        },
        Pool::new(bitmap),
    ))
}
impl quartz_core::hal::RevokeTranslation for &mut User {
    fn invalidate_live(&mut self, space: Space, page: Page, expected: Mapping) {
        // Nonzero old leaf selects only the allocation-free walk. BSP only,
        // PCID disabled, no global user pages. install flushes before reuse.
        let old = self.encode(Some(expected)).expect("owned user frame");
        self.install(space, page.address(), old, 0)
            .expect("live leaf under exclusive VM lock");
    }
}
impl Translation for &mut User {
    fn replace(
        &mut self,
        s: Space,
        p: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Checked<()> {
        (**self).replace(s, p, old, new)
    }
}
impl Frames for &mut User {
    fn zero(&mut self, f: Frame) -> Checked<()> {
        (**self).zero(f)
    }
}
impl quartz_core::hal::UserAccess for &mut User {
    fn verify(&self, s: Space, p: Page, m: Mapping) -> Checked<()> {
        (**self).verify(s, p, m)
    }
    fn transfer(&mut self, s: Space, a: u64, b: quartz_core::hal::Buffer<'_>) -> Checked<()> {
        (**self).transfer(s, a, b)
    }
}
pub fn prove(t: Tables, state: &'static State) -> Result<()> {
    let (mut user, pool) = setup(t, state).map_err(|_| "user pool")?;
    let initial = pool.remaining();
    let b = Budget::new(
        Cost {
            pages: 2,
            pinned: 2,
            tables: 16,
            objects: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .map_err(|_| "budget")?;
    let mut vm = Vm::<_, 4, 4, 8>::new(&pool, &mut user);
    let result = (|| -> Checked<()> {
        let id = vm.create(&b, Rights::MANAGE, 2 * PAGE)?;
        let g = MapGrant::new(
            LAB,
            Rights::MAP,
            id,
            Rights::MAP | Rights::READ | Rights::WRITE,
        )?;
        vm.map(g, A + PAGE, 0, PAGE, Access::Read)?;
        if vm.map(g, A, 0, 2 * PAGE, Access::ReadWrite) != Err(Error::Busy)
            || vm.platform().leaf(A).is_some()
        {
            return Err(Error::Busy);
        }
        vm.map(g, A, 0, PAGE, Access::ReadWrite)?;
        let p = vm
            .lookup(LAB, Page::from_address(A)?)
            .ok_or(Error::Stale)?
            .frame
            .address();
        if vm.platform().leaf(A) != Some(p | RW | 4)
            || vm.platform().leaf(A + PAGE) != Some(p | RO | 4)
        {
            return Err(Error::Denied);
        }
        #[cfg(feature = "lab")]
        {
            let read: u64;
            // SAFETY: Both PTEs just verified for the same leased frame with the
            // requested permissions. No user task or interrupt can change the mapping.
            unsafe {
                asm!("mov qword ptr [{a}],123","mov {v},[{b}]",a=in(reg)A,b=in(reg)(A+PAGE),v=out(reg)read,options(nostack));
            }
            if read != 123 {
                return Err(Error::Denied);
            }
        }
        vm.protect(g, A, PAGE, Access::Read)?;
        if vm.platform().leaf(A) != Some(p | RO | 4) {
            return Err(Error::Denied);
        }
        vm.unmap(g, A, PAGE)?;
        vm.unmap(g, A + PAGE, PAGE)?;
        vm.close(id)?;
        if vm.platform().leaf(A).is_some()
            || pool.remaining() != initial
            || b.used() != Cost::default()
        {
            return Err(Error::Stale);
        }
        Ok(())
    })();
    result.map_err(|_| "vmo proof")?;
    serial::line(format_args!("[QZ:VMO] shared protected rollback unmapped"));
    #[cfg(feature = "lab")]
    if handoff::fault() == 7 {
        PROBE.store(A, Ordering::SeqCst);
        // SAFETY: Deliberate read from the just-invalidated address on a
        // dedicated negative boot. Only a #PF at this address satisfies the gate.
        unsafe {
            asm!("mov rax,[{}]",in(reg)A,out("rax") _);
        }
        return Err("stale translation");
    }
    if handoff::stage() >= 3 {
        copy::prove(&mut vm, &b).map_err(|_| "copy proof")?;
        serial::line(format_args!(
            "[QZ:COPY] cross-page bounds permissions busy released ac-clear fixup cross-root"
        ));
    }
    drop(vm);
    if handoff::stage() >= 4 {
        // SAFETY: Unique private tables after GDT/TSS/IDT install, BSP masked.
        unsafe { crate::traps::ring::install() }.map_err(|_| "ring controls")?;
        execution::boot(&mut user, &pool, state)?;
    }
    Ok(())
}
