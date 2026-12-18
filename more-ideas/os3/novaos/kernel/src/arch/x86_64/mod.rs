//! x86_64 architecture support for NovaOS.
//!
//! Contains the minimal code needed to:
//! - finalize higher-half mapping
//! - load a temporary GDT / IDT
//! - provide a halt primitive
//!
//! Most of this will grow significantly in Phase 1.

use bootinfo::BootInfo;

/// Initialize architecture-specific state.
pub fn init(_boot_info: &BootInfo) {
    // TODO:
    // - load GDT + TSS
    // - set up IDT with exception handlers
    // - enable NX, SMEP, SMAP if available
    // - initialize APIC / timer
}

/// Halt the current CPU forever.
pub fn halt() -> ! {
    loop {
        unsafe {
            core::arch::asm!("cli; hlt", options(nomem, nostack));
        }
    }
}
