//! Every protocol spoken between Orion processes, with small client wrappers.
//!
//! A protocol is an enum of requests. Authority never appears in a message:
//! what a client may do is decided by *which capability* it calls through,
//! and the server learns that from the kernel-supplied badge.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod auth;
pub mod blk;
pub mod fs;
pub mod input;
pub mod llm;
pub mod net;
pub mod nic;
pub mod reg;
pub mod sys;
pub mod win;
