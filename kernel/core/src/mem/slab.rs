//! Bounded object storage. Only live references can obtain new pins.
use super::Rows;
use super::{Allocation, Budget, Charge, Cost, Label};
use core::sync::atomic::{AtomicU64, Ordering};
use quartz_abi::{Error, Kind};

static NEXT: AtomicU64 = AtomicU64::new(1);
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct ObjectId {
    slot: usize,
    generation: u64,
    kind: Kind,
}
impl ObjectId {
    pub fn kind(self) -> Kind {
        self.kind
    }
}

#[must_use = "release with Slab::unpin when the operation completes"]
#[derive(Debug)]
pub struct Pin(ObjectId);

struct Entry<'a, T> {
    value: T,
    generation: u64,
    refs: u32,
    pins: u32,
    _charge: Charge<'a>,
    _usage: Label<'a>,
}

// The charge, next link and entries occupy one allocation. Stable slot
// numbers coexist with global generations when earlier blocks disappear.
pub struct Slab<'a, T, const N: usize> {
    kind: Kind,
    entries: Rows<'a, Entry<'a, T>, 12>,
}
impl<'a, T, const N: usize> Slab<'a, T, N> {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            entries: Rows::new(),
        }
    }
    pub fn metadata_pages(&self) -> usize {
        self.entries.pages()
    }
    pub fn insert(&mut self, budget: &'a Budget<'a>, value: T) -> Result<ObjectId, Error> {
        let charge = budget.charge(Cost {
            objects: 1,
            ..Cost::default()
        })?;
        let generation = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |g| g.checked_add(1))
            .map_err(|_| Error::Quota)?;
        let payload = size_of::<T>() as u64;
        let usage = budget.label(
            Allocation::Object(self.kind),
            payload,
            size_of::<Option<Entry<'a, T>>>() as u64 - payload,
        )?;
        let i = self.entries.vacant(budget, N)?;
        let slot = self.entries.stable(i);
        usage.publish();
        self.entries[i] = Some(Entry {
            value,
            generation,
            refs: 1,
            pins: 0,
            _charge: charge,
            _usage: usage,
        });
        Ok(ObjectId {
            slot,
            generation,
            kind: self.kind,
        })
    }
    fn at_mut(&mut self, slot: usize) -> Option<&mut Option<Entry<'a, T>>> {
        let i = self.entries.position(slot)?;
        Some(&mut self.entries[i])
    }
    fn remove(&mut self, slot: usize) {
        *self.at_mut(slot).expect("live slot") = None;
        self.entries.trim();
    }
    fn entry(&self, id: ObjectId) -> Result<&Entry<'a, T>, Error> {
        if id.kind != self.kind {
            return Err(Error::Denied);
        }
        let i = self.entries.position(id.slot).ok_or(Error::Stale)?;
        self.entries[i]
            .as_ref()
            .filter(|e| e.generation == id.generation)
            .ok_or(Error::Stale)
    }
    pub fn get(&self, id: ObjectId, kind: Kind) -> Result<&T, Error> {
        if kind != self.kind {
            return Err(Error::Denied);
        }
        let e = self.entry(id)?;
        if e.refs == 0 {
            return Err(Error::Stale);
        }
        Ok(&e.value)
    }
    fn live(&mut self, id: ObjectId) -> Result<&mut Entry<'a, T>, Error> {
        self.get(id, self.kind)?;
        self.at_mut(id.slot)
            .and_then(Option::as_mut)
            .ok_or(Error::Stale)
    }
    pub(crate) fn get_mut(&mut self, id: ObjectId) -> Result<&mut T, Error> {
        Ok(&mut self.live(id)?.value)
    }
    pub fn retain(&mut self, id: ObjectId) -> Result<(), Error> {
        let e = self.live(id)?;
        e.refs = e.refs.checked_add(1).ok_or(Error::Quota)?;
        Ok(())
    }
    pub fn pin(&mut self, id: ObjectId) -> Result<Pin, Error> {
        let e = self.live(id)?;
        e.pins = e.pins.checked_add(1).ok_or(Error::Quota)?;
        Ok(Pin(id))
    }
    pub fn pinned(&self, pin: &Pin) -> Result<&T, Error> {
        Ok(&self.entry(pin.0)?.value)
    }
    pub fn close(&mut self, id: ObjectId) -> Result<(), Error> {
        let e = self.live(id)?;
        e.refs -= 1;
        if e.refs == 0 && e.pins == 0 {
            self.remove(id.slot);
        }
        Ok(())
    }
    pub fn unpin(&mut self, pin: Pin) -> Result<(), (Error, Pin)> {
        let id = pin.0;
        if let Err(err) = self.entry(id) {
            return Err((err, pin));
        }
        let Some(e) = self.at_mut(id.slot).and_then(Option::as_mut) else {
            return Err((Error::Stale, pin));
        };
        if e.pins == 0 {
            return Err((Error::Stale, pin));
        }
        e.pins -= 1;
        if e.refs == 0 && e.pins == 0 {
            self.remove(id.slot);
        }
        Ok(())
    }
}
