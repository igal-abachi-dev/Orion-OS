//! Agent runtime (Claude / Codex) — skeleton.
//!
//! Userspace service that owns a network capability and speaks
//! raw HTTP/HTTPS to Claude / OpenAI-compatible endpoints.
//! Provides a simple IPC interface for the shell and other apps.

#![no_std]
#![no_main]

#[cfg(not(target_os = "none"))]
fn main() {
    println!("agent runtime skeleton");
    println!("Will implement: raw HTTP client + streaming + tool hooks");
    println!("Configuration lives under user capabilities in the FS.");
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
