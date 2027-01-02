//! Single-producer single-consumer shared-memory transport.
#![no_std]
#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicU64 as Word,
    Ordering::{Relaxed, SeqCst},
};

pub const SLOTS: usize = 64;
pub const MAX: usize = 1500;
pub const STRIDE: usize = 2 + MAX.div_ceil(8);
pub const WORDS: usize = 16 + SLOTS * STRIDE;
const WRITE: usize = 0;
const NEED_SPACE: usize = 1;
const READ: usize = 8;
const NEED_DATA: usize = 9;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    Invalid,
    Full,
    Empty,
    Corrupt,
}
type Result<T> = core::result::Result<T, Fault>;

/// Each endpoint starts from a trusted sequence agreed at setup. Shared
/// indices only constrain private cursors. Never adopt a peer's cursor.
struct Side<'a> {
    mem: &'a [Word],
    cursor: u64,
    observed: u64,
}
impl<'a> Side<'a> {
    fn new(mem: &'a [Word], cursor: u64) -> Result<Self> {
        Ok(Self {
            mem: mem.get(..WORDS).ok_or(Fault::Invalid)?,
            cursor,
            observed: cursor,
        })
    }
    fn row(&self, seq: u64) -> &[Word] {
        let i = 16 + (seq as usize % SLOTS) * STRIDE;
        &self.mem[i..i + STRIDE]
    }
    // SeqCst includes acquire/release and orders the store-load pair on
    // both sides of arm/recheck against publish/test, including on Arm.
    fn available(&mut self, writing: bool) -> Result<usize> {
        let peer = self.mem[if writing { READ } else { WRITE }].load(SeqCst);
        let used = if writing {
            self.cursor.wrapping_sub(peer)
        } else {
            peer.wrapping_sub(self.cursor)
        };
        if used > SLOTS as u64 || peer.wrapping_sub(self.observed) > SLOTS as u64 {
            return Err(Fault::Corrupt);
        }
        self.observed = peer;
        Ok(if writing {
            SLOTS - used as usize
        } else {
            used as usize
        })
    }
    fn arm(&mut self, writing: bool, n: usize) -> Result<bool> {
        if !(1..=SLOTS).contains(&n) {
            return Err(Fault::Invalid);
        }
        let index = if writing { NEED_SPACE } else { NEED_DATA };
        self.mem[index].store(n as u64, SeqCst);
        match self.available(writing) {
            Ok(count) if count < n => Ok(true),
            other => {
                self.mem[index].store(0, SeqCst);
                other.map(|_| false)
            }
        }
    }
    fn commit(&mut self, writing: bool, n: usize) -> bool {
        self.cursor = self.cursor.wrapping_add(n as u64);
        let (index, flag) = if writing {
            (WRITE, NEED_DATA)
        } else {
            (READ, NEED_SPACE)
        };
        self.mem[index].store(self.cursor, SeqCst);
        // The producer can need a whole batch. Observe its published tail
        // after the arm so we never credit a stale occupancy estimate.
        let need = self.mem[flag].load(SeqCst);
        if !(1..=SLOTS as u64).contains(&need) {
            return false;
        }
        if !writing && self.mem[WRITE].load(SeqCst).wrapping_sub(self.cursor) > SLOTS as u64 - need
        {
            return false;
        }
        self.mem[flag]
            .compare_exchange(need, 0, SeqCst, SeqCst)
            .is_ok()
    }
}
pub struct Producer<'a>(Side<'a>);
impl<'a> Producer<'a> {
    pub fn new(mem: &'a [Word], start: u64) -> Result<Self> {
        Side::new(mem, start).map(Self)
    }
    /// True means wait on the credit event until the original deadline.
    pub fn arm(&mut self, needed: usize) -> Result<bool> {
        self.0.arm(true, needed)
    }
    /// Publish the whole batch or none. True requests one event signal.
    pub fn publish(&mut self, packets: &[&[u8]]) -> Result<bool> {
        if !(1..=SLOTS).contains(&packets.len())
            || packets.iter().any(|p| p.is_empty() || p.len() > MAX)
        {
            return Err(Fault::Invalid);
        }
        if self.0.available(true)? < packets.len() {
            return Err(Fault::Full);
        }
        for (i, p) in packets.iter().enumerate() {
            let seq = self.0.cursor.wrapping_add(i as u64);
            let row = self.0.row(seq);
            row[0].store(seq, Relaxed);
            row[1].store(p.len() as u64, Relaxed);
            for (chunk, dst) in p.chunks(8).zip(&row[2..]) {
                let mut bytes = [0; 8];
                bytes[..chunk.len()].copy_from_slice(chunk);
                dst.store(u64::from_le_bytes(bytes), Relaxed);
            }
        }
        Ok(self.0.commit(true, packets.len()))
    }
}
pub struct Packet {
    bytes: [u8; MAX],
    len: usize,
    pub sequence: u64,
    pub notify: bool,
}
impl Packet {
    pub fn payload(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}
pub struct Consumer<'a>(Side<'a>);
impl<'a> Consumer<'a> {
    pub fn new(mem: &'a [Word], start: u64) -> Result<Self> {
        Side::new(mem, start).map(Self)
    }
    /// True means wait on the data event until the original deadline.
    pub fn arm(&mut self) -> Result<bool> {
        self.0.arm(false, 1)
    }
    /// Only a private packet escapes. A hostile peer can supply arbitrary
    /// bytes, but cannot change a validated length or a returned packet.
    pub fn receive(&mut self) -> Result<Packet> {
        if self.0.available(false)? == 0 {
            return Err(Fault::Empty);
        }
        let row = self.0.row(self.0.cursor);
        let sequence = row[0].load(Relaxed);
        let length = row[1].load(Relaxed);
        if sequence != self.0.cursor || !(1..=MAX as u64).contains(&length) {
            return Err(Fault::Corrupt);
        }
        let len = length as usize;
        let mut bytes = [0; MAX];
        for (dst, src) in bytes[..len].chunks_mut(8).zip(&row[2..]) {
            dst.copy_from_slice(&src.load(Relaxed).to_le_bytes()[..dst.len()]);
        }
        Ok(Packet {
            bytes,
            len,
            sequence,
            notify: self.0.commit(false, 1),
        })
    }
}

