//! First-boot installer (userspace) — skeleton.
//!
//! Detects disks, partitions, formats NovaFS, copies the system image,
//! and sets up the initial user account.

#![no_std]
#![no_main]

#[cfg(not(target_os = "none"))]
fn main() {
    println!("installer skeleton");
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[cfg(target_os = "none")]
#[no_mangle]
pub extern "C" fn _start() -> ! {
    loop {}
}
