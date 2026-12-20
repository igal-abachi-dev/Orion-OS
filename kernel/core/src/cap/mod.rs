//! Per-process capability slots. The caller index comes from the running
//! thread. Never accept it from an untrusted argument register.
use crate::mem::{Budget, Charge, Cost, ObjectId, Slab};
use quartz_abi::{CapId, Error, Kind, Rights};
pub const MAX_DEPTH: usize = 8;

/// A retained path is a copy of immutable slot-generation identities.
/// Closing or recycling an intermediate slot cannot sever the path.
#[derive(Clone, Copy)]
pub struct Branch(CapId);
impl Branch {
    pub fn contains(self, cap: &Resolved) -> bool {
        cap.ancestors.contains(&Some(self.0))
    }
}
/// Called under the kernel lock. Resources keep their own path snapshot
/// even if their originating slot closes. All callbacks must be idempotent
/// and complete synchronously before the backing references are released.
pub trait Invalidate<H: References> {
    fn transfers(&mut self, branch: Branch);
    fn mappings(&mut self, branch: Branch, store: &mut H);
    fn waits(&mut self, branch: Branch);
}

/// One strong reference per live slot. Kernel object stores must keep the
/// object alive through the matching release, including after owner exit.
pub trait References {
    fn acquire(&mut self, id: ObjectId) -> Result<(), Error>;
    fn release(&mut self, id: ObjectId);
}
impl<T, const N: usize> References for Slab<'_, T, N> {
    fn acquire(&mut self, id: ObjectId) -> Result<(), Error> {
        self.retain(id)
    }
    fn release(&mut self, id: ObjectId) {
        self.close(id).expect("slot owns reference")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub object: ObjectId,
    pub rights: Rights,
    pub badge: Option<u64>,
    ancestors: [Option<CapId>; MAX_DEPTH],
}
struct Entry<'a> {
    cap: Resolved,
    dead: bool,
    _charge: Charge<'a>,
}
struct Slot<'a> {
    generation: u32,
    entry: Option<Entry<'a>>,
}
pub struct CSpaces<'a, H: References, const C: usize, const S: usize, const MAX: u32 = { u32::MAX }>
{
    store: H,
    slots: [[Slot<'a>; S]; C],
}
impl<'a, H: References, const C: usize, const S: usize, const MAX: u32> CSpaces<'a, H, C, S, MAX> {
    pub fn new(store: H) -> Self {
        Self {
            store,
            slots: core::array::from_fn(|_| {
                core::array::from_fn(|_| Slot {
                    generation: 1,
                    entry: None,
                })
            }),
        }
    }
    /// Kernel construction only. Never release references owned by slots.
    pub fn store_mut(&mut self) -> &mut H {
        &mut self.store
    }
    /// Trusted bootstrap insertion. No rights are inferred from the object type.
    pub fn grant(
        &mut self,
        owner: usize,
        b: &'a Budget<'_>,
        object: ObjectId,
        rights: Rights,
    ) -> Result<CapId, Error> {
        Rights::decode(object.kind(), rights.bits())?;
        self.insert(
            owner,
            b,
            Resolved {
                object,
                rights,
                badge: None,
                ancestors: [None; MAX_DEPTH],
            },
        )
    }
    /// An overbroad request fails instead of silently changing the contract.
    /// An omitted badge inherits its parent's assignment.
    pub fn derive(
        &mut self,
        owner: usize,
        b: &'a Budget<'_>,
        id: CapId,
        rights: Rights,
        badge: Option<u64>,
    ) -> Result<CapId, Error> {
        let mut cap = self.inspect(owner, id)?;
        cap.rights = cap.rights.derive(cap.object.kind(), rights)?;
        if let Some(value) = badge {
            if cap.object.kind() != Kind::Endpoint || cap.badge.is_some_and(|old| old != value) {
                return Err(Error::Denied);
            }
            cap.badge = Some(value);
        }
        *cap.ancestors
            .iter_mut()
            .find(|a| a.is_none())
            .ok_or(Error::Quota)? = Some(id);
        self.insert(owner, b, cap)
    }
    /// The factory issues execute authority. The source VMO supplies
    /// revocation lineage. Normal derive remains strictly attenuating.
    pub(crate) fn issue_code(
        &mut self,
        owner: usize,
        b: &'a Budget<'_>,
        factory: CapId,
        source: CapId,
    ) -> Result<CapId, Error> {
        self.lookup(owner, factory, Kind::CodeFactory, Rights::MANAGE)?;
        let mut cap = self.lookup(
            owner,
            source,
            Kind::Vmo,
            Rights::MANAGE | Rights::READ | Rights::MAP | Rights::DERIVE,
        )?;
        cap.rights = Rights::READ | Rights::MAP | Rights::EXECUTE;
        *cap.ancestors
            .iter_mut()
            .find(|a| a.is_none())
            .ok_or(Error::Quota)? = Some(source);
        self.insert(owner, b, cap)
    }
    fn insert(&mut self, owner: usize, b: &'a Budget<'_>, cap: Resolved) -> Result<CapId, Error> {
        let row = self.slots.get_mut(owner).ok_or(Error::Denied)?;
        let (index, slot) = row
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.entry.is_none() && (1..=MAX).contains(&s.generation))
            .ok_or(Error::Quota)?;
        // Give each table a disjoint slot range. Always check the caller before
        // indexing even if a handle names another process's live slot.
        let raw = owner
            .checked_mul(S)
            .and_then(|v| v.checked_add(index))
            .ok_or(Error::Quota)?;
        let id = CapId::new(
            u32::try_from(raw).map_err(|_| Error::Quota)?,
            slot.generation,
        )?;
        let charge = b.charge(Cost {
            slots: 1,
            ..Cost::default()
        })?;
        self.store.acquire(cap.object)?;
        slot.entry = Some(Entry {
            cap,
            dead: false,
            _charge: charge,
        });
        Ok(id)
    }
    fn find(&self, owner: usize, id: CapId) -> Result<usize, Error> {
        let row = self.slots.get(owner).ok_or(Error::Denied)?;
        let i = (id.slot() as usize)
            .checked_sub(owner.checked_mul(S).ok_or(Error::Denied)?)
            .ok_or(Error::Denied)?;
        let s = row.get(i).ok_or(Error::Denied)?;
        if s.generation != id.generation() || s.entry.as_ref().is_none_or(|entry| entry.dead) {
            return Err(Error::Stale);
        }
        Ok(i)
    }
    /// Authorize by caller and generation before decoding kind-specific masks.
    pub fn inspect(&self, owner: usize, id: CapId) -> Result<Resolved, Error> {
        let i = self.find(owner, id)?;
        Ok(self.slots[owner][i].entry.as_ref().ok_or(Error::Stale)?.cap)
    }
    pub fn lookup(
        &self,
        owner: usize,
        id: CapId,
        kind: Kind,
        required: Rights,
    ) -> Result<Resolved, Error> {
        let cap = self.inspect(owner, id)?;
        if cap.object.kind() != kind {
            return Err(Error::Denied);
        }
        cap.rights.require(required)?;
        Ok(cap)
    }
    pub fn close(&mut self, owner: usize, id: CapId) -> Result<(), Error> {
        let i = self.find(owner, id)?;
        Self::release(&mut self.store, &mut self.slots[owner][i])
    }
    pub fn revoke(
        &mut self,
        owner: usize,
        id: CapId,
        hooks: &mut impl Invalidate<H>,
    ) -> Result<usize, Error> {
        self.inspect(owner, id)?.rights.require(Rights::REVOKE)?;
        let branch = Branch(id);
        // Invalidate the entire subtree before any cleanup can wake a waiter.
        for e in self
            .slots
            .iter_mut()
            .flatten()
            .filter_map(|s| s.entry.as_mut())
        {
            e.dead |= branch.contains(&e.cap);
        }
        hooks.transfers(branch);
        hooks.mappings(branch, &mut self.store);
        hooks.waits(branch);
        let mut n = 0;
        for slot in self.slots.iter_mut().flatten() {
            if slot.entry.as_ref().is_some_and(|e| e.dead) {
                Self::release(&mut self.store, slot)?;
                n += 1;
            }
        }
        Ok(n)
    }
    fn release(store: &mut H, slot: &mut Slot<'a>) -> Result<(), Error> {
        let entry = slot.entry.take().ok_or(Error::Stale)?;
        slot.generation = if slot.generation == MAX {
            0
        } else {
            slot.generation + 1
        };
        store.release(entry.cap.object);
        Ok(())
    }
}
impl<H: References, const C: usize, const S: usize, const MAX: u32> Drop
    for CSpaces<'_, H, C, S, MAX>
{
    fn drop(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            if let Some(e) = slot.entry.take() {
                self.store.release(e.cap.object)
            }
        }
    }
}
