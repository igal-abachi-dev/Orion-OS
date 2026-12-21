use super::Budget;
use core::cell::Cell;
use quartz_abi::{Error, Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allocation {
    Object(Kind),
    Handle,
    Mapping,
    Table,
    Data,
}
pub(super) const KINDS: usize = Kind::CodeFactory as usize + 5;
impl Allocation {
    fn index(self) -> usize {
        match self {
            Self::Object(k) => k as usize,
            Self::Handle => KINDS - 4,
            Self::Mapping => KINDS - 3,
            Self::Table => KINDS - 2,
            Self::Data => KINDS - 1,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub live: u64,
    pub peak_live: u64,
    pub payload_bytes: u64,
    pub overhead_bytes: u64,
    pub peak_bytes: u64,
}
impl Usage {
    fn add(self, payload: u64, overhead: u64) -> Result<Self, Error> {
        let live = self.live.checked_add(1).ok_or(Error::Quota)?;
        let payload_bytes = self
            .payload_bytes
            .checked_add(payload)
            .ok_or(Error::Quota)?;
        let overhead_bytes = self
            .overhead_bytes
            .checked_add(overhead)
            .ok_or(Error::Quota)?;
        payload_bytes
            .checked_add(overhead_bytes)
            .ok_or(Error::Quota)?;
        Ok(Self {
            live,
            peak_live: self.peak_live,
            payload_bytes,
            overhead_bytes,
            peak_bytes: self.peak_bytes,
        })
    }
    fn remove(mut self, payload: u64, overhead: u64) -> Self {
        self.live -= 1;
        self.payload_bytes -= payload;
        self.overhead_bytes -= overhead;
        self
    }
}
pub(crate) struct Label<'a> {
    usage: &'a Cell<Usage>,
    payload: u64,
    overhead: u64,
}
impl Label<'_> {
    /// A reservation only contributes to the peak after publication.
    pub(crate) fn publish(&self) {
        let mut u = self.usage.get();
        u.peak_live = u.peak_live.max(u.live);
        u.peak_bytes = u.peak_bytes.max(u.payload_bytes + u.overhead_bytes);
        self.usage.set(u);
    }
}
impl Drop for Label<'_> {
    fn drop(&mut self) {
        self.usage
            .set(self.usage.get().remove(self.payload, self.overhead));
    }
}
impl Budget<'_> {
    pub fn usage(&self, kind: Allocation) -> Usage {
        self.stats[kind.index()].get()
    }
    pub(crate) fn label(
        &self,
        kind: Allocation,
        payload: u64,
        overhead: u64,
    ) -> Result<Label<'_>, Error> {
        let usage = &self.stats[kind.index()];
        usage.set(usage.get().add(payload, overhead)?);
        Ok(Label {
            usage,
            payload,
            overhead,
        })
    }
    pub(super) fn release_table(&self) {
        let usage = &self.stats[Allocation::Table.index()];
        usage.set(usage.get().remove(4096, 0));
    }
}
