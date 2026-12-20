//! Per-process capability slots. The caller index comes from the running
//! thread. Never accept it from an untrusted argument register.
use crate::mem::{Allocation, Budget, Charge, Cost, Label, ObjectId, Slab};
use alloc::vec::Vec;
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
    _usage: Label<'a>,
}
// Keep only generation tombstones when a handle page is empty. They
// survive until the CSpace is destroyed, including permanently retired slots.
const WIDTH: usize = 4096 / core::mem::size_of::<Option<Entry<'static>>>();
#[derive(Clone, Copy)]
struct Slot {
    generation: u32,
}
struct HandlePage<'a> {
    owner: usize,
    first: usize,
    meta: [Slot; WIDTH],
    entries: Vec<Option<Entry<'a>>>,
    page: Option<Charge<'a>>,
}
impl HandlePage<'_> {
    fn reclaim(&mut self) {
        if self.entries.iter().all(Option::is_none) {
            self.entries = Vec::new();
            self.page = None;
        }
    }
}
pub struct CSpaces<'a, H: References, const C: usize, const S: usize, const MAX: u32 = { u32::MAX }>
{
    store: H,
    pages: Vec<HandlePage<'a>>,
}
impl<'a, H: References, const C: usize, const S: usize, const MAX: u32> CSpaces<'a, H, C, S, MAX> {
    pub fn new(store: H) -> Self {
        Self {
            store,
            pages: Vec::new(),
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
        if owner >= C {
            return Err(Error::Denied);
        }
        if MAX == 0 || S == 0 {
            return Err(Error::Quota);
        }
        let mut next = 0;
        let mut candidate = None;
        for (i, page) in self
            .pages
            .iter()
            .enumerate()
            .filter(|(_, p)| p.owner == owner)
        {
            next = page.first + WIDTH;
            if page.page.as_ref().is_some_and(|payer| !payer.billed_to(b)) {
                continue;
            }
            if let Some(k) = (0..WIDTH.min(S - page.first)).find(|&j| {
                (1..=MAX).contains(&page.meta[j].generation)
                    && page.entries.get(j).is_none_or(Option::is_none)
            }) {
                candidate = Some((i, k));
                break;
            }
        }
        let (i, k) = candidate.unwrap_or((self.pages.len(), 0));
        if i == self.pages.len() && next >= S {
            return Err(Error::Quota);
        }
        let (index, generation) = self
            .pages
            .get(i)
            .map_or((next, 1), |p| (p.first + k, p.meta[k].generation));
        let raw = owner
            .checked_mul(S)
            .and_then(|v| v.checked_add(index))
            .ok_or(Error::Quota)?;
        let id = CapId::new(u32::try_from(raw).map_err(|_| Error::Quota)?, generation)?;
        let charge = b.charge(Cost {
            slots: 1,
            ..Cost::default()
        })?;
        let bytes = core::mem::size_of::<Resolved>() as u64;
        let usage = b.label(
            Allocation::Handle,
            bytes,
            core::mem::size_of::<Option<Entry<'a>>>() as u64 - bytes,
        )?;
        let fresh = if self.pages.get(i).is_none_or(|p| p.page.is_none()) {
            let debit = b.charge(Cost {
                tables: 1,
                ..Cost::default()
            })?;
            let mut entries = Vec::new();
            entries.try_reserve_exact(WIDTH).map_err(|_| Error::Quota)?;
            entries.resize_with(WIDTH, || None);
            if i == self.pages.len() {
                self.pages.try_reserve(1).map_err(|_| Error::Quota)?;
            }
            Some((debit, entries))
        } else {
            None
        };
        self.store.acquire(cap.object)?;
        if i == self.pages.len() {
            self.pages.push(HandlePage {
                owner,
                first: next,
                meta: [Slot { generation: 1 }; WIDTH],
                entries: Vec::new(),
                page: None,
            });
        }
        let page = &mut self.pages[i];
        if let Some((debit, entries)) = fresh {
            page.page = Some(debit);
            page.entries = entries;
        }
        page.entries[k] = Some(Entry {
            cap,
            dead: false,
            _charge: charge,
            _usage: usage,
        });
        Ok(id)
    }
    fn find(&self, owner: usize, id: CapId) -> Result<(usize, usize), Error> {
        if owner >= C {
            return Err(Error::Denied);
        }
        let idx = (id.slot() as usize)
            .checked_sub(owner.checked_mul(S).ok_or(Error::Denied)?)
            .filter(|&v| v < S)
            .ok_or(Error::Denied)?;
        let i = self
            .pages
            .iter()
            .position(|p| p.owner == owner && p.first == idx / WIDTH * WIDTH)
            .ok_or(Error::Stale)?;
        let page = &self.pages[i];
        let k = idx % WIDTH;
        let s = page.meta[k];
        if s.generation != id.generation()
            || page
                .entries
                .get(k)
                .and_then(Option::as_ref)
                .is_none_or(|entry| entry.dead)
        {
            return Err(Error::Stale);
        }
        Ok((i, k))
    }
    pub fn inspect(&self, owner: usize, id: CapId) -> Result<Resolved, Error> {
        let (i, k) = self.find(owner, id)?;
        Ok(self.pages[i].entries[k].as_ref().ok_or(Error::Stale)?.cap)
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
        let (i, k) = self.find(owner, id)?;
        let page = &mut self.pages[i];
        Self::release(&mut self.store, page, k)?;
        page.reclaim();
        Ok(())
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
            .pages
            .iter_mut()
            .flat_map(|p| p.entries.iter_mut().flatten())
        {
            e.dead |= branch.contains(&e.cap);
        }
        hooks.transfers(branch);
        hooks.mappings(branch, &mut self.store);
        hooks.waits(branch);
        let mut n = 0;
        for page in &mut self.pages {
            for k in 0..page.entries.len() {
                if page.entries[k].as_ref().is_some_and(|e| e.dead) {
                    Self::release(&mut self.store, page, k)?;
                    n += 1;
                }
            }
            page.reclaim();
        }
        Ok(n)
    }
    fn release(store: &mut H, page: &mut HandlePage<'a>, k: usize) -> Result<(), Error> {
        let entry = page.entries[k].take().ok_or(Error::Stale)?;
        let slot = &mut page.meta[k];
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
        for e in self.pages.iter().flat_map(|p| p.entries.iter().flatten()) {
            self.store.release(e.cap.object)
        }
    }
}
