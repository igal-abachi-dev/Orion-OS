//! Serialized BSP event and timer queues. Every parked operation owns
//! a separate object reference and issuer hold. No allocation on wake.
use super::*;
use crate::{
    cap::{Branch, LineageHold, Resolved},
    mem::Charge,
    task::Caller,
};
use quartz_abi::Syscall as Op;
mod futex;
const REG: usize = 64;
type Words = [u64; 4];
type Answer = Checked<Words>;

#[derive(Default)]
struct Source {
    bits: u64,
    writers: u64,
    cursor: usize,
    serial: u32,
}
struct Registration<'a> {
    _charge: Charge<'a>,
    set: ObjectId,
    key: u64,
    generation: u32,
    mask: u64,
    source: Option<LineageHold>,
    armed: bool,
    last_client_reported: bool,
    revoked: bool,
    remove: bool,
}
struct Sleep {
    word: Option<futex::Wait>,
    thread: ObjectId,
    owner: usize,
    source: Option<LineageHold>,
    mask: u64,
    deadline: u64,
    cancelled: bool,
}
pub(super) struct Signals<'a> {
    pub(super) endpoints: Slab<'a, ipc::Endpoint, GROW, 3>,
    events: Slab<'a, Source, GROW>,
    sets: Slab<'a, Source, GROW>,
    registrations: [Option<Registration<'a>>; REG],
    sleepers: [Option<Sleep>; 32],
    dirty: bool,
    pub(super) notify: bool,
}
impl<'a> Signals<'a> {
    #[cfg(feature = "lab")]
    pub(super) fn waiting(&self, thread: ObjectId) -> Option<ObjectId> {
        self.sleepers
            .iter()
            .flatten()
            .find(|w| w.thread == thread)?
            .source
            .as_ref()
            .map(|h| h.snapshot().object)
    }
    pub(super) fn new() -> Self {
        Self {
            endpoints: Slab::new(Kind::Endpoint),
            events: Slab::new(Kind::Event),
            sets: Slab::new(Kind::WaitSet),
            registrations: [const { None }; REG],
            sleepers: [const { None }; 32],
            dirty: false,
            notify: false,
        }
    }
    fn slab(&mut self, kind: Kind) -> &mut Slab<'a, Source, GROW> {
        if kind == Kind::Event {
            &mut self.events
        } else {
            &mut self.sets
        }
    }
    pub(super) fn retain(&mut self, id: ObjectId) -> Checked<()> {
        self.slab(id.kind()).retain(id)
    }
    pub(super) fn release(&mut self, id: ObjectId) {
        if id.kind() == Kind::Endpoint {
            self.endpoints.release(id)
        } else {
            self.slab(id.kind()).release(id)
        }
    }
    pub(super) fn handle(&mut self, owner: usize, cap: Resolved, opening: bool) {
        let id = cap.object;
        if id.kind() == Kind::Endpoint {
            if let Ok(e) = self.endpoints.get_mut(id) {
                e.handle(owner, cap.rights, opening);
                self.notify = true;
            }
        } else if id.kind() == Kind::Event && cap.rights.require(Rights::SIGNAL).is_ok() {
            if let Ok(event) = self.events.get_mut(id) {
                if opening {
                    event.writers += 1
                } else {
                    event.writers -= 1;
                    self.notify = true
                }
            }
        } else if id.kind() == Kind::WaitSet && !opening {
            // A wait set is local and has a single handle. Its users can
            // pin it but cannot derive or transfer it.
            for r in self
                .registrations
                .iter_mut()
                .flatten()
                .filter(|r| r.set == id)
            {
                r.remove = true;
            }
            for w in self.sleepers.iter_mut().flatten() {
                if w.source.as_ref().is_some_and(|h| h.snapshot().object == id) {
                    w.cancelled = true
                }
            }
            self.dirty = true;
        }
    }
    pub(super) fn revoke(&mut self, b: Branch<'_>) {
        for r in self.registrations.iter_mut().flatten() {
            if r.source.as_ref().is_some_and(|h| b.contains(&h.snapshot())) {
                self.notify = true;
                r.revoked = true;
                r.armed = true;
                self.dirty = true;
            }
        }
        for w in self.sleepers.iter_mut().flatten() {
            if w.source.as_ref().is_some_and(|h| b.contains(&h.snapshot())) {
                w.cancelled = true;
                self.dirty = true;
            }
        }
    }
    pub(super) fn retired(&mut self) -> Option<LineageHold> {
        if !self.dirty {
            return None;
        }
        for slot in &mut self.registrations {
            if let Some(r) = slot
                && (r.remove || r.revoked)
            {
                let h = r.source.take();
                if r.remove {
                    *slot = None
                }
                if let Some(h) = h {
                    self.release(h.snapshot().object);
                    return Some(h);
                }
            }
        }
        for w in self.sleepers.iter_mut().flatten() {
            if w.cancelled
                && let Some(h) = w.source.take()
            {
                self.release(h.snapshot().object);
                return Some(h);
            }
        }
        self.dirty = false;
        None
    }
    fn poll(&mut self, id: ObjectId, mask: u64) -> Checked<Option<Words>> {
        if id.kind() == Kind::Event {
            let event = self.events.get_mut(id)?;
            let bits = event.bits & mask;
            if bits != 0 {
                event.bits &= !bits;
                return Ok(Some([bits, 0, 0, 0]));
            }
            return if event.writers == 0 {
                Err(Error::PeerGone)
            } else {
                Ok(None)
            };
        }
        let set = self.sets.get_mut(id)?;
        let mut words = [0; 4];
        let start = set.cursor;
        let mut count = 0;
        for offset in 0..REG {
            let index = (start + offset) % REG;
            let Some(r) = &mut self.registrations[index] else {
                continue;
            };
            if r.set != id || !r.armed {
                continue;
            }
            let flags = if r.revoked {
                2u64
            } else {
                let key = r.source.as_ref().ok_or(Error::Stale)?.snapshot().object;
                let (bits, writers) = if key.kind() == Kind::Endpoint {
                    let ep = self.endpoints.get(key, Kind::Endpoint)?;
                    (u64::from(ep.pending != 0), ep.writers)
                } else {
                    let event = self.events.get(key, Kind::Event)?;
                    (event.bits, event.writers)
                };
                if bits & r.mask != 0 {
                    1
                } else if writers == 0 {
                    // A move opens the destination before closing its source.
                    // Once no CALL authority survives, it cannot be derived
                    // again. Rearming must not synthesize another edge.
                    if key.kind() == Kind::Endpoint {
                        if r.last_client_reported {
                            continue;
                        }
                        r.last_client_reported = true;
                    }
                    4
                } else {
                    continue;
                }
            };
            words[2 * count] = r.key;
            words[2 * count + 1] = u64::from(r.generation) | (flags << 32);
            set.cursor = (index + 1) % REG;
            r.armed = false;
            count += 1;
            if count == mask as usize {
                break;
            }
        }
        Ok((count != 0).then_some(words))
    }
}
pub(super) fn pin<H: Platform>(
    caps: &mut Caps<'_, H>,
    owner: usize,
    h: CapId,
) -> Checked<LineageHold> {
    let hold = caps.hold(owner, h)?;
    if let Err(e) = caps.store_mut().acquire(hold.snapshot().object) {
        caps.release_hold(hold);
        return Err(e);
    }
    Ok(hold)
}
pub(super) fn unpin<H: Platform>(caps: &mut Caps<'_, H>, hold: Option<LineageHold>) {
    if let Some(h) = hold {
        caps.store_mut().release(h.snapshot().object);
        caps.release_hold(h)
    }
}

