//! `ostd`: the user-space runtime. It turns raw system calls into owned, typed
//! capabilities, so that drivers, servers and applications can be written
//! entirely in safe Rust (they all `#![deny(unsafe_code)]`).
//!
//! All `unsafe` in user space lives in `sys` (the syscall instruction), `heap`
//! and the bounds-checked accessors of [`Mapping`].
#![no_std]
#![deny(unsafe_code)]
extern crate alloc;

pub mod env;
#[allow(unsafe_code)]
mod heap;
mod ipc;
#[allow(unsafe_code)]
mod mem;
mod object;
mod spawn;
mod sync;
#[allow(unsafe_code)]
mod sys;
pub mod time;

pub use abi::{Error, Result, cache, memflag, prot, rights};
pub use bootcore::bootfs::BootFs;
pub use ipc::{Client, Event, Reply, Request, Server};
pub use mem::{Mapping, Mem};
pub use object::{Handle, Irq, Notif, Ports, Proc, Resource};
pub use spawn::Spawn;
pub use sync::Lock;

pub use serde;

/// Fill a buffer with cryptographically secure random bytes.
pub fn random(buf: &mut [u8]) {
    for c in buf.chunks_mut(256) {
        let _ = sys::call(abi::nr::RANDOM, [c.as_mut_ptr() as u64, c.len() as u64, 0, 0, 0, 0]);
    }
}

pub fn exit(code: i64) -> ! {
    let _ = sys::call(abi::nr::EXIT, [code as u64, 0, 0, 0, 0, 0]);
    unreachable!()
}

#[doc(hidden)]
pub fn print(args: core::fmt::Arguments) {
    let s = alloc::format!("[{}] {}\n", env::name(), args);
    let h = env::log_handle();
    for c in s.as_bytes().chunks(500) {
        let _ = sys::call(abi::nr::LOG, [h as u64, c.as_ptr() as u64, c.len() as u64, 0, 0, 0]);
    }
}

/// Write one line to the system log.
#[macro_export]
macro_rules! println {
    ($($a:tt)*) => { $crate::print(format_args!($($a)*)) };
}

/// Declare the program's entry point: `ostd::entry!(main);`
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        fn orion_main() {
            $main()
        }
    };
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("PANIC: {info}");
    exit(101)
}
