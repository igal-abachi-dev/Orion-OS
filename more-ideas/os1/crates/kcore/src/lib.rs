//! The Orion microkernel core: capabilities, IPC, scheduling, memory objects.
//!
//! This crate contains every policy decision the kernel makes and not a single
//! `unsafe` block. It talks to the machine through the [`Hal`] trait, so the
//! same code runs on bare metal and inside ordinary `cargo test` processes.
//!
//! The kernel is event driven: there is one kernel stack per CPU, a trap saves
//! the user registers into the current thread, the core updates its state, and
//! the trap exit loads whichever thread should run next. A blocked thread is
//! pure data, never a suspended kernel stack.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod cap;
mod frames;
mod kernel;
mod slab;
#[cfg(test)]
mod tests;

pub use cap::{Cap, Table};
pub use frames::Frames;
pub use kernel::{Event, FaultInfo, Kernel};
pub use slab::{Id, Slab};

use abi::Result;

/// User-mode register file, in the exact order the trap stub pushes it.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Frame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

pub const USER_CS: u64 = 0x23;
pub const USER_SS: u64 = 0x1B;
pub const KERNEL_CS: u64 = 0x08;
pub const KERNEL_SS: u64 = 0x10;

impl Frame {
    /// Registers of a brand-new user thread.
    pub fn user(entry: u64, sp: u64, arg: u64) -> Frame {
        Frame { rip: entry, rsp: sp, rdi: arg, cs: USER_CS, ss: USER_SS, rflags: 0x202, ..Default::default() }
    }
}

/// How a page is mapped into a user address space.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Prot {
    /// [`abi::prot`] bits.
    pub bits: u64,
    /// [`abi::cache`] value.
    pub cache: u64,
}

/// Everything the core needs from the machine.
pub trait Hal {
    /// A user address space (page-table root).
    type Space;

    fn space_new(&mut self, frames: &mut Frames) -> Result<Self::Space>;
    fn space_free(&mut self, frames: &mut Frames, space: Self::Space);
    fn space_activate(&mut self, space: &Self::Space);
    fn map(&mut self, frames: &mut Frames, space: &mut Self::Space, va: u64, pa: u64, prot: Prot) -> Result<()>;
    fn unmap(&mut self, space: &mut Self::Space, va: u64);
    /// Physical address and protection of a mapped user page.
    fn translate(&self, space: &Self::Space, va: u64) -> Option<(u64, Prot)>;

    fn phys_read(&self, pa: u64, buf: &mut [u8]);
    fn phys_write(&mut self, pa: u64, buf: &[u8]);
    fn phys_copy(&mut self, dst: u64, src: u64, len: usize);
    fn phys_zero(&mut self, pa: u64, len: usize);

    /// Monotonic nanoseconds since boot.
    fn now(&self) -> u64;
    fn unix_base_ns(&self) -> u64;
    /// Ask for a timer event at `deadline` (`u64::MAX` = none needed).
    fn set_timer(&mut self, deadline: u64);

    /// Route an interrupt line to `vector`, initially masked. Returns the GSI
    /// and whether the line ended up level triggered.
    fn irq_setup(&mut self, line: u32, flags: u64, vector: u8) -> Result<(u32, bool)>;
    fn irq_mask(&mut self, gsi: u32, masked: bool);
    /// Address and data a device must write to raise `vector`.
    fn msi_message(&self, vector: u8) -> (u32, u32);

    fn port_in(&mut self, port: u16, width: u8) -> u32;
    fn port_out(&mut self, port: u16, width: u8, val: u32);

    fn log(&mut self, bytes: &[u8]);
    fn klog_read(&self, out: &mut alloc::vec::Vec<u8>);
    fn random(&mut self, buf: &mut [u8]);
    fn power(&mut self, op: u64);
    /// Registers of the idle loop.
    fn idle_frame(&self) -> Frame;
}
