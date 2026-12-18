use crate::Id;
use abi::{Error, Result, rights};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// A node in the derivation tree. Revoking a capability bumps its `epoch`;
/// every descendant remembers the epoch it was minted under, so revocation is
/// O(1) and the check is a short walk towards the root.
pub struct Lineage {
    parent: Option<Arc<Lineage>>,
    parent_epoch: u32,
    epoch: AtomicU32,
    depth: u32,
}

const MAX_DEPTH: u32 = 32;

/// An unforgeable reference to a kernel object plus the rights it conveys.
/// Deliberately not `Clone`: duplication must go through the kernel, which
/// keeps the object's reference counts.
pub struct Cap {
    pub obj: Id,
    pub rights: u32,
    pub badge: u64,
    pub(crate) line: Option<Arc<Lineage>>,
}

impl Cap {
    pub fn new(obj: Id, rights: u32) -> Cap {
        Cap { obj, rights, badge: 0, line: None }
    }
    pub fn has(&self, r: u32) -> bool {
        self.rights & r == r
    }
    /// False once any ancestor has been revoked since this was derived.
    pub fn valid(&self) -> bool {
        let mut n = self.line.as_ref();
        while let Some(l) = n {
            if let Some(p) = &l.parent
                && p.epoch.load(Relaxed) != l.parent_epoch
            {
                return false;
            }
            n = l.parent.as_ref();
        }
        true
    }
    /// Derive a weaker capability. The caller accounts for the new reference.
    pub(crate) fn derive(&mut self, keep: u32, badge: u64) -> Result<Cap> {
        if !self.has(rights::DUP) {
            return Err(Error::Denied);
        }
        if badge != 0 && self.badge != 0 {
            return Err(Error::Denied); // a badge, once set, is permanent
        }
        let me = self.line.get_or_insert_with(|| {
            Arc::new(Lineage { parent: None, parent_epoch: 0, epoch: AtomicU32::new(0), depth: 0 })
        });
        if me.depth >= MAX_DEPTH {
            return Err(Error::TooBig);
        }
        let line = Arc::new(Lineage {
            parent_epoch: me.epoch.load(Relaxed),
            depth: me.depth + 1,
            parent: Some(me.clone()),
            epoch: AtomicU32::new(0),
        });
        let badge = if badge != 0 { badge } else { self.badge };
        Ok(Cap { obj: self.obj, rights: self.rights & keep, badge, line: Some(line) })
    }
    /// Same authority at the same place in the tree; used for mappings, which
    /// must die exactly when the capability that created them would.
    pub(crate) fn alias(&self) -> Cap {
        Cap { obj: self.obj, rights: self.rights, badge: self.badge, line: self.line.clone() }
    }
    pub(crate) fn revoke_children(&self) {
        if let Some(l) = &self.line {
            l.epoch.fetch_add(1, Relaxed);
        }
    }
}

struct Slot {
    generation: u16,
    cap: Option<Cap>,
}

/// Per-process handle table. A handle is `generation << 16 | (index + 1)`, so
/// zero is never valid and a closed handle does not silently alias a new one.
#[derive(Default)]
pub struct Table {
    slots: Vec<Slot>,
    free: Vec<u16>,
}

const MAX_HANDLES: usize = 8192;

impl Table {
    pub fn insert(&mut self, cap: Cap) -> core::result::Result<u32, Cap> {
        let i = match self.free.pop() {
            Some(i) => i as usize,
            None if self.slots.len() < MAX_HANDLES => {
                self.slots.push(Slot { generation: 0, cap: None });
                self.slots.len() - 1
            }
            None => return Err(cap),
        };
        let s = &mut self.slots[i];
        s.cap = Some(cap);
        Ok((s.generation as u32) << 16 | (i as u32 + 1))
    }
    fn slot(&mut self, h: u32) -> Option<&mut Slot> {
        let i = (h & 0xFFFF).checked_sub(1)? as usize;
        self.slots.get_mut(i).filter(|s| s.generation == (h >> 16) as u16)
    }
    pub fn get(&mut self, h: u32) -> Result<&mut Cap> {
        self.slot(h).and_then(|s| s.cap.as_mut()).filter(|c| c.valid()).ok_or(Error::BadHandle)
    }
    pub fn take(&mut self, h: u32) -> Option<Cap> {
        let s = self.slot(h)?;
        let c = s.cap.take()?;
        s.generation = s.generation.wrapping_add(1);
        self.free.push((h & 0xFFFF) as u16 - 1);
        Some(c)
    }
    pub fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Remove every capability, or only those that have been revoked.
    pub fn drain(&mut self, only_revoked: bool, out: &mut Vec<Cap>) {
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.cap.as_ref().is_some_and(|c| !only_revoked || !c.valid()) {
                out.extend(s.cap.take());
                s.generation = s.generation.wrapping_add(1);
                self.free.push(i as u16);
            }
        }
    }
}
