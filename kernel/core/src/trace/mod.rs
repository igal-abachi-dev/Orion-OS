//! One exclusive writer per CPU under the dispatcher lock. No pointers,
//! syscall arguments, return words or caller-supplied labels enter this API.
//! Detailed records exist only in host tests and explicit lab builds.
use quartz_abi::{Error, Syscall};

#[cfg(any(test, feature = "lab"))]
mod record;
#[cfg(test)]
mod tests;
#[cfg(any(test, feature = "lab"))]
pub use record::Record;

/// Local correlation ID. Not a handle, address or object-table index.
/// Zero means attribution unavailable after ID exhaustion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subject(u64);

// Dense indices for v0 plus extensions and a single unknown bucket.
fn bucket(op: Option<Syscall>) -> usize {
    match op {
        Some(Syscall::VmoSeal) => 32,
        Some(tag) if (tag as u64) < 32 => tag as usize,
        Some(Syscall::ProcCreateEmpty) => 33,
        Some(Syscall::ProcLoad) => 34,
        Some(Syscall::ThreadYield) => 35,
        Some(Syscall::WaitMany) => 36,
        Some(Syscall::WaitSetCreate) => 37,
        Some(Syscall::WaitSetControl) => 38,
        Some(Syscall::IpcReplyRecv) => 39,
        Some(Syscall::ObjectQuery) => 41,
        _ => 40,
    }
}

fn reason_index(reason: Error) -> usize {
    match reason {
        Error::Denied => 0,
        Error::Stale => 1,
        Error::Invalid => 2,
        Error::Busy => 3,
        Error::Quota => 4,
        Error::Timeout => 5,
        Error::Cancelled => 6,
        Error::PeerGone => 7,
        Error::Unsupported => 8,
        Error::NotReady => 9,
    }
}
pub struct Diagnostics<const N: usize> {
    counts: [[u32; 10]; 42],
    next: u64,
    #[cfg(any(test, feature = "lab"))]
    build: u64,
    #[cfg(any(test, feature = "lab"))]
    cpu: u16,
    #[cfg(any(test, feature = "lab"))]
    buffer: [[u8; 32]; N],
    #[cfg(any(test, feature = "lab"))]
    denials: [[u8; 32]; 42],
    #[cfg(any(test, feature = "lab"))]
    written: usize,
    #[cfg(any(test, feature = "lab"))]
    oldest: usize,
    #[cfg(any(test, feature = "lab"))]
    dropped: u64,
}
impl<const N: usize> Diagnostics<N> {
    pub const fn new(_build: u64, _cpu: u16) -> Self {
        Self {
            counts: [[0; 10]; 42],
            next: 1,
            #[cfg(any(test, feature = "lab"))]
            build: _build,
            #[cfg(any(test, feature = "lab"))]
            cpu: _cpu,
            #[cfg(any(test, feature = "lab"))]
            buffer: [[0; 32]; N],
            #[cfg(any(test, feature = "lab"))]
            denials: [[0; 32]; 42],
            #[cfg(any(test, feature = "lab"))]
            written: 0,
            #[cfg(any(test, feature = "lab"))]
            oldest: 0,
            #[cfg(any(test, feature = "lab"))]
            dropped: 0,
        }
    }
    pub fn subject(&mut self) -> Subject {
        let id = self.next;
        if id != 0 {
            self.next = id.checked_add(1).unwrap_or(0);
        }
        Subject(id)
    }
    pub fn count(&self, op: Option<Syscall>, reason: Error) -> u32 {
        self.counts[bucket(op)][reason_index(reason)]
    }
    pub fn failure(&mut self, _subject: Subject, raw_op: u64, reason: Error, _tick: u64) {
        let op = Syscall::try_from(raw_op).ok();
        let c = &mut self.counts[bucket(op)][reason_index(reason)];
        *c = c.saturating_add(1);
        #[cfg(any(test, feature = "lab"))]
        self.push(Record {
            build: self.build,
            cpu: self.cpu,
            tick: _tick,
            subject: _subject,
            operation: op,
            reason,
        });
    }
}

#[cfg(any(test, feature = "lab"))]
impl<const N: usize> Diagnostics<N> {
    fn push(&mut self, r: Record) {
        if N != 0 && r.reason == Error::Denied {
            self.denials[bucket(r.operation)] = r.encode();
        }
        if self.written == N {
            self.dropped = self.dropped.saturating_add(1);
            if N == 0 {
                return;
            }
            self.buffer[self.oldest] = r.encode();
            self.oldest = (self.oldest + 1) % N;
        } else {
            self.buffer[self.written] = r.encode();
            self.written += 1;
        }
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    /// Unrelated polling may wrap the chronological ring. Retain one
    /// bounded sample per operation in checked builds only.
    pub fn latest_denial(&self, op: Syscall) -> Option<[u8; 32]> {
        let raw = self.denials[bucket(Some(op))];
        (Record::decode(&raw)?.operation == Some(op)).then_some(raw)
    }
    pub fn records(&self) -> impl Iterator<Item = [u8; 32]> + '_ {
        self.buffer[self.oldest..]
            .iter()
            .chain(&self.buffer[..self.oldest])
            .take(self.written)
            .copied()
    }
}
