//! Bounded object storage. Only live references can obtain new pins.
use super::{Allocation, Budget, Charge, Cost, Label};
use super::{Indexed, Keys};
use core::sync::atomic::{AtomicU64, Ordering};
use quartz_abi::{Error, Kind};

static NEXT: AtomicU64 = AtomicU64::new(1);
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct ObjectId {
    slot: u32,
    generation: u64,
    kind: Kind,
}
impl ObjectId {
    #[cfg(feature = "lab")]
    pub(crate) fn label(self) -> u64 {
        self.generation
    }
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

impl<T> Keys for Entry<'_, T> {
    fn key(&self, _: usize) -> (u64, u64) {
        (self.generation, 0)
    }
}
// The charge, next link and entries occupy one allocation. Stable slot
// numbers coexist with global generations when earlier blocks disappear.
pub struct Slab<'a, T, const N: usize, const WIDTH: usize = 12> {
    kind: Kind,
    entries: Indexed<'a, Entry<'a, T>, WIDTH, 1>,
}
impl<'a, T, const N: usize, const WIDTH: usize> Slab<'a, T, N, WIDTH> {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            entries: Indexed::new(),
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
        let slot = self.entries.insert(
            budget,
            N,
            Entry {
                value,
                generation,
                refs: 1,
                pins: 0,
                _charge: charge,
                _usage: usage,
            },
        )?;
        self.entries.at(slot)._usage.publish();
        Ok(ObjectId {
            slot,
            generation,
            kind: self.kind,
        })
    }
    fn remove(&mut self, slot: u32) {
        self.entries.remove(slot);
    }
    fn entry(&self, id: ObjectId) -> Result<&Entry<'a, T>, Error> {
        if id.kind != self.kind {
            return Err(Error::Denied);
        }
        if self.entries.find(0, (id.generation, 0)) != Some(id.slot) {
            return Err(Error::Stale);
        }
        Ok(self.entries.at(id.slot))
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
        Ok(self.entries.at_mut(id.slot))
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
        let e = self.entries.at_mut(id.slot);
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
