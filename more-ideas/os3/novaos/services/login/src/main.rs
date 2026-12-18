//! Login manager (userspace) — skeleton.
//!
//! Displays the graphical login screen, authenticates the user,
//! and starts a session under a reduced capability set.

#![no_std]
#![no_main]

#[cfg(not(target_os = "none"))]
fn main() {
    println!("login manager skeleton");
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
