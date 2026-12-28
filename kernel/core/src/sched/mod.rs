//! Serialized BSP scheduling policy. No platform registers or heap storage.
mod quota;
pub use quota::CpuQuota;

mod queue;
pub use queue::*;

/// The caller holds the BSP lock until the interrupt-enable/halt pair.
pub fn next_interrupt(refill: Option<u64>, timer: Option<u64>) -> Option<u64> {
    refill.into_iter().chain(timer).min()
}
pub fn deadline(now: u64, quantum: u64, timer: Option<u64>) -> u64 {
    now.saturating_add(quantum).min(timer.unwrap_or(u64::MAX))
}
pub fn remaining(stop: u64, now: u64) -> Option<u64> {
    stop.checked_sub(now).filter(|&ns| ns != 0)
}