fn control<'a, H: Platform>(
    caps: &mut Caps<'a, H>,
    caller: &Caller<'a>,
    [h, op, key, event, mask, gen_id]: [u64; 6],
) -> Answer {
    match op {
        1 if gen_id == 0 && mask != 0 => {}
        2 | 3 if event == 0 && mask == 0 => {}
        _ => return Err(Error::Invalid),
    }
    let owner = caller.owner();
    let set = caps
        .lookup(owner, h.try_into()?, Kind::WaitSet, Rights::MANAGE)?
        .object;
    let rows = &mut caps.store_mut().signals.registrations;
    let old = rows
        .iter()
        .position(|r| r.as_ref().is_some_and(|r| r.set == set && r.key == key));
    if op != 1 {
        let i = old.ok_or(Error::Stale)?;
        let r = rows[i].as_mut().ok_or(Error::Stale)?;
        if gen_id != u64::from(r.generation) {
            return Err(Error::Stale);
        }
        if op == 2 {
            if r.revoked {
                return Err(Error::Cancelled);
            }
            r.armed = true;
            caps.store_mut().signals.notify = true;
        } else {
            let hold = rows[i].take().and_then(|r| r.source);
            unpin(caps, hold);
        }
        return Ok([0; 4]);
    }
    if old.is_some() {
        return Err(Error::Busy);
    }
    let slot = rows.iter().position(Option::is_none).ok_or(Error::Quota)?;
    // Protect one registration for each possible BSP payer. The other
    // half is shared. Recompute on attach only, so removing any row or
    // retiring a process needs no reservation transfer or allocation.
    let mut payers = [0; 32];
    let mut distinct = 0;
    let mut used = 0;
    let mut own = 0;
    for row in rows.iter().flatten() {
        used += 1;
        own += usize::from(row._charge.billed_to(caller.budget()));
        let payer = row._charge.payer_key();
        if !payers[..distinct].contains(&payer) {
            *payers.get_mut(distinct).ok_or(Error::Quota)? = payer;
            distinct += 1;
        }
    }
    if own >= 16
        || (own != 0 && used - distinct >= REG - payers.len())
        || (own == 0 && distinct == payers.len())
    {
        return Err(Error::Quota);
    }
    let source = event.try_into()?;
    if caps.inspect(owner, source)?.object.kind() == Kind::Endpoint {
        if mask != 1 {
            return Err(Error::Invalid);
        }
        caps.lookup(owner, source, Kind::Endpoint, Rights::RECEIVE)?;
    } else {
        caps.lookup(owner, source, Kind::Event, Rights::WAIT)?;
    }
    let generation = caps
        .store_mut()
        .signals
        .sets
        .get(set, Kind::WaitSet)?
        .serial
        .checked_add(1)
        .ok_or(Error::Quota)?;
    let cost = caller.budget().charge(Cost {
        queued: 1,
        ..Cost::default()
    })?;
    let hold = pin(caps, owner, source)?;
    let bank = &mut caps.store_mut().signals;
    let Ok(state) = bank.sets.get_mut(set) else {
        unpin(caps, Some(hold));
        return Err(Error::Stale);
    };
    state.serial = generation;
    bank.notify = true;
    bank.registrations[slot] = Some(Registration {
        _charge: cost,
        set,
        key,
        generation,
        mask,
        source: Some(hold),
        armed: true,
        last_client_reported: false,
        revoked: false,
        remove: false,
    });
    Ok([generation.into(), 0, 0, 0])
}

