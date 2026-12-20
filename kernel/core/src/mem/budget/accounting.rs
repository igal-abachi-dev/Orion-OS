use super::Budget;
use super::Cost;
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
        let total = payload_bytes
            .checked_add(overhead_bytes)
            .ok_or(Error::Quota)?;
        Ok(Self {
            live,
            peak_live: self.peak_live.max(live),
            payload_bytes,
            overhead_bytes,
            peak_bytes: self.peak_bytes.max(total),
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
impl Drop for Label<'_> {
    fn drop(&mut self) {
        self.usage
            .set(self.usage.get().remove(self.payload, self.overhead));
    }
}
impl Budget<'_> {
    /// Charge each crossed metadata page once, regardless of removal order.
    pub(crate) fn mapping(&self, bytes: u64) -> Result<MappingCharge<'_>, Error> {
        let before = self.usage(Allocation::Mapping).payload_bytes;
        let after = before.checked_add(bytes).ok_or(Error::Quota)?;
        let usage = self.label(Allocation::Mapping, bytes, 0)?;
        self.debit(Cost {
            tables: after.div_ceil(4096) - before.div_ceil(4096),
            ..Cost::default()
        })?;
        Ok(MappingCharge {
            budget: self,
            usage,
        })
    }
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

pub(crate) struct MappingCharge<'a> {
    budget: &'a Budget<'a>,
    usage: Label<'a>,
}
impl Drop for MappingCharge<'_> {
    fn drop(&mut self) {
        let used = self.usage.usage.get().payload_bytes;
        self.budget.refund(Cost {
            tables: used.div_ceil(4096) - (used - self.usage.payload).div_ceil(4096),
            ..Cost::default()
        });
    }
}
