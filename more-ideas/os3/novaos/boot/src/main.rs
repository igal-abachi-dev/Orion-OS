//! UEFI boot application for NovaOS (skeleton).
//!
//! Real implementation will:
//! 1. Initialize UEFI services.
//! 2. Locate GOP and obtain a framebuffer.
//! 3. Load the kernel ELF (or use an embedded artifact).
//! 4. Build a BootInfo structure.
//! 5. ExitBootServices.
//! 6. Jump to kernel_main.

// This is a host-side placeholder so the workspace builds on a normal
// toolchain. The real binary will be built for x86_64-unknown-uefi.

fn main() {
    println!("NovaOS bootloader skeleton");
    println!("Build with --target x86_64-unknown-uefi once the UEFI crate is wired.");
    println!("See ARCHITECTURE.md for the intended boot flow.");
}
