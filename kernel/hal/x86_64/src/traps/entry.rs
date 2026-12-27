//! Sole transition from a verified user mapping to the x86 trap boundary.
use crate::traps::ring;
use crate::{execution::Memory, mmu::user::controls};
use core::arch::asm;
use quartz_abi::Error;
use quartz_core::hal::UserAccess;
use quartz_core::{
    hal::{Access, PAGE_BYTES as PAGE, Page, Space},
    syscall::Platform,
};

pub(crate) fn enter(
    vm: &Memory<'_, '_>,
    space: Space,
    f: &mut ring::Frame,
    state: &mut super::xstate::State<'_>,
) -> Result<u64, Error> {
    if !f.valid() {
        return Err(Error::Invalid);
    }
    let (_, cr4, flags) = controls();
    if !vm.platform().active(space) || flags & ((1 << 9) | (1 << 18)) != 0 {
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
        state.enter(f, vm.platform().cpu()?, cr4)?;
        f.normalize_captured();
        if f.vector == 14 {
            let address: u64;
            asm!("mov {},cr2",out(reg)address,options(nostack));
            Ok(address)
        } else {
            Ok(0)
        }
    }
}
