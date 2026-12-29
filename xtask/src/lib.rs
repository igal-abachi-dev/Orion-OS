//! Orion OS build, test and lab harness.
//!
//! This crate is a *host tool*. It never runs inside the guest. Guest crates are
//! built by invoking cargo with an explicit `--target` and `--target-dir`, so
//! nothing from this crate's feature set can leak into Quartz.
#![forbid(unsafe_code)]

pub mod cases;
pub mod ci;
pub mod cli;
pub mod doctor;
pub mod evidence;
pub mod exit;
pub mod extra;
pub mod hashing;
pub mod image;
pub mod layering;
pub mod qdbg;
pub mod qemu;
pub mod reference;
pub mod repo;
pub mod runroot;
pub mod secrets;
pub mod tmp;
pub mod toolchain;
pub mod trust;
pub mod util;
