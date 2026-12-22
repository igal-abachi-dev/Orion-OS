//! Serialized BSP scheduling policy. No platform registers or heap storage.
mod quota;
pub use quota::CpuQuota;

mod queue;
pub use queue::*;
