//! Fixed windows aligned to monotonic boot time. The scheduler supplies
//! half-open execution intervals. Idle and blocked time are never charged.
//! Late delivery is accounted against every level, even on an overrun.
use core::cell::Cell;
use quartz_abi::Error;

#[derive(Default, Clone, Copy)]
struct Usage {
    through: u64,
    used: u64,
}

/// An admitted budget owns this context for its lifetime. Its descendants
/// share the parent's consumption. Closing a handle cannot reverse a debit.
pub struct CpuQuota<'a> {
    limit: u64,
    period: u64,
    state: Cell<Usage>,
    completion: Cell<Usage>,
    reserved: u64,
    parent: Option<&'a CpuQuota<'a>>,
    depth: u8,
}
impl CpuQuota<'static> {
    pub fn new(limit: u64, period: u64) -> Result<Self, Error> {
        if limit == 0 || limit > period {
            return Err(Error::Invalid);
        }
        Ok(Self {
            limit,
            period,
            state: Cell::default(),
            completion: Cell::default(),
            reserved: 0,
            parent: None,
            depth: 0,
        })
    }
}
impl CpuQuota<'_> {
    pub fn child(&self, limit: u64, period: u64) -> Result<CpuQuota<'_>, Error> {
        let mut child = CpuQuota::new(limit, period)?;
        if self.depth >= 16
            || u128::from(limit) * u128::from(self.period)
                > u128::from(self.limit) * u128::from(period)
        {
            return Err(Error::Quota);
        }
        child.parent = Some(self);
        child.depth = self.depth + 1;
        Ok(child)
    }
    fn lineage(&self) -> impl Iterator<Item = &Self> {
        core::iter::successors(Some(self), |q| q.parent)
    }
    fn left(&self, now: u64) -> Result<u64, Error> {
        let last = self.state.get();
        if now < last.through {
            return Err(Error::Invalid);
        }
        Ok(if last.through / self.period == now / self.period {
            self.limit - last.used
        } else {
            self.limit
        })
    }
    /// Maximum safe uninterrupted dispatch, including the next boundary.
    pub fn slice(&self, now: u64) -> Result<u64, Error> {
        self.lineage().try_fold(u64::MAX - now, |cap, q| {
            Ok(cap.min(q.left(now)?).min(q.period - now % q.period))
        })
    }
    /// Partition the admitted budget before publishing it. The reserve
    /// belongs to this server, shares its period and all ancestor limits,
    /// and cannot be included in an ordinary loan.
    pub fn with_completion(mut self, ns: u64) -> Result<Self, Error> {
        if ns == 0
            || ns >= self.limit
            || ns > self.period / 8
            || self.reserved != 0
            || self.state.get().through != 0
        {
            return Err(Error::Invalid);
        }
        self.limit -= ns;
        self.reserved = ns;
        Ok(self)
    }
    fn completion_budget(&self) -> CpuQuota<'_> {
        CpuQuota {
            limit: self.reserved,
            period: self.period,
            state: self.completion.clone(),
            parent: self.parent,
            depth: self.depth,
            reserved: 0,
            completion: Cell::default(),
        }
    }
    pub fn completion_slice(&self, now: u64) -> Result<u64, Error> {
        self.completion_budget().slice(now)
    }
    pub(super) fn complete(&self, start: u64, end: u64) -> Result<bool, Error> {
        let budget = self.completion_budget();
        let late = budget.account(start, end)?;
        self.completion.set(budget.state.get());
        Ok(late)
    }
    /// An exhausted ancestor can delay the entire subtree. A returned
    /// deadline is a hint. Recheck on wake in case a sibling ran.
    pub fn ready_at(&self, now: u64) -> Result<u64, Error> {
        let mut time = now;
        for q in self.lineage() {
            if q.left(now)? == 0 {
                let refill = now
                    .checked_add(q.period - now % q.period)
                    .ok_or(Error::Quota)?;
                time = time.max(refill);
            }
        }
        if time == u64::MAX {
            return Err(Error::Quota);
        }
        Ok(time)
    }
    /// Returns true when any quota was exceeded. Validate every clock
    /// before mutating. At most two partial windows require calculation,
    /// regardless of time elapsed. No per-tick or per-window loops.
    pub fn account(&self, start: u64, end: u64) -> Result<bool, Error> {
        let elapsed = end.checked_sub(start).ok_or(Error::Invalid)?;
        let mut over = false;
        let mut levels = [Usage::default(); 17];
        for (q, out) in self.lineage().zip(&mut levels) {
            let left = q.left(start)?;
            let first = q.period - start % q.period;
            over |= elapsed.min(first) > left;
            let used = if elapsed < first {
                q.limit - left.saturating_sub(elapsed)
            } else {
                let after = elapsed - first;
                let tail = after % q.period;
                over |= (after >= q.period && q.limit < q.period) || tail > q.limit;
                tail.min(q.limit)
            };
            *out = Usage { through: end, used };
        }
        for (q, next) in self.lineage().zip(levels) {
            q.state.set(next)
        }
        Ok(over)
    }
}

impl CpuQuota<'_> {
    pub(super) fn realtime_cap(&self) -> bool {
        self.limit + self.reserved <= self.period / 4
    }
}

#[test]
fn ipc_b4_reserved_service_obeys_parent_and_refill() {
    let parent = CpuQuota::new(40, 100).unwrap();
    let server = parent.child(30, 100).unwrap().with_completion(5).unwrap();
    assert_eq!(server.slice(0), Ok(25));
    assert_eq!(server.account(0, 25), Ok(false));
    assert_eq!(server.completion_slice(25), Ok(5));
    assert_eq!(server.complete(25, 29), Ok(false));
    assert_eq!(parent.slice(29), Ok(11));
    assert_eq!(server.completion_slice(29), Ok(1));
    assert_eq!(server.slice(29), Ok(0));
    assert_eq!(server.complete(29, 31), Ok(true));
    assert_eq!(server.completion_slice(31), Ok(0));
    assert_eq!(parent.slice(31), Ok(9));
    assert_eq!(server.completion_slice(100), Ok(5));
    assert_eq!(parent.account(100, 140), Ok(false));
    assert_eq!(server.completion_slice(140), Ok(0));
}
