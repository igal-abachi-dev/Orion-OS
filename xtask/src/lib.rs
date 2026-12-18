//! Orion OS build, test and lab harness.
//!
//! This crate is a *host tool*. It never runs inside the guest. Guest crates are
//! built by invoking cargo with an explicit `--target` and `--target-dir`, so
//! nothing from this crate's feature set can leak into Quartz.
#![forbid(unsafe_code)]

pub mod cases;
pub mod cli;
pub mod doctor;
pub mod exit;
pub mod hashing;
pub mod inputs;
pub mod layering;
pub mod repo;
pub mod runroot;
pub mod toolchain;