/// None delegates unrelated operations. Ok(None) parks the caller.
pub fn request<'a, H: Platform>(
    caps: &mut Caps<'a, H>,
    caller: &Caller<'a>,
    thread: ObjectId,
    op: u64,
    args: [u64; 6],
    now: u64,
) -> Option<Checked<Option<Words>>> {
    let op = Op::try_from(op).ok()?;
    let used = match op {
        Op::ClockRead | Op::EventCreate | Op::WaitSetCreate => 0,
        Op::EventSignal | Op::EventWait | Op::WaitMany | Op::FutexWait => 3,
        Op::FutexWake => 2,
        Op::WaitSetControl => 6,
        _ => return None,
    };
    if args[used..].iter().any(|&x| x != 0) {
        return Some(Err(Error::Invalid));
    }
    let owner = caller.owner();
    let [a, x, y, ..] = args;
    Some((|| match op {
        Op::FutexWait | Op::FutexWake => {
            futex::request(caps.store_mut(), caller, thread, op, args, now)
        }
        Op::ClockRead => Ok(Some([now, 0, 0, 0])),
        Op::EventCreate | Op::WaitSetCreate => {
            let (kind, rights) = if op == Op::EventCreate {
                (
                    Kind::Event,
                    Rights::SIGNAL | Rights::WAIT | Rights::DERIVE | Rights::REVOKE,
                )
            } else {
                (Kind::WaitSet, Rights::MANAGE | Rights::WAIT)
            };
            let b = caller.budget();
            let id = caps
                .store_mut()
                .signals
                .slab(kind)
                .insert(b, Source::default())?;
            let result = caps.grant(owner, b, id, rights);
            caps.store_mut().release(id);
            Ok(Some([result?.raw(), 0, 0, 0]))
        }
        Op::WaitSetControl => control(caps, caller, args).map(Some),
        Op::EventSignal => {
            let id = caps
                .lookup(owner, a.try_into()?, Kind::Event, Rights::SIGNAL)?
                .object;
            if x & y != 0 {
                return Err(Error::Invalid);
            }
            let e = caps.store_mut().signals.events.get_mut(id)?;
            e.bits = (e.bits & !y) | x;
            caps.store_mut().signals.notify = true;
            Ok(Some([0; 4]))
        }
        Op::EventWait | Op::WaitMany => {
            if x == 0 || (op == Op::WaitMany && x > 2) {
                return Err(Error::Invalid);
            }
            let kind = if op == Op::EventWait {
                Kind::Event
            } else {
                Kind::WaitSet
            };
            let handle = a.try_into()?;
            let id = caps.lookup(owner, handle, kind, Rights::WAIT)?.object;
            let bank = &mut caps.store_mut().signals;
            if bank.sleepers.iter().flatten().any(|s| s.thread == thread) {
                return Err(Error::Busy);
            }
            if let Some(words) = bank.poll(id, x)? {
                return Ok(Some(words));
            }
            if y != u64::MAX && y <= now {
                return Err(Error::Timeout);
            }
            let slot = bank
                .sleepers
                .iter()
                .position(Option::is_none)
                .ok_or(Error::Quota)?;
            let hold = pin(caps, owner, handle)?;
            caps.store_mut().signals.sleepers[slot] = Some(Sleep {
                word: None,
                thread,
                owner,
                source: Some(hold),
                mask: x,
                deadline: y,
                cancelled: false,
            });
            Ok(None)
        }
        _ => Err(Error::Unsupported),
    })())
}

