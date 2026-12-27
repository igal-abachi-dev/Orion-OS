use super::*;
use quartz_core::hal::{Buffer, UserAccess};

// SAFETY: vectors.S owns the only faultable REP and returns nonzero on
// a supervisor data fault within the specified lower-half user operand.
unsafe extern "C" {
    fn qz_copy(dst: *mut u8, src: *const u8, len: usize, smap: u64, start: u64, end: u64) -> u64;
}
const SMAP: u64 = 1 << 21;
const SMEP: u64 = 1 << 20;
pub(crate) fn controls() -> (u64, u64, u64) {
    let (root, cr4, flags): (u64, u64, u64);
    // SAFETY: CPL0 register snapshots on the masked BSP. Stack balanced.
    unsafe {
        asm!("mov {},cr3","mov {},cr4","pushfq","pop {}",out(reg)root,out(reg)cr4,out(reg)flags);
    }
    (root, cr4, flags)
}
pub(super) fn enable() -> Checked<()> {
    let features = if __cpuid(0).eax >= 7 {
        __cpuid(7).ebx
    } else {
        0
    };
    let mut mask = 0;
    if features & (1 << 20) != 0 {
        mask |= SMAP
    }
    if features & (1 << 7) != 0 {
        mask |= SMEP
    }
    #[cfg(not(feature = "lab"))]
    if mask != (SMEP | SMAP) {
        return Err(Error::Unsupported);
    }
    let (_, cr4, flags) = controls();
    if flags & (1 << 18) != 0 {
        return Err(Error::Denied);
    }
    // SAFETY: Only advertised bits are added. All kernel code and data are
    // supervisor-only. USER leaves can be read only via the copy path below.
    unsafe {
        asm!("mov cr4,{}",in(reg)(cr4|mask),options(nostack));
    }
    if controls().1 & mask != mask {
        return Err(Error::Denied);
    }
    Ok(())
}
impl UserAccess for User<'_> {
    fn verify(&self, s: Space, p: Page, m: Mapping) -> Checked<()> {
        if controls().0 != self.root(s)?
            || p.address() >= 1 << 47
            || self.leaf_in(s, p.address()) != Some(self.encode(Some(m))?)
        {
            return Err(Error::Denied);
        }
        Ok(())
    }
    fn transfer(&mut self, space: Space, addr: u64, buffer: Buffer<'_>) -> Checked<()> {
        let (src, dst, n, write) = match buffer {
            Buffer::FromUser(b) => (addr as *const u8, b.as_mut_ptr(), b.len(), false),
            Buffer::ToUser(b) => (b.as_ptr(), addr as *mut u8, b.len(), true),
        };
        let end = addr.checked_add(n as u64).ok_or(Error::Invalid)?;
        let (root, cr4, flags) = controls();
        if addr < PAGE
            || n == 0
            || end > 1 << 47
            || end.div_ceil(PAGE) - addr / PAGE > 4
            || root != self.root(space)?
            || flags & ((1 << 18) | (1 << 9)) != 0
        {
            return Err(Error::Invalid);
        }
        for i in addr / PAGE..end.div_ceil(PAGE) {
            let v = self.leaf_in(space, i * PAGE).ok_or(Error::Denied)?;
            if !self.owns(v & MASK) || write && v & 2 == 0 {
                return Err(Error::Denied);
            }
        }
        #[cfg(feature = "lab")]
        let missing = if self.fault_copy.get() == Some(space) {
            self.fault_copy.set(None);
            let va = addr & !(PAGE - 1);
            let leaf = self.leaf_in(space, va).ok_or(Error::Stale)?;
            self.install(space, va, leaf, 0)?;
            Some((va, leaf))
        } else {
            None
        };
        // SAFETY: Active root and every effective leaf permission verified again.
        // Exclusive translation lock, IF=0, pinned ordinary RAM and a disjoint
        // kernel slice cover exactly n bytes. No Rust reference to user memory.
        // SAFETY: In fault tests the lab removes the pinned leaf after validation.
        // The faultable stub has no Rust reference to the missing page.
        let failed = unsafe { qz_copy(dst, src, n, cr4 & SMAP, addr, end) } != 0;
        #[cfg(feature = "lab")]
        if let Some((va, leaf)) = missing {
            self.install(space, va, 0, leaf)
                .expect("restore pinned leaf");
        }
        if failed {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
/// Copy a bounded snapshot between independently verified address spaces.
/// Requires the caller to authorize both endpoints. Never keep a user
/// pointer across a CR3 switch. A failed source cannot modify the target.
#[cfg(feature = "lab")]
pub(super) fn between<const O: usize, const P: usize, const M: usize>(
    vm: &mut Vm<'_, '_, &mut User<'_>, O, P, M>,
    b: &Budget<'_>,
    src: (Space, u64),
    dst: (Space, u64),
    len: usize,
) -> Checked<()> {
    let mut bounce = [0u8; 4096];
    if len == 0 || len > bounce.len() {
        return Err(Error::Invalid);
    }
    let root = controls().0;
    let original = [LAB, CHILD]
        .into_iter()
        .find(|s| vm.platform().root(*s) == Ok(root))
        .ok_or(Error::Denied)?;
    let result = (|| {
        vm.platform().activate(src.0)?;
        vm.copy(b, src.0, src.1, Buffer::FromUser(&mut bounce[..len]))?;
        vm.platform().activate(dst.0)?;
        vm.copy(b, dst.0, dst.1, Buffer::ToUser(&bounce[..len]))
    })();
    vm.platform().activate(original).expect("restore copy root");
    result
}

#[cfg(feature = "lab")]
pub(super) fn prove<'a>(
    vm: &mut Vm<'a, '_, &mut User<'_>, 4, 4, 8>,
    b: &'a Budget<'a>,
) -> Checked<()> {
    let id = vm.create(b, Rights::MANAGE, 8192)?;
    let g = MapGrant::new(
        LAB,
        Rights::MAP,
        id,
        Rights::MAP | Rights::READ | Rights::WRITE,
    )?;
    vm.map(g, A, 0, 8192, Access::ReadWrite)?;
    let addr = A + 4093;
    let bytes = *b"pinned";
    let mut out = [0; 6];
    let mut window = vm.pin_copy(b, LAB, addr, Buffer::ToUser(&bytes))?;
    if window.unmap(g, A, 8192) != Err(Error::Busy) || b.used().pinned != 2 {
        return Err(Error::Busy);
    }
    window.finish()?;
    vm.protect(g, A, 8192, Access::Read)?;
    if vm.copy(b, LAB, addr, Buffer::ToUser(&[0; 6])) != Err(Error::Denied) {
        return Err(Error::Denied);
    }
    vm.copy(b, LAB, addr, Buffer::FromUser(&mut out))?;
    if out != bytes {
        return Err(Error::Invalid);
    }
    for bad in [
        u64::MAX - 1,
        A - 1,
        A + 8191,
        1 << 47,
        0xffff_ffff_8000_0000,
    ] {
        if vm.copy(b, LAB, bad, Buffer::FromUser(&mut out)).is_ok()
            || out != bytes
            || b.used().pinned != 0
        {
            return Err(Error::Invalid);
        }
    }
    let other = MapGrant::new(
        CHILD,
        Rights::MAP,
        id,
        Rights::MAP | Rights::READ | Rights::WRITE,
    )?;
    vm.map(other, A, PAGE, PAGE, Access::ReadWrite)?;
    let root = controls().0;
    between(vm, b, (LAB, addr), (CHILD, A + 64), 6)?;
    let mut copied = [0; 6];
    vm.copy(b, LAB, A + PAGE + 64, Buffer::FromUser(&mut copied))?;
    if copied != bytes
        || between(vm, b, (CHILD, A + 64), (LAB, A), 6) != Err(Error::Denied)
        || between(vm, b, (LAB, addr), (CHILD, A + PAGE - 1), 6).is_ok()
        || between(vm, b, (CHILD, A - 1), (LAB, A), 6).is_ok()
        || between(vm, b, (LAB, A), (CHILD, A), 4097).is_ok()
        || controls().0 != root
        || b.used().pinned != 0
    {
        return Err(Error::Invalid);
    }
    #[cfg(feature = "lab")]
    {
        // Drop the CHILD leaf *after* the pin and effective permission
        // checks. Both the read and write must take a real supervisor #PF.
        for (src, dst) in [((LAB, addr), (CHILD, A + 64)), ((CHILD, A + 64), (LAB, A))] {
            vm.platform().fault_copy.set(Some(CHILD));
            if between(vm, b, src, dst, 6) != Err(Error::Invalid)
                || vm.platform().fault_copy.get().is_some()
                || controls().0 != root
                || controls().2 & ((1 << 18) | (1 << 9)) != 0
                || b.used().pinned != 0
            {
                return Err(Error::Invalid);
            }
        }
        between(vm, b, (LAB, addr), (CHILD, A + 64), 6)?;
    }
    vm.unmap(other, A, PAGE)?;
    vm.unmap(g, A, 8192)?;
    #[cfg(feature = "lab")]
    {
        // SAFETY: Deliberately exercise hardware recovery after unmap in
        // both directions. The kernel operand stays valid and initialized.
        // No Rust reference is constructed to the absent user mapping.
        for smap in [0, controls().1 & SMAP] {
            let mut byte = 73u8;
            // SAFETY: Both calls use the live byte above and the exact
            // unmapped user range handled by the supervisor fixup.
            let (read, write) = unsafe {
                (
                    qz_copy(&mut byte, A as *const u8, 1, smap, A, A + 1),
                    qz_copy(A as *mut u8, &byte, 1, smap, A, A + 1),
                )
            };
            if (read, write, byte) != (1, 1, 73) || controls().2 & ((1 << 18) | (1 << 9)) != 0 {
                return Err(Error::Invalid);
            }
        }
    }
    vm.close(id)?;
    if controls().2 & (1 << 18) != 0 || b.used() != Cost::default() {
        return Err(Error::Busy);
    }
    Ok(())
}
