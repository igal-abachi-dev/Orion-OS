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

pub(super) fn check<H: Platform, T, const N: usize>(
    caps: &mut Caps<'_, H>,
    tasks: &Registry<'_, T, N>,
    from: ObjectId,
    to: Option<ObjectId>,
) -> Checked<()> {
    let store = caps.store_mut();
    let mut edges = [None; 32];
    let mut n = 0;
    for w in store
        .queue
        .rows
        .iter()
        .flatten()
        .filter(|w| w.call && w.error.is_none())
    {
        let target = if let Some(s) = &w.server {
            Some(s.thread)
        } else {
            receiver(store.signals.endpoints.get(w.ep, Kind::Endpoint)?, tasks)
        };
        if let Some(t) = target {
            edges[n] = Some((w.actor.thread, t));
            n += 1;
        }
    }
    // A path joining the proposed edge from either direction counts.
    // Restrict the check to paths involving the new caller.
    for start in core::iter::once(from).chain(edges[..n].iter().flatten().map(|e| e.0)) {
        let mut current = start;
        let mut joined = false;
        for depth in 0..=DEPTH {
            let next = if current == from {
                if joined {
                    return Err(Error::Busy);
                }
                joined = true;
                to
            } else {
                edges[..n]
                    .iter()
                    .flatten()
                    .find(|e| e.0 == current)
                    .map(|e| e.1)
            };
            let Some(next) = next else { break };
            if joined && next == from {
                return Err(Error::Busy);
            }
            if joined && depth == DEPTH {
                return Err(Error::Quota);
            }
            current = next;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Offer<'a> {
    target: ObjectId,
    row: usize,
    key: u64,
    loan: Loan<'a>,
}
impl Offer<'_> {
    fn rank(&self) -> (Band, core::cmp::Reverse<u64>) {
        (self.loan.band, core::cmp::Reverse(self.key))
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
    let q = &mut caps.store_mut().queue;
    let mut offers: [Option<Offer<'a>>; 32] = [None; 32];
    let mut count = 0;
    for (i, row) in q.rows.iter().enumerate() {
        let Some(w) = row else {
            continue;
        };
        if w.error.is_some() || (w.until != u64::MAX && w.until <= now) {
            return Ok(false);
        }
        let Some(server) = &w.server else {
            continue;
        };
        let from = w.actor.thread;
        if q.rows
            .iter()
            .flatten()
            .any(|v| v.server.as_ref().is_some_and(|s| s.thread == from))
        {
            continue;
        }
        let (mut band, donor) = tasks.base(from)?;
        let mut leaf = i;
        let mut target = server.thread;
        for _ in 1..DEPTH {
            let Some((j, child)) = q.rows.iter().enumerate().find_map(|(j, r)| {
                let v = r.as_ref()?;
                (v.actor.thread == target).then_some((j, v.server.as_ref()?))
            }) else {
                break;
            };
            band = band.max(tasks.base(target)?.0);
            leaf = j;
            target = child.thread;
        }
        let reserve = donor.slice(now)? == 0;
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
        if offer.loan.reserve && offer.loan.quota.reserve(now)? == 0 {
            q.rows[offer.row].as_mut().ok_or(Error::Stale)?.error = Some(Error::Quota);
            q.dirty = true;
            ready = false;
        } else {
            tasks.fund(offer.target, offer.loan)?;
        }
    }
    Ok(ready)
}
