//! Per-process capability slots. The caller index comes from the running
//! thread. Never accept it from an untrusted argument register.
use crate::mem::{Allocation, Budget, Charge, Cost, Label, ObjectId, Slab};
use alloc::vec::Vec;
use quartz_abi::{CapId, Error, Kind, Rights};
mod tree;
pub use tree::Branch;
use tree::{Key, Node};

/// Called under the kernel lock. Resources keep their own path snapshot
/// even if their originating slot closes. All callbacks must be idempotent
/// and complete synchronously before the backing references are released.
pub trait Invalidate<H: References> {
    fn transfers(&mut self, branch: Branch<'_>);
    /// Return whether mappings were removed and other branches may be unpinned.
    fn mappings(&mut self, branch: Branch<'_>, store: &mut H) -> bool;
    fn waits(&mut self, branch: Branch<'_>);
    /// Drain the holds of cancelled operations, including any additional
    /// authorities outside the branch. Use the existing queue storage.
    /// The directory retires matching holds even if a hook dropped them.
    fn cancelled_holds(&mut self) -> impl Iterator<Item = LineageHold> {
        core::iter::empty()
    }
}

/// Identifies the immediate issuer of a resource's authority snapshot.
#[derive(Clone, Copy)]
pub struct Issuer(Key);
impl Issuer {
    pub fn matches(self, cap: &Resolved) -> bool {
        self.0 == cap.issuer
    }
}

/// One strong reference per live slot. Kernel object stores must keep the
/// object alive through the matching release, including after owner exit.
pub trait References {
    fn acquire(&mut self, id: ObjectId) -> Result<(), Error>;
    fn release(&mut self, id: ObjectId);
    /// Check live resources that keep an issuer revocable after close.
    fn retains_issuer(&self, _: Issuer) -> bool {
        false
    }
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
    key: Key,
    issuer: Key,
}
/// Keeps a queued transfer or wait revocable after its handle closes.
/// The resource must own its backing reference separately.
#[must_use = "release the lineage hold when the resource ends"]
pub struct LineageHold(Resolved);
impl LineageHold {
    pub fn snapshot(&self) -> Resolved {
        self.0
    }
}
struct Entry<'a> {
    cap: Resolved,
    _charge: Charge<'a>,
    _usage: Label<'a>,
}
// Keep only generation tombstones when a handle page is empty. They
// survive until the CSpace is destroyed, including permanently retired slots.
// One allocation per billed page. Slot and lineage indices are independent
// so a closed issuer can retain its node while its slot is reused.
struct Row<'a> {
    entry: Option<Entry<'a>>,
    node: Node,
}
const WIDTH: usize = 4096 / size_of::<Row<'static>>();
#[derive(Clone, Copy)]
struct Slot {
    generation: u32,
}
struct HandlePage<'a> {
    owner: usize,
    first: usize,
    meta: [Slot; WIDTH],
    rows: Vec<Row<'a>>,
    used: usize,
    page: Option<Charge<'a>>,
}
pub struct CSpaces<'a, H: References, const C: usize, const S: usize, const MAX: u32 = { u32::MAX }>
{
    store: H,
    pages: Vec<HandlePage<'a>>,
    directory_limit: usize,
    _directory: Charge<'a>,
}
impl<'a, H: References, const C: usize, const S: usize, const MAX: u32> CSpaces<'a, H, C, S, MAX> {
    /// Reserve the supervisor's bounded generation directory up front.
    pub fn with_directory(store: H, supervisor: &'a Budget<'_>, pages: u64) -> Result<Self, Error> {
        let bytes = pages.checked_mul(4096).ok_or(Error::Quota)?;
        let limit = usize::try_from(bytes).map_err(|_| Error::Quota)? / size_of::<HandlePage<'a>>();
        if limit == 0 {
            return Err(Error::Invalid);
        }
        let (directory, charge) = crate::mem::reserve(supervisor, limit, Cost::default())?;
        Ok(Self {
            store,
            pages: directory,
            directory_limit: limit,
            _directory: charge,
        })
    }
    /// Kernel construction only. Never release references owned by slots.
    pub fn store_mut(&mut self) -> &mut H {
        &mut self.store
    }
    /// Check a fresh process before publishing any startup grants.
    pub(crate) fn empty(&self, owner: usize) -> bool {
        self.pages
            .iter()
            .filter(|p| p.owner == owner)
            .all(|p| p.rows.iter().all(|row| row.entry.is_none()))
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
                key: Key::NONE,
                issuer: Key::NONE,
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
        cap.issuer = cap.key;
        self.insert(owner, b, cap)
    }
    /// Trusted destination adapter only. The kernel must supply a consenting
    /// receiver and its budget. No syscall takes a raw destination index.
    pub fn derive_to(
        &mut self,
        owner: usize,
        destination: usize,
        b: &'a Budget<'_>,
        id: CapId,
        rights: Rights,
    ) -> Result<CapId, Error> {
        let mut cap = self.inspect(owner, id)?;
        cap.rights.require(Rights::GRANT)?;
        cap.rights = cap.rights.derive(cap.object.kind(), rights)?;
        cap.issuer = cap.key;
        self.insert(destination, b, cap)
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
        cap.issuer = cap.key;
        self.insert(owner, b, cap)
    }
    fn insert(
        &mut self,
        owner: usize,
        b: &'a Budget<'_>,
        mut cap: Resolved,
    ) -> Result<CapId, Error> {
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
            if page.used == WIDTH || page.page.as_ref().is_some_and(|payer| !payer.billed_to(b)) {
                continue;
            }
            if let Some(k) = (0..WIDTH.min(S - page.first)).find(|&j| {
                (1..=MAX).contains(&page.meta[j].generation)
                    && page.rows.get(j).is_none_or(|row| row.entry.is_none())
            }) {
                candidate = Some((i, k));
                break;
            }
        }
        let (i, k) = candidate.unwrap_or((self.pages.len(), 0));
        if i == self.pages.len() && (next >= S || i >= self.directory_limit) {
            return Err(Error::Quota);
        }
        let seed = 1 + (owner % MAX as usize) as u32;
        let (index, generation) = self
            .pages
            .get(i)
            .map_or((next, seed), |p| (p.first + k, p.meta[k].generation));
        let id = CapId::new(u32::try_from(index).map_err(|_| Error::Quota)?, generation)?;
        let charge = b.charge(Cost {
            slots: 1,
            ..Cost::default()
        })?;
        let bytes = core::mem::size_of::<Resolved>() as u64;
        let usage = b.label(
            Allocation::Handle,
            bytes,
            size_of::<Row<'a>>() as u64 - bytes,
        )?;
        let fresh = if self.pages.get(i).is_none_or(|p| p.page.is_none()) {
            let (mut rows, debit) = crate::mem::reserve(b, WIDTH, Cost::default())?;
            rows.resize_with(WIDTH, || Row {
                entry: None,
                node: Node::EMPTY,
            });

            Some((debit, rows))
        } else {
            None
        };
        let node_index = if fresh.is_some() {
            0
        } else {
            self.pages[i]
                .rows
                .iter()
                .position(|row| row.node.free())
                .ok_or(Error::Quota)?
        };
        cap.key = Key::new(i, node_index)?;
        self.store.acquire(cap.object)?;
        if i == self.pages.len() {
            self.pages.push(HandlePage {
                owner,
                first: next,
                meta: [Slot { generation: seed }; WIDTH],
                rows: Vec::new(),

                used: 0,
                page: None,
            });
        }
        let page = &mut self.pages[i];
        if let Some((debit, rows)) = fresh {
            page.page = Some(debit);
            page.rows = rows;
        }
        usage.publish();
        page.rows[k].entry = Some(Entry {
            cap,
            _charge: charge,
            _usage: usage,
        });
        tree::link(&mut self.pages, cap.key, cap.issuer, k);
        Ok(id)
    }
    fn find(&self, owner: usize, id: CapId) -> Result<(usize, usize), Error> {
        if owner >= C {
            return Err(Error::Denied);
        }
        let idx = id.slot() as usize;
        if idx >= S {
            return Err(Error::Denied);
        }
        let i = self
            .pages
            .iter()
            .position(|p| p.owner == owner && p.first == idx / WIDTH * WIDTH)
            .ok_or(Error::Denied)?;
        let page = &self.pages[i];
        let k = idx % WIDTH;
        let s = page.meta[k];
        let live = page
            .rows
            .get(k)
            .and_then(|row| row.entry.as_ref())
            .is_some();
        if s.generation != id.generation() || !live {
            return Err(Error::Stale);
        }
        Ok((i, k))
    }
    pub fn inspect(&self, owner: usize, id: CapId) -> Result<Resolved, Error> {
        let (i, k) = self.find(owner, id)?;
        Ok(self.pages[i].rows[k]
            .entry
            .as_ref()
            .ok_or(Error::Stale)?
            .cap)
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
        let key = Self::release(&mut self.store, page, k);
        let store = &self.store;
        tree::close(&mut self.pages, key, |k| store.retains_issuer(Issuer(k)));
        Ok(())
    }
    /// Called after cancelling pending operations and removing local mappings.
    /// Preserve the generation directory and any externally retained issuers.
    pub(crate) fn close_owner(&mut self, owner: usize) {
        for i in 0..self.pages.len() {
            if self.pages[i].owner != owner {
                continue;
            }
            for k in 0..WIDTH {
                if self.pages[i]
                    .rows
                    .get(k)
                    .is_some_and(|row| row.entry.is_some())
                {
                    let key = Self::release(&mut self.store, &mut self.pages[i], k);
                    let store = &self.store;
                    tree::close(&mut self.pages, key, |k| store.retains_issuer(Issuer(k)));
                }
            }
        }
        self.collect_lineage();
    }
    /// Acquire under the same exclusive access used to publish the resource.
    pub fn hold(&mut self, owner: usize, id: CapId) -> Result<LineageHold, Error> {
        let snapshot = self.inspect(owner, id)?;
        tree::hold(&mut self.pages, snapshot.issuer)?;
        Ok(LineageHold(snapshot))
    }
    /// Release on the directory that issued the hold. Its issuer may have
    /// been reclaimed during revocation or root closure.
    pub fn release_hold(&mut self, hold: LineageHold) {
        let store = &self.store;
        tree::release_hold(&mut self.pages, hold.0, |k| store.retains_issuer(Issuer(k)));
    }
    pub(crate) fn collect_snapshot(&mut self, cap: Resolved) {
        let store = &self.store;
        tree::collect_issuer(&mut self.pages, cap.issuer, |k| {
            store.retains_issuer(Issuer(k))
        });
    }
    pub(crate) fn collect_lineage(&mut self) {
        let store = &self.store;
        tree::collect(&mut self.pages, |k| store.retains_issuer(Issuer(k)));
    }
    pub fn revoke(
        &mut self,
        owner: usize,
        id: CapId,
        hooks: &mut impl Invalidate<H>,
    ) -> Result<usize, Error> {
        let cap = self.inspect(owner, id)?;
        cap.rights.require(Rights::REVOKE)?;
        let branch = tree::mark(&mut self.pages, cap.key);
        hooks.transfers(branch);
        let unmapped = hooks.mappings(branch, &mut self.store);
        hooks.waits(branch);
        let count = tree::drain(&mut self.pages, cap.key, |page, k| {
            Self::release(&mut self.store, page, k);
        });
        for hold in hooks.cancelled_holds() {
            self.release_hold(hold);
        }
        if unmapped {
            self.collect_lineage();
        }
        Ok(count)
    }
    fn release(store: &mut H, page: &mut HandlePage<'a>, k: usize) -> Key {
        let entry = page.rows[k].entry.take().expect("indexed live slot");
        let slot = &mut page.meta[k];
        slot.generation = if slot.generation == MAX {
            0
        } else {
            slot.generation + 1
        };
        store.release(entry.cap.object);
        entry.cap.key
    }
}
impl<H: References, const C: usize, const S: usize, const MAX: u32> Drop
    for CSpaces<'_, H, C, S, MAX>
{
    fn drop(&mut self) {
        for e in self
            .pages
            .iter()
            .flat_map(|p| p.rows.iter().filter_map(|row| row.entry.as_ref()))
        {
            self.store.release(e.cap.object)
        }
    }
}
