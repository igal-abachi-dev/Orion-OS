//! Bounded object storage. Only live references can obtain new pins.
use super::{Budget, Charge, Cost};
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
}

pub struct Slab<'a, T, const N: usize> {
    kind: Kind,
    entries: [Option<Entry<'a, T>>; N],
}
impl<'a, T, const N: usize> Slab<'a, T, N> {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            entries: core::array::from_fn(|_| None),
        }
    }
    pub fn insert(&mut self, budget: &'a Budget<'_>, value: T) -> Result<ObjectId, Error> {
        let slot = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Quota)?;
        // Conservatively charge a whole table page even for a partial entry.
        let charge = budget.charge(Cost {
            objects: 1,
            tables: core::mem::size_of::<Option<Entry<'_, T>>>().div_ceil(4096) as u64,
            ..Cost::default()
        })?;
        // Global ticket prevents same-kind cross-slab aliasing. Exhaustion is permanent.
        let generation = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |g| g.checked_add(1))
            .map_err(|_| Error::Quota)?;
        self.entries[slot] = Some(Entry {
            value,
            generation,
            refs: 1,
            pins: 0,
            _charge: charge,
        });
        Ok(ObjectId {
            slot,
            generation,
            kind: self.kind,
        })
    }
    fn entry(&self, id: ObjectId) -> Result<&Entry<'a, T>, Error> {
        if id.kind != self.kind {
            return Err(Error::Denied);
        }
        self.entries
            .get(id.slot)
            .and_then(Option::as_ref)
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
        self.entries[id.slot].as_mut().ok_or(Error::Stale)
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
            self.entries[id.slot] = None;
        }
        Ok(())
    }
    pub fn unpin(&mut self, pin: Pin) -> Result<(), (Error, Pin)> {
        let id = pin.0;
        if let Err(err) = self.entry(id) {
            return Err((err, pin));
        }
        let Some(e) = self.entries[id.slot].as_mut() else {
            return Err((Error::Stale, pin));
        };
        if e.pins == 0 {
            return Err((Error::Stale, pin));
        }
        e.pins -= 1;
        if e.refs == 0 && e.pins == 0 {
            self.entries[id.slot] = None;
        }
        Ok(())
    }
}
