//! User shell — skeleton.
//!
//! Interactive shell that can launch programs and talk to the
//! agent runtime (“ask Claude …”).

#![no_std]
#![no_main]

#[cfg(not(target_os = "none"))]
fn main() {
    println!("NovaOS shell skeleton");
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
