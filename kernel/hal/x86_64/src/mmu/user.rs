//! BSP-only user page tables. The allocator sees all
//! normalized usable RAM. Metadata pages are excluded from every user PTE.
use super::*;
mod copy;
use crate::execution;
pub(crate) use copy::controls;
use quartz_abi::Error;
#[cfg(feature = "lab")]
use quartz_abi::Rights;
use quartz_core::{
    hal::{Access, Frame, Frames, Mapping, Page, Space, Translation},
    mem::{Bitmap, Budget, Pool},
};
#[cfg(feature = "lab")]
use quartz_core::{
    mem::Cost,
    vm::{MapGrant, Vm},
};

type Checked<T> = core::result::Result<T, Error>;
const LAB: Space = Space(1);
const CHILD: Space = Space(2);
#[cfg(feature = "lab")]
const A: u64 = 0x400000;
mod tables;
pub(crate) use tables::Setup;
struct Root<'a> {
    frame: Frame,
    payer: &'a Budget<'a>,
    _reservation: quartz_core::mem::Charge<'a>,
}
pub(crate) struct User<'a> {
    roots: [Option<Root<'a>>; crate::execution::BSP_SLOTS],
    hw: &'a mut tables::Hardware,
    cpu: Option<&'a crate::traps::xstate::Cpu>,
    frames: quartz_core::mem::TableFrames<'a, 'static>,
    #[cfg(feature = "lab")]
    fault_copy: core::cell::Cell<Option<Space>>,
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
impl quartz_core::syscall::Platform for &mut User<'_> {
    fn active(&self, s: Space) -> bool {
        self.root(s) == Ok(copy::controls().0)
    }
    fn switch(&self, s: Space) -> Checked<()> {
        self.activate(s)
    }
    fn unmapped(&self, s: Space, a: u64) -> bool {
        self.root(s).is_ok() && self.leaf_in(s, a).is_none()
    }
    fn publish_clock(&mut self, s: Space, m: Mapping, now: u64) -> Checked<()> {
        self.write_clock(s, m, now)
    }
    fn debug(&self, _msg: &str) {
        #[cfg(feature = "lab-log")]
        serial::line(format_args!("[QZ:LOG] {_msg}"));
    }
}

#[cfg(feature = "lab")]
pub(crate) static RELOADS: AtomicU64 = AtomicU64::new(0);
impl User<'_> {
    pub(crate) fn cpu(&self) -> Checked<&crate::traps::xstate::Cpu> {
        self.cpu.ok_or(Error::Denied)
    }
    #[cfg(feature = "lab")]
    pub(crate) fn has_init_leaf(&self) -> bool {
        self.leaf(A).is_some()
    }
    #[cfg(feature = "lab")]
    pub(crate) fn table_count(&self) -> usize {
        self.frames.count()
    }
    #[cfg(feature = "lab")]
    pub(crate) fn child_empty(&self) -> bool {
        (0..256).all(|i| self.hw.t.load(self.hw.child, i << 39, 39) == Ok(0))
    }
    fn root(&self, s: Space) -> Checked<u64> {
        match s {
            LAB => Ok(self.hw.t.root),
            CHILD => Ok(self.hw.child),
            _ => self
                .roots
                .get(Self::index(s)?)
                .and_then(Option::as_ref)
                .map(|r| r.frame.address())
                .ok_or(Error::Denied),
        }
    }
    fn activate(&self, s: Space) -> Checked<()> {
        let root = self.root(s)?;
        let (active, cr4, _) = controls();
        // PCID and global translations require separate invalidation policy.
        if cr4 & ((1 << 17) | (1 << 7)) != 0 {
            return Err(Error::Denied);
        }
        // Every changed leaf and detached table is invalidated synchronously.
        // Check the actual hardware root, including after a failed switch.
        if active == root {
            return Ok(());
        }
        #[cfg(feature = "lab")]
        RELOADS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: Only registered roots, sharing the entire supervisor
        // half including this stack. PCID and PGE disabled, BSP exclusively
        // owns all spaces. Reload flushes all translations before use.
        unsafe {
            asm!("mov cr3,{}",in(reg)root,options(nostack));
        }
        if copy::controls().0 != root {
            return Err(Error::Invalid);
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
    #[cfg(feature = "lab")]
    fn leaf(&self, va: u64) -> Option<u64> {
        self.leaf_in(LAB, va)
    }
}
impl Translation for User<'_> {
    fn table_reservation(&self, budget: &Budget<'_>, base: u64, bytes: u64) -> Checked<u64> {
        if self.frames.billed_to(budget) {
            Ok(0)
        } else if self
            .roots
            .iter()
            .flatten()
            .any(|r| core::ptr::eq(r.payer, budget))
        {
            // Physical tables are owned by the supervisor. Bound each
            // admitted process independently using the range ceiling.
            quartz_core::mem::table_pages(base, bytes)
        } else {
            Err(Error::Denied)
        }
    }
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
impl quartz_core::hal::RevokeTranslation for &mut User<'_> {
    fn release_root(&mut self, space: Space) -> Checked<()> {
        self.detach(space)
    }
    fn invalidate_live(&mut self, space: Space, page: Page, expected: Mapping) {
        // Nonzero old leaf selects only the allocation-free walk. BSP only,
        // PCID disabled, no global user pages. install flushes before reuse.
        let old = self.encode(Some(expected)).expect("owned user frame");
        self.install(space, page.address(), old, 0)
            .expect("live leaf under exclusive VM lock");
    }
}
impl Translation for &mut User<'_> {
    fn table_reservation(&self, budget: &Budget<'_>, base: u64, bytes: u64) -> Checked<u64> {
        (**self).table_reservation(budget, base, bytes)
    }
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
impl Frames for &mut User<'_> {
    fn zero(&mut self, f: Frame) -> Checked<()> {
        (**self).zero(f)
    }
}
impl quartz_core::hal::UserAccess for &mut User<'_> {
    fn verify(&self, s: Space, p: Page, m: Mapping) -> Checked<()> {
        (**self).verify(s, p, m)
    }
    fn transfer(&mut self, s: Space, a: u64, b: quartz_core::hal::Buffer<'_>) -> Checked<()> {
        (**self).transfer(s, a, b)
    }
}
pub fn start_user(t: Tables, state: &'static State) -> Result<()> {
    let (mut setup, pool) = tables::setup(t, state).map_err(|_| "user pool")?;
    #[cfg(feature = "lab")]
    {
        prove(&mut setup, &pool)?;
        if handoff::stage() < 4 {
            return Ok(());
        }
    }
    #[cfg(not(feature = "lab"))]
    {
        if !crate::traps::ring::qualified() {
            return Err("unqualified CPU");
        }
        copy::enable().map_err(|_| "copy controls")?;
    }
    // SAFETY: Unique private tables after GDT/TSS/IDT install, BSP masked.
    setup.cpu = Some(unsafe { crate::traps::ring::install() }.map_err(|_| "ring controls")?);
    execution::boot(&mut setup, &pool, state)
}

