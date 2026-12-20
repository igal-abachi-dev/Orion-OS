//! Bounded object storage. Only live references can obtain new pins.
use super::{Allocation, Budget, Charge, Cost, Label};
use alloc::vec::Vec;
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

struct Block<'a, T> {
    entries: Vec<Option<Entry<'a, T>>>,
    budget: &'a Budget<'a>,
    _page: Charge<'a>,
}

pub struct Slab<'a, T, const N: usize> {
    kind: Kind,
    blocks: Vec<Option<Block<'a, T>>>,
    live: usize,
}
impl<'a, T, const N: usize> Slab<'a, T, N> {
    const SIZE: usize = core::mem::size_of::<Option<Entry<'a, T>>>();
    const WIDTH: usize = if Self::SIZE > 4096 {
        1
    } else {
        4096 / Self::SIZE
    };
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            blocks: Vec::new(),
            live: 0,
        }
    }
    pub fn insert(&mut self, budget: &'a Budget<'a>, value: T) -> Result<ObjectId, Error> {
        if self.live >= N {
            return Err(Error::Quota);
        }
        let charge = budget.charge(Cost {
            objects: 1,
            ..Cost::default()
        })?;
        let slot = self.blocks.iter().enumerate().find_map(|(i, page)| {
            let block = page.as_ref()?;
            if !core::ptr::eq(budget, block.budget) {
                return None;
            }
            let offset = block.entries.iter().position(Option::is_none)?;
            Some(i * Self::WIDTH + offset)
        });
        let generation = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |g| g.checked_add(1))
            .map_err(|_| Error::Quota)?;
        let payload = core::mem::size_of::<T>() as u64;
        let usage = budget.label(
            Allocation::Object(self.kind),
            payload,
            Self::SIZE as u64 - payload,
        )?;
        let slot = match slot {
            Some(slot) => slot,
            None => {
                let page = budget.charge(Cost {
                    tables: Self::SIZE.div_ceil(4096) as u64,
                    ..Cost::default()
                })?;
                let mut entries = Vec::new();
                let len = Self::WIDTH.min(N);
                entries.try_reserve_exact(len).map_err(|_| Error::Quota)?;
                entries.resize_with(len, || None);
                let block = Block {
                    entries,
                    budget,
                    _page: page,
                };
                let i = self
                    .blocks
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(self.blocks.len());
                if i == self.blocks.len() {
                    self.blocks.try_reserve(1).map_err(|_| Error::Quota)?;
                    self.blocks.push(None);
                }
                self.blocks[i] = Some(block);
                i * Self::WIDTH
            }
        };
        let target = self.at_mut(slot).expect("reserved entry");
        *target = Some(Entry {
            value,
            generation,
            refs: 1,
            pins: 0,
            _charge: charge,
            _usage: usage,
        });
        self.live += 1;
        Ok(ObjectId {
            slot,
            generation,
            kind: self.kind,
        })
    }
    fn at_mut(&mut self, slot: usize) -> Option<&mut Option<Entry<'a, T>>> {
        self.blocks
            .get_mut(slot / Self::WIDTH)?
            .as_mut()?
            .entries
            .get_mut(slot % Self::WIDTH)
    }
    fn remove(&mut self, slot: usize) {
        let page = &mut self.blocks[slot / Self::WIDTH];
        let entries = &mut page.as_mut().expect("live page").entries;
        entries[slot % Self::WIDTH] = None;
        self.live -= 1;
        if entries.iter().all(Option::is_none) {
            *page = None;
        }
        if self.live == 0 {
            self.blocks = Vec::new();
        }
    }
    fn entry(&self, id: ObjectId) -> Result<&Entry<'a, T>, Error> {
        if id.kind != self.kind {
            return Err(Error::Denied);
        }
        self.blocks
            .get(id.slot / Self::WIDTH)
            .and_then(Option::as_ref)
            .and_then(|b| b.entries.get(id.slot % Self::WIDTH))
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
        self.at_mut(id.slot)
            .and_then(Option::as_mut)
            .ok_or(Error::Stale)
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
