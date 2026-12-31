//! Lab-only alternating reference and single-ready handoff comparison.
use super::*;
#[derive(Clone, Copy)]
struct Batch {
    samples: [u64; 64],
    saturated: u64,
    switches: u64,
    direct: u64,
    idle: u64,
    first_cpu: u64,
    last_cpu: u64,
    first_enter: u64,
    last_enter: u64,
    last: Option<usize>,
}
impl Batch {
    const EMPTY: Self = Self {
        samples: [0; 64],
        saturated: 0,
        switches: 0,
        direct: 0,
        idle: 0,
        first_cpu: 0,
        last_cpu: 0,
        first_enter: 0,
        last_enter: 0,
        last: None,
    };
}
pub(crate) struct Bench {
    batches: [Batch; 2],
    index: usize,
    invalid: bool,
}
impl Default for Bench {
    fn default() -> Self {
        Self {
            batches: [Batch::EMPTY; 2],
            index: 0,
            invalid: false,
        }
    }
}
impl Bench {
    pub(crate) fn fast(&self) -> bool {
        (self.index > 136) ^ (handoff::fault() == 49)
    }
    fn active(&mut self) -> Option<&mut Batch> {
        let i = self.index.checked_sub(1)?;
        if i % 136 < 8 {
            return None;
        }
        self.batches.get_mut(i / 136)
    }
    pub(crate) fn selected(&mut self, owner: usize, direct: bool, cpu: u64) {
        // Take the last client selection preceding the first timed call.
        if self.index % 136 == 8 && owner == 1 {
            let b = &mut self.batches[self.index / 136];
            b.first_cpu = cpu;
            b.first_enter = ring::counters().0;
            b.last = Some(owner);
        }
        if let Some(b) = self.active() {
            let transitions = ring::counters().0;
            b.last_enter = transitions;
            b.last_cpu = cpu;
            if b.last.replace(owner).is_some_and(|p| p != owner) {
                b.switches += 1;
            }
            b.direct += u64::from(direct);
        }
    }
    pub(crate) fn idle(&mut self) {
        if let Some(b) = self.active() {
            b.idle += 1;
        }
    }
    pub(crate) fn record(&mut self, word: u64, delta: u64) {
        if word != 0xb500 + self.index as u64 || self.index > 272 {
            self.invalid = true;
            return;
        }
        if self.index > 0 {
            let i = self.index - 1;
            let b = &mut self.batches[i / 136];
            match i % 136 {
                n @ 8..=71 => b.samples[n - 8] = delta,
                135 => b.saturated = delta,
                _ => {}
            }
        }
        self.index += 1;
    }
    pub(crate) fn report(&self) -> Checked<()> {
        if self.invalid || self.index != 273 {
            return Err(Error::Invalid);
        }
        for (i, mut b) in self.batches.into_iter().enumerate() {
            let fast = (i == 1) ^ (handoff::fault() == 49);
            b.samples.sort_unstable();
            let pairs = b
                .last_enter
                .checked_sub(b.first_enter)
                .ok_or(Error::Invalid)?;
            let cpu = b.last_cpu.checked_sub(b.first_cpu).ok_or(Error::Invalid)? / 128;
            if (b.direct != 0) != fast
                || b.samples[0] == 0
                || b.saturated == 0
                || b.switches != 256
                || pairs < 385
                || cpu == 0
            {
                return Err(Error::Invalid);
            }
            let mask = ring::counters().1;
            let ibpb = if mask & 1 == 0 { 0 } else { pairs * 2 };
            serial::line(format_args!(
                "[QZ:HANDOFF] fast={} p50={} p95={} p99={} batch64={} cpu={} switches={} direct={} idle={} pairs={} ibpb={} mask={}",
                u8::from(fast),
                b.samples[31],
                b.samples[60],
                b.samples[63],
                b.saturated,
                cpu,
                b.switches,
                b.direct,
                b.idle,
                pairs,
                ibpb,
                mask
            ));
        }
        Ok(())
    }
}
