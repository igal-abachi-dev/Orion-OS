//! System-call dispatch.
//!
//! All syscalls are thin wrappers around capability invocation
//! or a few privileged operations (yield, debug).

use nova_abi::Syscall;

/// Entry point from the architecture-specific syscall stub.
///
/// Registers (x86_64 SysV-ish / Linux-inspired for familiarity):
/// - rax: syscall number
/// - rdi, rsi, rdx, r10, r8, r9: arguments
pub fn handle(number: u64, _a0: u64, _a1: u64, _a2: u64, _a3: u64, _a4: u64, _a5: u64) -> u64 {
    match number {
        n if n == Syscall::Invoke as u64 => {
            // capability invocation path
            0
        }
        n if n == Syscall::Yield as u64 => {
            crate::sched::yield_now();
            0
        }
        n if n == Syscall::DebugPrint as u64 => {
            // early bring-up only
            0
        }
        _ => u64::MAX, // unknown
    }
}
