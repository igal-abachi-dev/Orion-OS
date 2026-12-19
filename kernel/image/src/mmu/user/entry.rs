//! Sole transition from a verified user mapping to the x86 trap boundary.
use super::*;
use crate::traps::ring;
use quartz_core::hal::UserAccess;

pub(super) fn enter(vm: &process::Memory<'_>, space: Space, f: &mut ring::Frame) -> Checked<u64> {
    if !f.valid() {
        return Err(Error::Invalid);
    }
    let (root, _, flags) = copy::controls();
    if root != vm.platform().root(space)? || flags & ((1 << 9) | (1 << 18)) != 0 {
        return Err(Error::Denied);
    }
    for (address, access) in [(f.pc, Access::ReadExecute), (f.sp - 1, Access::ReadWrite)] {
        let page = Page::from_address(address & !(PAGE - 1))?;
        let mapping = vm.lookup(space, page).ok_or(Error::Denied)?;
        if mapping.access != access {
            return Err(Error::Denied);
        }
        vm.platform().verify(space, page, mapping)?;
    }
    // SAFETY: The private BSP path installed ring state before process boot.
    // IF/AC clear, checked root and effective leaves, exclusive VM, no live
    // user references. Capture CR2 before another user instruction can run.
    unsafe {
        f.enter()?;
        if f.vector == 14 {
            let address: u64;
            asm!("mov {},cr2",out(reg)address,options(nostack));
            Ok(address)
        } else {
            Ok(0)
        }
    }
}
