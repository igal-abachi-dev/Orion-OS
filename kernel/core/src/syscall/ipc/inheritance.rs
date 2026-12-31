//! A thread can block on one outgoing call. Resolve edges under the same
//! exclusive access as delivery. Never donate to a guessed recipient.
use super::*;
use crate::sched::{Band, Loan};

const DEPTH: usize = 4;

/// A pending call has a definite target only with one receiving process
/// and one started thread. Ambiguous endpoints wait for actual delivery.
pub(super) fn receiver<T, const N: usize>(
    ep: &Endpoint,
    tasks: &Registry<'_, T, N>,
) -> Option<ObjectId> {
    if ep.readers == 0 {
        return None;
    }
    let owner = ep
        .owners
        .iter()
        .position(|&count| u64::from(count) == ep.readers)?;
    tasks.sole(owner)
}

fn connect<T: Copy + Eq>(edges: &[(T, T)], from: T, to: T) -> Checked<()> {
    // Each thread can have one outgoing call, but several callers may
    // converge. Bound both the new suffix and every joining prefix.
    let mut tail = to;
    let mut depth = 1;
    loop {
        if tail == from {
            return Err(Error::Busy);
        }
        if depth > DEPTH {
            return Err(Error::Quota);
        }
        let Some(next) = edges.iter().find(|e| e.0 == tail) else {
            break;
        };
        tail = next.1;
        depth += 1;
    }
    for &(start, _) in edges {
        let mut cursor = start;
        for length in 1..=DEPTH {
            let Some(next) = edges.iter().find(|e| e.0 == cursor) else {
                break;
            };
            cursor = next.1;
            if cursor == from && depth + length > DEPTH {
                return Err(Error::Quota);
            }
        }
    }
    Ok(())
}

fn target<T, const N: usize>(
    bank: &events::Signals<'_>,
    tasks: &Registry<'_, T, N>,
    w: &Wait<'_>,
) -> Checked<Option<ObjectId>> {
    if let Some(s) = &w.server {
        return Ok(Some(s.thread));
    }
    Ok(receiver(bank.endpoints.get(w.ep, Kind::Endpoint)?, tasks))
}

pub(super) fn check<H: Platform, T, const N: usize>(
    caps: &mut Caps<'_, H>,
    tasks: &Registry<'_, T, N>,
    from: ObjectId,
    to: Option<ObjectId>,
) -> Checked<()> {
    let Some(to) = to else { return Ok(()) };
    let store = caps.store_mut();
    let mut edges = [(from, to); 32];
    let mut n = 0;
    for w in store
        .queue
        .rows
        .iter()
        .flatten()
        .filter(|w| w.call && w.error.is_none())
    {
        if let Some(t) = target(&store.signals, tasks, w)? {
            edges[n] = (w.actor.thread, t);
            n += 1;
        }
    }
    connect(&edges[..n], from, to)
}

/// Rebuild in serial order. A receiver closing a handle or losing a
/// sibling can make an earlier ambiguous dependency definite.
fn validate<T, const N: usize>(
    q: &mut Queue<'_>,
    bank: &events::Signals<'_>,
    tasks: &Registry<'_, T, N>,
) -> Checked<bool> {
    let mut rows = [(0u64, 0usize); 32];
    let mut count = 0;
    for (i, w) in q.rows.iter().enumerate() {
        if let Some(w) = w
            && w.call
        {
            rows[count] = (w.key, i);
            count += 1;
        }
    }
    if count == 0 {
        return Ok(true);
    }
    rows[..count].sort_unstable();
    let seed = q.rows[rows[0].1].as_ref().ok_or(Error::Stale)?.actor.thread;
    let mut edges = [(seed, seed); 32];
    let mut n = 0;
    for &(_, i) in &rows[..count] {
        let w = q.rows[i].as_mut().ok_or(Error::Stale)?;
        if let Some(t) = target(bank, tasks, w)? {
            if let Err(e) = connect(&edges[..n], w.actor.thread, t) {
                w.error = Some(e);
                q.dirty = true;
                return Ok(false);
            }
            edges[n] = (w.actor.thread, t);
            n += 1;
        }
    }
    Ok(true)
}
#[derive(Clone, Copy)]
struct Offer<'a> {
    target: ObjectId,
    row: usize,
    key: u64,
    loan: Loan<'a>,
}
impl Offer<'_> {
    fn rank(&self) -> (bool, Band, core::cmp::Reverse<u64>) {
        (
            self.loan.transaction.is_some(),
            self.loan.band,
            core::cmp::Reverse(self.key),
        )
    }
}