pub fn next<H: Platform>(caps: &mut Caps<'_, H>) -> Option<u64> {
    caps.store_mut()
        .signals
        .sleepers
        .iter()
        .flatten()
        .map(|w| w.deadline)
        .filter(|&t| t != u64::MAX)
        .min()
}
fn take<H: Platform>(caps: &mut Caps<'_, H>, i: usize, now: u64) -> Option<(ObjectId, Answer)> {
    let Inventory {
        vm, signals: bank, ..
    } = caps.store_mut();
    let w = bank.sleepers[i].take()?;
    if let Some(word) = &w.word {
        if let Some(answer) = word.result(vm, w.deadline, now) {
            return Some((w.thread, answer));
        }
        bank.sleepers[i] = Some(w);
        return None;
    }
    let result = match w.source.as_ref() {
        Some(h) if !w.cancelled => match bank.poll(h.snapshot().object, w.mask) {
            Ok(Some(words)) => Ok(words),
            Err(e) => Err(e),
            Ok(None) if w.deadline != u64::MAX && now >= w.deadline => Err(Error::Timeout),
            Ok(None) => {
                bank.sleepers[i] = Some(w);
                return None;
            }
        },
        _ => Err(Error::Cancelled),
    };
    unpin(caps, w.source);
    Some((w.thread, result))
}
/// Single completion for serialized host adapters.
pub fn pop<H: Platform>(caps: &mut Caps<'_, H>, now: u64) -> Option<(ObjectId, Answer)> {
    (0..caps.store_mut().signals.sleepers.len()).find_map(|i| take(caps, i, now))
}
/// One pass per dispatch. Start each debit after idle and attribute
/// actual wake processing to the waiting thread. Unchanged registrations
/// require no polling until a source changes or the deadline expires.
/// Word waits instead check mapping liveness before the next user turn.
pub fn drain<H: Platform, T, const N: usize>(
    caps: &mut Caps<'_, H>,
    tasks: &mut crate::task::Registry<'_, T, N>,
    clock: impl Fn() -> u64,
    mut complete: impl FnMut(&mut T, Answer),
) -> Checked<()> {
    let notify = core::mem::take(&mut caps.store_mut().signals.notify);
    let now = clock();
    for i in 0..caps.store_mut().signals.sleepers.len() {
        let Some(w) = &caps.store_mut().signals.sleepers[i] else {
            continue;
        };
        if w.word.is_none()
            && !notify
            && !w.cancelled
            && (w.deadline == u64::MAX || w.deadline > now)
        {
            continue;
        }
        let id = w.thread;
        let begin = clock();
        if let Some((_, result)) = take(caps, i, begin) {
            complete(tasks.context(id)?.1, result);
            tasks.wake(id)?;
            tasks.deferred(id, begin, clock())?;
        }
    }
    Ok(())
}
pub fn retire<H: Platform>(caps: &mut Caps<'_, H>, owner: usize) {
    for i in 0..caps.store_mut().signals.sleepers.len() {
        let slot = &mut caps.store_mut().signals.sleepers[i];
        if slot.as_ref().is_some_and(|w| w.owner == owner) {
            let hold = slot.take().and_then(|w| w.source);
            unpin(caps, hold);
        }
    }
}
