//! Network driver (userspace) — skeleton.
//!
//! virtio-net first, then real NICs. Provides packet TX/RX endpoints
//! used by the TCP/IP stack and the agent runtime.

#![no_std]
#![no_main]

#[cfg(not(target_os = "none"))]
fn main() {
    println!("network driver skeleton");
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
