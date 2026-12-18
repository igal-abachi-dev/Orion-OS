//! NovaOS Microkernel entry point.
//!
//! This is the root of the capability-based microkernel.
//! Most code is intended to be safe Rust; architecture-specific
//! and performance-critical paths use carefully documented `unsafe`.

#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)] // will be used once IDT is wired

use core::panic::PanicInfo;

mod arch;
mod cap;
mod ipc;
mod mem;
mod sched;
mod syscall;

use bootinfo::BootInfo;

/// Kernel entry point called by the UEFI loader after ExitBootServices.
///
/// # Safety
/// The bootloader guarantees that `boot_info` points to a valid,
/// identity-mapped (or higher-half) BootInfo structure and that
/// interrupts are disabled.
#[no_mangle]
pub extern "C" fn kernel_main(boot_info: &'static mut BootInfo) -> ! {
    // Early serial / framebuffer init would go here.
    // For the skeleton we just validate the magic and halt.

    if !boot_info.is_valid() {
        // Invalid boot info — nothing we can do.
        arch::halt();
    }

    // Initialize architecture (GDT, IDT, paging finalization, etc.)
    arch::init(boot_info);

    // Turn the UEFI memory map into a physical frame allocator
    // and the root Untyped capability.
    mem::init(boot_info);

    // Create the initial capability space and root task.
    let _root = cap::bootstrap_root();

    // Start the scheduler; it will never return.
    sched::start();
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    // In a real kernel we would try to print via serial / framebuffer.
    arch::halt();
}
