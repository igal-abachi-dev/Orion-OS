//! Bounded BSP ready set. Tickets provide FIFO order without allocating on
//! wakeup. Only the kernel maps a caller-local capability to a slot.
use super::CpuQuota;
use crate::mem::{Budget, Charge, Cost};
use quartz_abi::{Error, Rights};
type Result<T> = core::result::Result<T, Error>;
pub const QUANTUM_NS: u64 = 1_000_000;
const MAX_RT_BURST: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum Band {
    Normal,
    Display,
    Audio,
    Input,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready(u128),
    Running(u64),
    Blocked,
    Dying,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Expired,
    Yield,
    Block,
    Exit,
    Handoff,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice {
    pub id: usize,
    pub ns: u64,
    limit: u64,
}
impl Slice {
    pub fn turn(self, timer: Option<u64>) -> Turn {
        Turn(self.limit.min(timer.unwrap_or(u64::MAX)))
    }
}

/// One admission. Setup is charged from pick, but the user quantum starts
/// only once the address space is ready. Never cross the original budget,
/// ancestor refill boundary or an earlier wakeup.
pub struct Turn(u64);
impl Turn {
    pub fn start(self, ready: u64) -> u64 {
        super::deadline(ready, QUANTUM_NS, Some(self.0))
    }
    pub fn limit(&self) -> u64 {
        self.0
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Loan<'a> {
    pub quota: &'a CpuQuota<'a>,
    pub band: Band,
    pub reserve: bool,
    pub transaction: Option<u64>,
}
struct Worker<'a> {
    _charge: Charge<'a>,
    quota: &'a CpuQuota<'a>,
    loan: Option<Loan<'a>>,
    ceiling: Band,
    band: Band,
    weight: u16,
    phase: Phase,
    spent: u64,
}
impl Worker<'_> {
    fn payer(&self) -> &CpuQuota<'_> {
        self.loan.map_or(self.quota, |l| l.quota)
    }
    fn charge(&self, start: u64, end: u64) -> Result<bool> {
        if self.completion_token(start)?.is_some() {
            self.quota.complete(start, end)
        } else {
            self.payer().account(start, end)
        }
    }
    fn completion_token(&self, now: u64) -> Result<Option<u64>> {
        let Some(loan) = self.loan else {
            return Ok(None);
        };
        if loan.reserve || loan.quota.slice(now)? == 0 {
            Ok(loan.transaction)
        } else {
            Ok(None)
        }
    }
    fn priority(&self) -> Band {
        self.loan.map_or(self.band, |l| l.band)
    }
}
pub struct Scheduler<'a, const N: usize> {
    runnable: usize,
    workers: [Option<Worker<'a>>; N],
    running: Option<usize>,
    ticket: u128,
    burst: u8,
    through: u64,
    late: u64,
}
impl<const N: usize> Default for Scheduler<'_, N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<'a, const N: usize> Scheduler<'a, N> {
    pub const fn new() -> Self {
        Self {
            workers: [const { None }; N],
            runnable: 0,
            running: None,
            ticket: 0,
            burst: 0,
            through: 0,
            late: 0,
        }
    }
    fn get(&self, id: usize) -> Result<&Worker<'a>> {
        self.workers
            .get(id)
            .and_then(Option::as_ref)
            .ok_or(Error::Stale)
    }
    fn get_mut(&mut self, id: usize) -> Result<&mut Worker<'a>> {
        self.workers
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or(Error::Stale)
    }
    fn next(&self) -> Result<u128> {
        self.ticket.checked_add(1).ok_or(Error::Quota)
    }
    /// The caller supplies the policy ceiling from admission, never user data.
    pub fn admit(
        &mut self,
        id: usize,
        bank: &'a Budget<'a>,
        quota: &'a CpuQuota<'a>,
        ceiling: Band,
    ) -> Result<()> {
        if self.workers.get(id).ok_or(Error::Invalid)?.is_some() {
            return Err(Error::Busy);
        }
        if ceiling != Band::Normal && !quota.realtime_cap() {
            return Err(Error::Quota);
        }
        let ticket = self.next()?;
        let charge = bank.charge(Cost {
            threads: 1,
            ..Cost::default()
        })?;
        self.workers[id] = Some(Worker {
            _charge: charge,
            quota,
            loan: None,
            ceiling,
            band: ceiling,
            weight: 100,
            phase: Phase::Ready(ticket),
            spent: 0,
        });
        self.runnable += 1;
        self.ticket = ticket;
        Ok(())
    }
    /// Priority policy v1. Weight is a future fair-share hint. BSP affinity only.
    pub fn configure(&mut self, id: usize, rights: Rights, record: [u64; 5]) -> Result<()> {
        rights.require(Rights::MANAGE)?;
        let [1, 40, priority, weight @ 1..=256, 1] = record else {
            return Err(Error::Invalid);
        };
        let band = match priority {
            0 => Band::Normal,
            1 => Band::Display,
            2 => Band::Audio,
            3 => Band::Input,
            _ => return Err(Error::Invalid),
        };
        let next = self.next()?;
        let w = self.get_mut(id)?;
        if w.phase == Phase::Dying {
            return Err(Error::Stale);
        }
        if band > w.ceiling {
            return Err(Error::Denied);
        }
        if w.band != band && matches!(w.phase, Phase::Ready(_)) {
            w.phase = Phase::Ready(next);
        }
        w.band = band;
        w.weight = weight as u16;
        self.ticket = next;
        Ok(())
    }
    #[cfg(feature = "lab")]
    pub(crate) fn boosted(&self, id: usize) -> Result<bool> {
        let w = self.get(id)?;
        Ok(w.priority() > w.band && w.loan.is_some_and(|loan| !loan.reserve))
    }
    pub(crate) fn base(&self, id: usize) -> Result<(Band, &'a CpuQuota<'a>)> {
        let w = self.get(id)?;
        Ok((w.band, w.quota))
    }
    pub(crate) fn funding(&mut self, id: usize, loan: Option<Loan<'a>>) -> Result<()> {
        self.get_mut(id)?.loan = loan;
        Ok(())
    }
    pub(crate) fn completion_token(&self, id: usize, now: u64) -> Result<Option<u64>> {
        self.get(id)?.completion_token(now)
    }
    pub fn pick(&mut self, now: u64) -> Result<Option<Slice>> {
        self.select(now, None).map(|p| p.0)
    }
    /// Only the single eligible ready slot can bypass ordering. An IPC
    /// hint cannot override priority, FIFO, burst limits or exhaustion.
    pub(crate) fn select(
        &mut self,
        now: u64,
        hint: Option<(usize, Option<u64>)>,
    ) -> Result<(Option<Slice>, bool)> {
        if self.running.is_some() {
            return Err(Error::Busy);
        }
        if now < self.through {
            return Err(Error::Invalid);
        }
        let mut best = None;
        let mut order = None;
        let only = hint.and_then(|(id, key)| {
            let w = self.get(id).ok()?;
            (self.runnable == 1
                && matches!(w.phase, Phase::Ready(_))
                && match (key, w.loan) {
                    (None, None) => true,
                    (Some(k), Some(l)) => !l.reserve && l.transaction == Some(k),
                    _ => false,
                })
            .then_some(id)
        });
        for id in only.map_or(0..N, |id| id..id + 1) {
            let slot = &self.workers[id];
            let Some(w) = slot else { continue };
            let Phase::Ready(ticket) = w.phase else {
                continue;
            };
            let allowance = if w.loan.is_some_and(|l| l.reserve) {
                w.quota.completion_slice(now)?
            } else {
                w.payer().slice(now)?
            };
            let ns = allowance.min(QUANTUM_NS);
            if ns == 0 {
                continue;
            }
            // Even a series of short high-priority yields cannot starve ordinary work.
            let key = (
                self.burst >= MAX_RT_BURST && w.priority() == Band::Normal,
                w.priority(),
                core::cmp::Reverse(ticket),
            );
            if order.is_none_or(|k| key > k) {
                best = Some(Slice {
                    id,
                    ns,
                    limit: now.saturating_add(allowance),
                });
                order = Some(key);
            }
        }
        if let Some(slice) = best {
            let w = self.get_mut(slice.id)?;
            w.phase = Phase::Running(now);
            self.burst = if w.priority() == Band::Normal {
                0
            } else {
                self.burst.saturating_add(1)
            };
            self.running = Some(slice.id);
            self.runnable -= 1;
        }
        self.through = now;
        Ok((best, only.is_some() && best.is_some()))
    }
    pub fn next_ready(&self, now: u64) -> Result<Option<u64>> {
        if now < self.through {
            return Err(Error::Invalid);
        }
        let mut wake = None;
        for w in self
            .workers
            .iter()
            .flatten()
            .filter(|w| matches!(w.phase, Phase::Ready(_)))
        {
            let at = w.payer().ready_at(now)?;
            wake = Some(wake.map_or(at, |old: u64| old.min(at)));
        }
        Ok(wake)
    }
    /// Debit a serialized service interval before returning to selection.
    /// The dispatcher binds deferred work to its original payer even if
    /// that worker is already parked. Never charge an idle interval.
    pub fn service(&mut self, id: usize, start: u64, end: u64) -> Result<()> {
        self.debit(id, start, end, false)
    }
    pub(crate) fn served(&mut self, id: usize, end: u64) -> Result<()> {
        self.debit(id, self.through, end, true)
    }
    fn debit(&mut self, id: usize, start: u64, end: u64, active: bool) -> Result<()> {
        if self.running.is_some() {
            return Err(Error::Busy);
        }
        if start < self.through {
            return Err(Error::Invalid);
        }
        let w = self.get_mut(id)?;
        let late = if active {
            w.charge(start, end)?
        } else {
            w.quota.account(start, end)?
        };
        w.spent = w.spent.saturating_add(end - start);
        if late {
            self.late = self.late.saturating_add(1);
        }
        self.through = end;
        Ok(())
    }
    /// Last serialized CPU boundary, including the return from a trap.
    pub fn boundary(&self) -> u64 {
        self.through
    }
    /// Accounting is committed before publishing any new eligibility.
    pub fn finish(&mut self, now: u64, why: Switch) -> Result<()> {
        let id = self.running.ok_or(Error::Invalid)?;
        let ticket = self.next()?;
        let w = self.get_mut(id)?;
        let Phase::Running(start) = w.phase else {
            return Err(Error::Invalid);
        };
        let late = w.charge(start, now)?;
        w.spent = w.spent.saturating_add(now - start);
        w.phase = match why {
            Switch::Block => Phase::Blocked,
            Switch::Exit => Phase::Dying,
            Switch::Expired | Switch::Yield | Switch::Handoff => Phase::Ready(ticket),
        };
        if late {
            self.late = self.late.saturating_add(1);
        }
        self.ticket = ticket;
        self.running = None;
        if matches!(why, Switch::Expired | Switch::Yield | Switch::Handoff) {
            self.runnable += 1;
        }
        self.through = now;
        Ok(())
    }
    pub fn park(&mut self, id: usize) -> Result<()> {
        let w = self.get_mut(id)?;
        if !matches!(w.phase, Phase::Ready(_)) {
            return Err(Error::Busy);
        }
        w.phase = Phase::Blocked;
        self.runnable -= 1;
        Ok(())
    }
    pub fn wake(&mut self, id: usize) -> Result<()> {
        let ticket = self.next()?;
        let w = self.get_mut(id)?;
        match w.phase {
            Phase::Blocked => w.phase = Phase::Ready(ticket),
            Phase::Dying => return Err(Error::Stale),
            _ => return Err(Error::Busy),
        }
        self.runnable += 1;
        self.ticket = ticket;
        Ok(())
    }
    pub(crate) fn running(&self) -> bool {
        self.running.is_some()
    }
    pub fn stop(&mut self, id: usize) -> Result<()> {
        let w = self.get_mut(id)?;
        if matches!(w.phase, Phase::Running(_)) {
            return Err(Error::Busy);
        }
        let ready = matches!(w.phase, Phase::Ready(_));
        w.phase = Phase::Dying;
        if ready {
            self.runnable -= 1;
        }
        Ok(())
    }
    pub(crate) fn reap(&mut self, id: usize) -> Result<()> {
        if !matches!(self.get(id)?.phase, Phase::Dying) {
            return Err(Error::Busy);
        }
        self.workers[id] = None;
        Ok(())
    }
    #[cfg(feature = "lab")]
    pub(crate) fn state(&self, id: usize) -> Result<&'static str> {
        Ok(match self.get(id)?.phase {
            Phase::Ready(_) => "ready",
            Phase::Blocked => "blocked",
            Phase::Running(_) => "running",
            Phase::Dying => "dying",
        })
    }
    pub fn spent(&self, id: usize) -> Result<u64> {
        Ok(self.get(id)?.spent)
    }
    pub fn overruns(&self) -> u64 {
        self.late
    }
}
pub fn yield_request(args: [u64; 6]) -> Result<()> {
    if args == [0; 6] {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}
/// Checked-build interrupt top-half threshold, in monotonic nanoseconds.
pub fn irq_overrun(start: u64, end: u64) -> bool {
    end.checked_sub(start).is_none_or(|ns| ns > 100_000)
}
