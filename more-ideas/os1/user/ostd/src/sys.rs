//! The system-call instruction and the program's first instructions.
use abi::{Error, Result};
use core::arch::{asm, global_asm};

/// Issue a system call; returns `rax` and `rdx`.
pub fn call2(n: u64, a: [u64; 6]) -> Result<(u64, u64)> {
    let (r, r2): (i64, u64);
    // SAFETY: the kernel validates every argument and only writes to memory
    // the callers in this crate pass as exclusively borrowed buffers.
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") n as i64 => r,
            in("rdi") a[0],
            in("rsi") a[1],
            inlateout("rdx") a[2] => r2,
            in("r10") a[3],
            in("r8") a[4],
            in("r9") a[5],
            out("rcx") _,
            out("r11") _,
            options(nostack)
        )
    };
    if r < 0 && r >= -64 { Err(Error::from_raw(r)) } else { Ok((r as u64, r2)) }
}
pub fn call(n: u64, a: [u64; 6]) -> Result<u64> {
    call2(n, a).map(|r| r.0)
}

global_asm!(
    ".section .text._start",
    ".global _start",
    "_start:",
    "xor ebp, ebp",
    "and rsp, -16",
    "call {start}",
    "ud2",
    start = sym start,
);

unsafe extern "Rust" {
    /// Provided by `ostd::entry!`.
    fn orion_main();
}

extern "C" fn start(_startup: u64) -> ! {
    // SAFETY: `entry!` defines this symbol with exactly this signature.
    unsafe { orion_main() };
    crate::exit(0)
}

/// The start-up block the parent mapped for us.
pub fn startup_page() -> &'static [u8] {
    // SAFETY: the loader contract maps one read-only page here for the life of
    // the process.
    unsafe { core::slice::from_raw_parts(abi::STARTUP_VA as *const u8, abi::PAGE as usize) }
}