/// Run after draining cancellations and before every pick. Rebuilding
/// avoids stale edge caches across revocation, thread and slot reuse.
/// False requests another drain before dispatching anyone.
pub fn prepare<'a, H: Platform, T, const N: usize>(
    caps: &mut Caps<'a, H>,
    tasks: &mut Registry<'a, T, N>,
    now: u64,
) -> Checked<bool> {
    tasks.clear_funding()?;
    let store = caps.store_mut();
    let q = &mut store.queue;
    if q.rows
        .iter()
        .flatten()
        .any(|w| w.error.is_some() || (w.until != u64::MAX && w.until <= now))
        || !validate(q, &store.signals, tasks)?
    {
        return Ok(false);
    }
    let mut offers: [Option<Offer<'a>>; 32] = [None; 32];
    let mut count = 0;
    for (i, row) in q.rows.iter().enumerate() {
        let Some(w) = row else {
            continue;
        };
        if !w.call {
            continue;
        }
        let from = w.actor.thread;
        if q.rows
            .iter()
            .flatten()
            .any(|v| v.server.as_ref().is_some_and(|s| s.thread == from))
        {
            continue;
        }
        let (band, donor) = tasks.base(from)?;
        let mut leaf = i;
        let Some(mut recipient) = target(&store.signals, tasks, w)? else {
            continue;
        };
        for _ in 1..DEPTH {
            // Never cross an unaccepted edge. The recipient may be
            // blocked on an entirely unrelated transaction.
            if q.rows[leaf]
                .as_ref()
                .is_none_or(|last| last.server.is_none())
            {
                break;
            }
            let Some((j, child)) = q.rows.iter().enumerate().find_map(|(j, r)| {
                let v = r.as_ref()?;
                (v.call && v.actor.thread == recipient).then_some((j, v))
            }) else {
                break;
            };
            let Some(next) = target(&store.signals, tasks, child)? else {
                break;
            };
            leaf = j;
            recipient = next;
        }
        let target = recipient;
        let reserve = donor.slice(now)? == 0;
        let last = q.rows[leaf].as_ref().ok_or(Error::Stale)?;
        let transaction = last.server.as_ref().map(|_| last.key);
        if transaction.is_none() && (reserve || band <= tasks.base(target)?.0) {
            continue;
        }
        let quota = if reserve {
            tasks.base(target)?.1
        } else {
            donor
        };
        let proposed = Offer {
            target,
            row: leaf,
            key: w.key,
            loan: Loan {
                band,
                quota,
                reserve,
                transaction,
            },
        };
        let j = offers[..count]
            .iter()
            .position(|o| o.is_some_and(|v| v.target == target))
            .unwrap_or(count);
        if j == count {
            count += 1;
        }
        if offers[j].is_none_or(|old| proposed.rank() > old.rank()) {
            offers[j] = Some(proposed)
        }
    }
    let mut ready = true;
    for offer in offers.into_iter().flatten() {
        if offer.loan.reserve && offer.loan.quota.completion_slice(now)? == 0 {
            q.rows[offer.row].as_mut().ok_or(Error::Stale)?.error = Some(Error::Quota);
            q.dirty = true;
            ready = false;
        } else {
            tasks.fund(offer.target, offer.loan)?;
        }
    }
    Ok(ready)
}

#[test]
fn ipc_b4_fifth_edge_denied_in_both_directions() {
    let chain = [(0, 1), (1, 2), (2, 3), (3, 4)];
    assert_eq!(connect(&chain[..3], 3, 4), Ok(()));
    assert_eq!(connect(&chain, 4, 5), Err(Error::Quota));
    assert_eq!(connect(&chain, 5, 0), Err(Error::Quota));
    assert_eq!(connect(&chain, 4, 0), Err(Error::Busy));
}
