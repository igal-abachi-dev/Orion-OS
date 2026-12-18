//! Owned capabilities. Dropping one gives up the authority it carried.
use crate::sys::{call, call2};
use abi::{Error, Result, nr, rights};

#[derive(Debug)]
pub struct Handle(u32);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = call(nr::CLOSE, [self.0 as u64, 0, 0, 0, 0, 0]);
    }
}
impl Handle {
    pub(crate) fn from_raw(h: u32) -> Handle {
        Handle(h)
    }
    pub(crate) fn raw(&self) -> u32 {
        self.0
    }
    pub(crate) fn into_raw(self) -> u32 {
        let h = self.0;
        core::mem::forget(self);
        h
    }
    /// Derive a capability with at most these rights; `badge` 0 keeps ours.
    pub fn mint(&self, rights: u32, badge: u64) -> Result<Handle> {
        call(nr::MINT, [self.0 as u64, rights as u64, badge, 0, 0, 0]).map(|h| Handle(h as u32))
    }
    pub fn dup(&self) -> Result<Handle> {
        self.mint(rights::ALL, 0)
    }
    /// Invalidate everything ever minted from this handle, system-wide.
    pub fn revoke(&self) -> Result<()> {
        call(nr::REVOKE, [self.0 as u64, 0, 0, 0, 0, 0]).map(drop)
    }
    /// Object kind and rights.
    pub fn info(&self) -> Result<(u64, u32)> {
        call2(nr::INFO, [self.0 as u64, 0, 0, 0, 0, 0]).map(|(k, r)| (k, r as u32))
    }
}

/// A set of 64 signal bits that can be waited on.
pub struct Notif(pub Handle);
impl Notif {
    pub fn new() -> Result<Notif> {
        call(nr::NOTIF_CREATE, [0; 6]).map(|h| Notif(Handle(h as u32)))
    }
    pub fn signal(&self, bits: u64) {
        let _ = call(nr::SIGNAL, [self.0.raw() as u64, bits, 0, 0, 0, 0]);
    }
    /// Wait until `deadline` (see [`crate::time`]) and take the pending bits.
    pub fn wait(&self, deadline: u64) -> Result<u64> {
        call2(nr::WAIT, [self.0.raw() as u64, deadline, 0, 0, 0, 0]).map(|r| r.1)
    }
    /// A capability that can signal but not wait, for handing to a peer.
    pub fn sender(&self) -> Result<Handle> {
        self.0.mint(rights::WRITE | rights::DUP | rights::GRANT, 0)
    }
}

/// The root of hardware authority, or an attenuated piece of it.
pub struct Resource(pub Handle);
impl Resource {
    fn op(&self, n: u64, a: [u64; 4]) -> Result<(u64, u64)> {
        call2(n, [self.0.raw() as u64, a[0], a[1], a[2], a[3], 0])
    }
    pub fn phys(&self, pa: u64, len: u64, cache: u64) -> Result<crate::Mem> {
        self.op(nr::MEM_PHYS, [pa, len, cache, 0]).map(|r| crate::Mem(Handle(r.0 as u32)))
    }
    pub fn paddr(&self, m: &crate::Mem, off: u64) -> Result<u64> {
        self.op(nr::MEM_PADDR, [m.0.raw() as u64, off, 0, 0]).map(|r| r.0)
    }
    pub fn irq(&self, line: u32, flags: u64) -> Result<Irq> {
        self.op(nr::IRQ_CREATE, [line as u64, flags, 0, 0]).map(|r| Irq(Handle(r.0 as u32)))
    }
    /// A message-signalled interrupt, with the address and data that raise it.
    pub fn msi(&self) -> Result<(Irq, u32, u32)> {
        self.op(nr::MSI_CREATE, [0; 4]).map(|r| (Irq(Handle(r.0 as u32)), (r.1 >> 32) as u32, r.1 as u32))
    }
    pub fn ports(&self, base: u16, len: u32) -> Result<Ports> {
        self.op(nr::PORTS_CREATE, [base as u64, len as u64, 0, 0]).map(|r| Ports(Handle(r.0 as u32)))
    }
    pub fn stat(&self, what: u64, buf: &mut [u8]) -> Result<usize> {
        self.op(nr::SYS_STAT, [what, buf.as_mut_ptr() as u64, buf.len() as u64, 0]).map(|r| r.0 as usize)
    }
    pub fn power(&self, op: u64) -> Result<()> {
        self.op(nr::POWER, [op, 0, 0, 0]).map(drop)
    }
}

pub struct Irq(pub Handle);
impl Irq {
    pub fn bind(&self, n: &Notif, bits: u64) -> Result<()> {
        call(nr::IRQ_BIND, [self.0.raw() as u64, n.0.raw() as u64, bits, 0, 0, 0]).map(drop)
    }
    /// Re-enable a level-triggered line after quietening the device.
    pub fn ack(&self) {
        let _ = call(nr::IRQ_ACK, [self.0.raw() as u64, 0, 0, 0, 0, 0]);
    }
}

pub struct Ports(pub Handle);
impl Ports {
    fn rd(&self, off: u16, w: u64) -> u32 {
        call(nr::PORT_IN, [self.0.raw() as u64, off as u64, w, 0, 0, 0]).unwrap_or(u32::MAX as u64) as u32
    }
    fn wr(&self, off: u16, w: u64, v: u32) {
        let _ = call(nr::PORT_OUT, [self.0.raw() as u64, off as u64, w, v as u64, 0, 0]);
    }
    pub fn r8(&self, off: u16) -> u8 {
        self.rd(off, 1) as u8
    }
    pub fn r32(&self, off: u16) -> u32 {
        self.rd(off, 4)
    }
    pub fn w8(&self, off: u16, v: u8) {
        self.wr(off, 1, v as u32)
    }
    pub fn w32(&self, off: u16, v: u32) {
        self.wr(off, 4, v)
    }
}

pub struct Proc(pub Handle);
impl Proc {
    pub fn kill(&self) {
        let _ = call(nr::PROC_KILL, [self.0.raw() as u64, 0, 0, 0, 0, 0]);
    }
    /// Signal `bits` when the process ends (immediately if it already has).
    pub fn watch(&self, n: &Notif, bits: u64) -> Result<()> {
        call(nr::PROC_WATCH, [self.0.raw() as u64, n.0.raw() as u64, bits, 0, 0, 0]).map(drop)
    }
    /// `None` while running, then the exit code.
    pub fn exit_code(&self) -> Option<i64> {
        match call2(nr::PROC_STATUS, [self.0.raw() as u64, 0, 0, 0, 0, 0]) {
            Ok((1, _)) => None,
            Ok((_, c)) => Some(c as i64),
            Err(_) => Some(Error::BadHandle as i64),
        }
    }
}
