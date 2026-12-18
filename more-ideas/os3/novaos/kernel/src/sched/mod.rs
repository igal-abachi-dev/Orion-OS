//! Thread scheduler.
//!
//! Phase 1: simple cooperative / round-robin.
//! Later: priority-based, MCS-style scheduling, SMP.

/// Start the scheduler. Never returns.
pub fn start() -> ! {
    // In the real kernel we would:
    // 1. switch to the root task
    // 2. enter the scheduling loop
    //
    // For the skeleton we just halt so the binary is valid.
    crate::arch::halt();
}

/// Yield the current thread (cooperative).
pub fn yield_now() {
    // stub
}
