//! Keyboard driver (userspace) — skeleton.
//!
//! PS/2 or virtio-input. Produces key events via a Notification / Endpoint.

#![no_std]
#![no_main]

#[cfg(not(target_os = "none"))]
fn main() {
    println!("keyboard driver skeleton");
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
