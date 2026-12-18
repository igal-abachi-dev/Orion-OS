//! NovaFS server (userspace) — skeleton.
//!
//! Owns the disk capability, implements a simple extent-based or
//! log-structured filesystem, and exports directory/file capabilities.

#![no_std]
#![no_main]

#[cfg(not(target_os = "none"))]
fn main() {
    println!("NovaFS server skeleton");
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
