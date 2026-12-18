//! Architecture abstraction layer.
//!
//! Currently only x86_64 is targeted. Future ports (AArch64, RISC-V)
//! will live alongside this module.

pub mod x86_64;

pub use x86_64::{halt, init};
