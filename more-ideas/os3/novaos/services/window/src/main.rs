//! Window server / compositor (userspace) — skeleton.
//!
//! Owns the primary framebuffer capability. Clients receive shared
//! memory regions or damage notifications. Software rendering first.

#![no_std]
#![no_main]

#[cfg(not(target_os = "none"))]
fn main() {
    println!("window server skeleton");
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
