//! Disk driver (userspace) — skeleton.
//!
//! Will speak virtio-blk (QEMU) and later AHCI/NVMe.
//! Exports block-device capabilities to the FS server.

#![no_std]
#![no_main]

// Real userspace programs will use a nova-rt / libnova runtime.
// For the skeleton we provide a host-side stub.

#[cfg(not(target_os = "none"))]
fn main() {
    println!("disk driver skeleton — runs as a userspace capability server");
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