/// One supervisor-owned slot. Generation checks precede both result
/// delivery and retirement. A slot never wraps or resets on replacement.
pub struct Service<T> {
    generation: u64,
    ceiling: u64,
    active: Option<T>,
    late: u64,
}
impl<T> Service<T> {
    pub const fn new(restarts: u32) -> Self {
        Self {
            generation: 0,
            ceiling: restarts as u64 + 1,
            active: None,
            late: 0,
        }
    }
    pub fn available(&self) -> bool {
        self.active.is_none() && self.generation < self.ceiling
    }
    /// Exclusive access keeps admission reserved until the launcher returns.
    pub fn launch(&mut self, build: impl FnOnce() -> T) -> Option<(u64, T)>
    where
        T: Copy,
    {
        if !self.available() {
            return None;
        }
        let record = build();
        self.admit(record).map(|id| (id, record))
    }
    /// The generation is captured locally when submitting the request.
    pub fn apply(&mut self, generation: u64, commit: impl FnOnce(&T)) -> bool {
        let Some(record) = self.current(generation) else {
            return false;
        };
        commit(record);
        true
    }
    pub fn admit(&mut self, record: T) -> Option<u64> {
        if !self.available() {
            return None;
        }
        self.generation += 1;
        self.active = Some(record);
        Some(self.generation)
    }
    pub fn current(&mut self, id: u64) -> Option<&T> {
        if id != self.generation || self.active.is_none() {
            self.late = self.late.saturating_add(1);
            return None;
        }
        self.active.as_ref()
    }
    pub fn retire(&mut self, id: u64) -> Option<T> {
        self.current(id)?;
        self.active.take()
    }
    pub fn late(&self) -> u64 {
        self.late
    }
}
