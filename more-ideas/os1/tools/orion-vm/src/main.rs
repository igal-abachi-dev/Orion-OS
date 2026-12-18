//! orion-vm: a tiny virtual machine for developing Orion on Windows without
//! installing anything. It uses the Windows Hypervisor Platform, so guest code
//! runs on the real CPU: real paging, privilege levels, SYSCALL, local APIC.
//!
//! What is simulated: just enough UEFI firmware to start `BOOTX64.EFI`
//! (`uefi.rs`), an NVMe disk, an Intel e1000e network card, a PS/2 keyboard
//! and mouse and an I/O APIC (`dev.rs`), and user-mode networking (`net.rs`).
//!
//! The VM can be driven by a script, which is how the end-to-end tests log in,
//! run the installer and take screenshots.

#[cfg(windows)]
mod dev;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod sata;
#[cfg(windows)]
mod script;
#[cfg(windows)]
mod uefi;
#[cfg(windows)]
mod usb;
#[cfg(windows)]
mod vm;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    vm::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("orion-vm needs the Windows Hypervisor Platform; use `cargo xtask qemu` here.");
}