#[cfg(feature = "lab")]
fn prove(setup: &mut Setup, pool: &Pool<'static>) -> Result<()> {
    #[cfg(feature = "lab")]
    if handoff::fault() == 16 {
        table_probe(setup, pool).map_err(|_| "table probe")?;
        serial::line(format_args!(
            "[QZ:TABLES] 645 shared quota rollback reclaimed"
        ));
    }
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
    let mut user = setup.bind(pool, &b).map_err(|_| "table owner")?;
    let mut vm = Vm::<_, 4, 4, 8>::new(pool, &mut user);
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
        copy::enable().map_err(|_| "copy controls")?;
        copy::prove(&mut vm, &b).map_err(|_| "copy proof")?;
        serial::line(format_args!(
            "[QZ:COPY] cross-page bounds permissions busy released ac-clear fixup cross-root"
        ));
    }
    Ok(())
}

#[cfg(feature = "lab")]
fn table_probe(setup: &mut Setup, pool: &Pool<'static>) -> Checked<()> {
    let initial = pool.remaining();
    let b = Budget::new(
        Cost {
            pages: 1,
            tables: 646,
            ..Cost::default()
        },
        Cost::default(),
    )?;
    let mut user = setup.bind(pool, &b)?;
    let expired = {
        let lease = pool.take_zeroed::<1>(&b, &mut user)?;
        lease.frames()[0]
    };
    let data = |frame| {
        Some(Mapping {
            frame,
            access: Access::Read,
            user: true,
        })
    };
    if user.replace(CHILD, Page::from_address(A)?, None, data(expired)) != Err(Error::Denied)
        || user.zero(expired) != Err(Error::Denied)
    {
        return Err(Error::Invalid);
    }
    let lease = pool.take_zeroed::<1>(&b, &mut user)?;
    let m = data(lease.frames()[0]);
    for i in 1..=642 {
        user.replace(CHILD, Page::from_address(i << 21)?, None, m)?;
    }
    let adjacent = Page::from_address((1 << 21) + PAGE)?;
    let table = Frame::from_address(
        user.hw
            .t
            .load(user.hw.child, 0, 39)
            .map_err(|_| Error::Invalid)?
            & MASK,
    )?;
    if user.replace(CHILD, adjacent, None, data(table)) != Err(Error::Denied)
        || user.zero(table) != Err(Error::Denied)
    {
        return Err(Error::Invalid);
    }
    user.replace(CHILD, adjacent, None, m)?;
    if user.table_count() != 645 || b.used().tables != 645 || pool.remaining() + 646 != initial {
        return Err(Error::Invalid);
    }
    // A separate PML4 slot needs three frames. Only the first fits.
    let hole = Page::from_address(1 << 39)?;
    if user.replace(CHILD, hole, None, m) != Err(Error::Quota)
        || user.hw.t.load(user.hw.child, hole.address(), 39) != Ok(0)
        || b.used().tables != 645
        || pool.remaining() + 646 != initial
    {
        return Err(Error::Invalid);
    }
    for i in 1..=642 {
        user.replace(CHILD, Page::from_address(i << 21)?, m, None)?;
    }
    if user.table_count() != 3 || user.leaf_in(CHILD, adjacent.address()) != Some(user.encode(m)?) {
        return Err(Error::Stale);
    }
    user.replace(CHILD, adjacent, m, None)?;
    drop(lease);
    if !user.child_empty()
        || user.table_count() != 0
        || b.used() != Cost::default()
        || pool.remaining() != initial
    {
        return Err(Error::Stale);
    }
    Ok(())
}
