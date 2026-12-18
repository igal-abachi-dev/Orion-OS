//! NovaOS system-call and IPC message ABI.
//!
//! All userspace ↔ kernel communication goes through capability invocation.
//! This crate defines the numeric syscall numbers, message tags, and
//! common payload layouts.

#![no_std]

/// Syscall numbers (x86_64: `rax`).
#[repr(u64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syscall {
    /// Invoke a capability (primary entry point).
    Invoke = 0,
    /// Yield the current thread.
    Yield = 1,
    /// Debug print (early bring-up only; will be removed or gated).
    DebugPrint = 2,
}

/// Capability rights bits (subset of seL4-style rights).
pub mod rights {
    pub const READ: u8 = 1 << 0;
    pub const WRITE: u8 = 1 << 1;
    pub const GRANT: u8 = 1 << 2; // can be transferred
    pub const EXECUTE: u8 = 1 << 3;
}

/// Common capability types (kernel object kinds).
#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapType {
    Null = 0,
    Untyped = 1,
    CNode = 2,
    Tcb = 3,
    Endpoint = 4,
    Notification = 5,
    VSpace = 6,
    Page = 7,
    Irq = 8,
    Frame = 9,
}

/// Message registers layout for Invoke (simplified).
/// Real implementation will use a more complete seL4-style message info.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MessageInfo {
    pub label: u64,       // method / operation
    pub caps_unwrapped: u8,
    pub extra_caps: u8,
    pub length: u16,      // words in message
}

/// Standard labels for common operations (examples).
pub mod label {
    pub const WRITE: u64 = 1;
    pub const READ: u64 = 2;
    pub const MAP: u64 = 3;
    pub const UNMAP: u64 = 4;
    pub const SEND: u64 = 5;
    pub const RECV: u64 = 6;
    pub const SIGNAL: u64 = 7;
    pub const WAIT: u64 = 8;
}
