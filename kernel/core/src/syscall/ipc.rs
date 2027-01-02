//! BSP rendezvous. No outstanding kernel continuation. Each thread owns
//! one precharged medium snapshot slot and the registry bounds all waiters.
use super::*;
use crate::{
    cap::{Branch, LineageHold},
    mem::Charge,
    task::{Caller, Registry, dispatch::Context},
};
use core::sync::atomic::{AtomicU64, Ordering};
use quartz_abi::{
    Syscall as Op,
    ipc::{Header, MAX, MODE},
};
type Words = [u64; 6];
type Answer = Checked<Option<Words>>;
mod grants;
mod inheritance;
use grants::{Offers, Pins};
pub use inheritance::prepare;
pub(super) struct Endpoint {
    pub(super) writers: u64,
    readers: u64,
    owners: [u32; 32],
    pub(super) pending: usize,
}
impl Endpoint {
    pub(super) fn handle(&mut self, owner: usize, r: Rights, open: bool) {
        if r.require(Rights::RECEIVE).is_ok()
            && let Some(count) = self.owners.get_mut(owner)
        {
            if open { *count += 1 } else { *count -= 1 }
        }
        for (right, count) in [
            (Rights::CALL, &mut self.writers),
            (Rights::RECEIVE, &mut self.readers),
        ] {
            if r.require(right).is_ok() {
                if open { *count += 1 } else { *count -= 1 }
            }
        }
    }
}
pub fn create<'a, H: Platform>(caps: &mut Caps<'a, H>, caller: &Caller<'a>) -> Checked<CapId> {
    let b = caller.budget();
    let id = caps.store_mut().signals.endpoints.insert(
        b,
        Endpoint {
            readers: 0,
            owners: [0; 32],
            writers: 0,
            pending: 0,
        },
    )?;
    let result = caps.grant(
        caller.owner(),
        b,
        id,
        Rights::CALL | Rights::RECEIVE | Rights::GRANT | Rights::DERIVE | Rights::REVOKE,
    );
    caps.store_mut().release(id);
    result
}
struct Lease {
    thread: ObjectId,
    owner: usize,
    handle: CapId,
    hold: Option<LineageHold>,
}
impl Lease {
    fn revoked(&self, b: Branch<'_>) -> bool {
        self.hold
            .as_ref()
            .is_some_and(|h| b.contains(&h.snapshot()))
    }
}
#[derive(Clone, Copy)]
struct PageInfo {
    address: u64,
    header: Header,
    mapping: crate::hal::Mapping,
}
#[derive(Clone, Copy)]
struct Message {
    data: [u64; 4],
    page: Option<PageInfo>,
    offers: Offers,
}
impl Message {
    fn fits(&self, dest: Option<PageInfo>) -> bool {
        match (self.page, dest) {
            (None, None) => true,
            (Some(p), Some(d)) => {
                p.mapping.frame != d.mapping.frame
                    && p.header.length <= d.header.capacity
                    && p.header.send <= d.header.accept
            }
            _ => false,
        }
    }
    fn deliver<H: Platform>(
        &self,
        vm: &mut Memory<'_, H>,
        active: Space,
        to: &Caller<'_>,
        dest: Option<PageInfo>,
        src: &[u8; MAX],
    ) -> Checked<Words> {
        let mut out = [0; 6];
        match (self.page, dest) {
            (None, None) => out[..4].copy_from_slice(&self.data),
            (Some(p), Some(d)) => {
                if p.mapping.frame == d.mapping.frame || p.header.length > d.header.capacity {
                    return Err(Error::Invalid);
                }
                if vm.lookup(to.space(), Page::from_address(d.address)?) != Some(d.mapping) {
                    return Err(Error::Stale);
                }
                if d.header.capacity != 0 {
                    let result = (|| {
                        if active != to.space() {
                            vm.platform().switch(to.space())?
                        }
                        vm.copy(
                            to.budget(),
                            to.space(),
                            d.address + d.header.offset,
                            Buffer::ToUser(&src[..d.header.capacity]),
                        )
                    })();
                    // A failed switch can have already changed the active root.
                    // Never retry a copy after a successful write.
                    if !vm.platform().active(active) {
                        let restored = vm.platform().switch(active);
                        assert!(
                            restored.is_ok() && vm.platform().active(active),
                            "lost IPC source root"
                        );
                    }
                    result?;
                }
                out[0] = p.header.length as u64;
            }
            _ => return Err(Error::Invalid),
        }
        Ok(out)
    }
}
struct Wait<'a> {
    _charge: Charge<'a>,
    // Stable transaction ID from enqueue through delivery. A completed
    // request leaves no row and its ID can never identify a later call.
    key: u64,
    ep: ObjectId,
    actor: Lease,
    until: u64,
    call: bool,
    committed: bool,
    server: Option<Lease>,
    msg: Message,
    pins: Pins,
    // First cancellation wins until the dispatcher consumes the row.
    error: Option<Error>,
}
impl Wait<'_> {
    fn queued(&self) -> bool {
        self.call && self.server.is_none()
    }
}
pub(super) struct Queue<'a> {
    rows: [Option<Wait<'a>>; 32],
    dirty: bool,
}
impl<'a> Queue<'a> {
    pub(super) fn new() -> Self {
        Self {
            rows: [const { None }; 32],
            dirty: false,
        }
    }
    pub(super) fn closed(&mut self, cap: crate::cap::Resolved) {
        for w in self.rows.iter_mut().flatten() {
            let matches = |s: &Lease| s.hold.as_ref().is_some_and(|h| h.snapshot() == cap);
            let offered = w.pins.iter().flatten().any(|h| h.snapshot() == cap);
            if w.error.is_none()
                && (offered || matches(&w.actor) || w.server.as_ref().is_some_and(matches))
            {
                w.error = Some(if offered || matches(&w.actor) {
                    Error::Cancelled
                } else {
                    Error::PeerGone
                });
                self.dirty = true;
            }
        }
    }
    pub(super) fn revoke(&mut self, b: Branch<'_>) {
        for w in self.rows.iter_mut().flatten() {
            if w.error.is_some() {
                continue;
            }
            if w.actor.revoked(b)
                || w.server.as_ref().is_some_and(|s| s.revoked(b))
                || w.pins.iter().flatten().any(|h| b.contains(&h.snapshot()))
            {
                w.error = Some(Error::Cancelled);
                self.dirty = true;
            }
        }
    }
    pub(super) fn retired(&mut self) -> Option<LineageHold> {
        if !self.dirty {
            return None;
        }
        for w in self.rows.iter_mut().flatten().filter(|w| w.error.is_some()) {
            if let Some(h) = w
                .actor
                .hold
                .take()
                .or_else(|| w.server.as_mut()?.hold.take())
                .or_else(|| w.pins.iter_mut().find_map(Option::take))
            {
                return Some(h);
            }
        }
        self.dirty = false;
        None
    }
    fn find(&self, ep: ObjectId, call: bool, now: u64) -> Option<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let w = row.as_ref()?;
                ((w.until == u64::MAX || w.until > now)
                    && w.ep == ep
                    && w.call == call
                    && w.server.is_none()
                    && w.error.is_none())
                .then_some((w.key, i))
            })
            .min()
            .map(|(_, i)| i)
    }
}
fn unqueue<H: Platform>(caps: &mut Caps<'_, H>, w: &Wait<'_>) {
    if w.queued() {
        let bank = &mut caps.store_mut().signals;
        if let Ok(ep) = bank.endpoints.get_mut(w.ep) {
            ep.pending -= 1;
            bank.notify = true;
        }
    }
}
fn release<H: Platform>(caps: &mut Caps<'_, H>, w: Wait<'_>) {
    unqueue(caps, &w);
    grants::release(caps, w.pins);
    events::unpin(caps, w.actor.hold);
    if let Some(s) = w.server {
        events::unpin(caps, s.hold)
    }
}
pub(super) fn retire<H: Platform>(caps: &mut Caps<'_, H>, owner: usize) {
    for i in 0..32 {
        let row = &mut caps.store_mut().queue.rows[i];
        if let Some(w) = row {
            if w.actor.owner == owner {
                if let Some(old) = row.take() {
                    release(caps, old)
                }
            } else if w.error.is_none() && w.server.as_ref().is_some_and(|s| s.owner == owner) {
                w.error = Some(Error::PeerGone);
                caps.store_mut().queue.dirty = true;
            }
        }
    }
}
pub fn next<H: Platform>(caps: &mut Caps<'_, H>) -> Option<u64> {
    caps.store_mut()
        .queue
        .rows
        .iter()
        .flatten()
        .map(|w| w.until)
        .filter(|&t| t != u64::MAX)
        .min()
}
fn status(error: Error, committed: bool) -> u64 {
    error as u64
        | if committed {
            quartz_abi::ipc::REPLIED
        } else {
            0
        }
}
fn complete<T: Context, const N: usize>(
    tasks: &mut Registry<'_, T, N>,
    id: ObjectId,
    result: Checked<Words>,
    committed: bool,
) -> Checked<()> {
    let c = tasks.context(id)?.1;
    c.complete(
        result.err().map_or(0, |e| status(e, committed)),
        result.unwrap_or([0; 6]),
    );
    tasks.wake(id)
}
pub fn drain<H: Platform, T: Context, const N: usize>(
    caps: &mut Caps<'_, H>,
    tasks: &mut Registry<'_, T, N>,
    clock: impl Fn() -> u64,
) -> Checked<()> {
    drain_at(caps, tasks, clock(), clock)
}
// The matching cutoff is fixed. Measure the actual work of each wake
// independently so its blocked payer is billed only for that interval.
pub(crate) fn drain_at<H: Platform, T: Context, const N: usize>(
    caps: &mut Caps<'_, H>,
    tasks: &mut Registry<'_, T, N>,
    now: u64,
    clock: impl Fn() -> u64,
) -> Checked<()> {
    for i in 0..32 {
        let store = caps.store_mut();
        let Some(w) = &store.queue.rows[i] else {
            continue;
        };
        let error = if let Some(e) = w.error {
            e
        } else if w.until != u64::MAX && w.until <= now {
            Error::Timeout
        } else if let Some(s) = &w.server {
            if tasks.caller(s.thread).is_ok() {
                continue;
            }
            Error::PeerGone
        } else {
            let ep = store.signals.endpoints.get(w.ep, Kind::Endpoint)?;
            if (if w.call { ep.readers } else { ep.writers }) != 0 {
                continue;
            }
            Error::PeerGone
        };
        let begin = clock();
        let w = store.queue.rows[i].take().ok_or(Error::Stale)?;
        let id = w.actor.thread;
        let committed = w.committed;
        release(caps, w);
        complete(tasks, id, Err(error), committed)?;
        tasks.deferred(id, begin, clock())?;
    }
    Ok(())
}
// Increasing even across registry lifetimes. Slot bit 31 separates tokens
// from CSpace handles. The top word is always a nonzero generation.
fn ticket() -> Checked<u64> {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 31);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        (n < MODE).then_some(n + 1)
    })
    .map(|n| ((n >> 31) << 32) | (1 << 31) | (n & 0x7fff_ffff))
    .map_err(|_| Error::Quota)
}
fn snapshot<H: Platform>(
    vm: &mut Memory<'_, H>,
    c: &Caller<'_>,
    stack: u64,
    data: [u64; 4],
    medium: bool,
    receive: bool,
    bytes: &mut [u8; MAX],
) -> Checked<Message> {
    if !medium {
        if receive && data != [0; 4] {
            return Err(Error::Invalid);
        }
        return Ok(Message {
            data,
            page: None,
            offers: [None; 2],
        });
    }
    // Runtime stacks are private, immutable extents outside VmMap's arena.
    // A blocked thread owns the stack until cancellation or completion.
    let address = data[0];
    if data[1..] != [0; 3]
        || !address.is_multiple_of(PAGE)
        || !(stack - STACK_BYTES..stack).contains(&address)
    {
        return Err(Error::Invalid);
    }
    let mapping = vm
        .lookup(c.space(), Page::from_address(address)?)
        .ok_or(Error::Invalid)?;
    if mapping.access != Access::ReadWrite || !mapping.user {
        return Err(Error::Denied);
    }
    let mut b = [0; 16];
    vm.copy(c.budget(), c.space(), address, Buffer::FromUser(&mut b))?;
    let header = Header::decode(b)?;
    if receive && (header.length != 0 || header.send != 0) {
        return Err(Error::Invalid);
    }
    let offers = grants::snapshot(vm, c, address, header.send)?;
    if header.length != 0 {
        vm.copy(
            c.budget(),
            c.space(),
            address + header.offset,
            Buffer::FromUser(&mut bytes[..header.length]),
        )?;
    }
    Ok(Message {
        data: [0; 4],
        offers,
        page: Some(PageInfo {
            address,
            header,
            mapping,
        }),
    })
}

fn rendezvous<'a, H: Platform, T: Context, const N: usize>(
    caps: &mut Caps<'a, H>,
    tasks: &mut Registry<'a, T, N>,
    i: usize,
    j: usize,
    active: Space,
) -> Checked<()> {
    let store = caps.store_mut();
    let mut call = store.queue.rows[i].take().ok_or(Error::Stale)?;
    let recv = store.queue.rows[j].take().ok_or(Error::Stale)?;
    let valid = if let Err(e) =
        inheritance::check(caps, tasks, call.actor.thread, Some(recv.actor.thread))
    {
        Err(e)
    } else if !call.msg.fits(recv.msg.page) {
        Err(Error::Invalid)
    } else if call.actor.owner == recv.actor.owner && call.msg.offers[0].is_some() {
        Err(Error::Denied)
    } else {
        grants::validate(caps, call.actor.owner, &call.msg.offers)
    };
    if let Err(error) = valid {
        caps.store_mut().queue.rows[j] = Some(recv);
        complete(tasks, call.actor.thread, Err(error), false)?;
        release(caps, call);
        return Ok(());
    }
    let result = call.msg.commit(
        caps,
        call.actor.owner,
        active,
        tasks.caller(recv.actor.thread)?,
        recv.msg.page,
        tasks.packet(call.actor.thread)?,
    );
    match result {
        Ok(mut out) => {
            grants::release(caps, core::mem::take(&mut call.pins));
            out[4] = call
                .actor
                .hold
                .as_ref()
                .ok_or(Error::Stale)?
                .snapshot()
                .badge
                .unwrap_or(0);
            out[5] = call.key;
            complete(tasks, recv.actor.thread, Ok(out), false)?;
            tasks.suggest(recv.actor.thread, Some(call.key));
            unqueue(caps, &call);
            call.server = Some(recv.actor);
            caps.store_mut().queue.rows[i] = Some(call);
        }
        Err(e) => {
            complete(tasks, recv.actor.thread, Err(e), recv.committed)?;
            complete(tasks, call.actor.thread, Err(e), false)?;
            release(caps, recv);
            release(caps, call);
        }
    }
    Ok(())
}
fn post<'a, H: Platform, T: Context, const N: usize>(
    caps: &mut Caps<'a, H>,
    tasks: &mut Registry<'a, T, N>,
    mut w: Wait<'a>,
    now: u64,
    bytes: &[u8; MAX],
) -> Checked<()> {
    let store = caps.store_mut();
    let slot = store
        .queue
        .rows
        .iter()
        .position(Option::is_none)
        .ok_or(Error::Quota)?;
    let peer = store.queue.find(w.ep, !w.call, now);
    let active = tasks.caller(w.actor.thread)?.space();
    let ep = store.signals.endpoints.get_mut(w.ep)?;
    if peer.is_none() && (if w.call { ep.readers } else { ep.writers }) == 0 {
        return Err(Error::PeerGone);
    }
    if w.until == 0 && (peer.is_none() || w.call) {
        return Err(Error::Timeout);
    }
    if w.call && peer.is_none() {
        let target = inheritance::receiver(ep, tasks);
        inheritance::check(caps, tasks, w.actor.thread, target)?;
    }
    if w.call && w.msg.page.is_some() {
        tasks.stash(w.actor.thread, bytes)?;
    }
    let pins = grants::pin(caps, w.actor.owner, &w.msg.offers)?;
    let hold = match events::pin(caps, w.actor.owner, w.actor.handle) {
        Ok(h) => h,
        Err(e) => {
            grants::release(caps, pins);
            return Err(e);
        }
    };
    if let Err(e) = tasks.park(w.actor.thread) {
        grants::release(caps, pins);
        events::unpin(caps, Some(hold));
        return Err(e);
    }
    w.actor.hold = Some(hold);
    w.pins = pins;
    let store = caps.store_mut();
    let call = w.call;
    if call {
        let ep = store.signals.endpoints.get_mut(w.ep)?;
        ep.pending += 1;
        store.signals.notify = true;
    }
    store.queue.rows[slot] = Some(w);
    if let Some(other) = peer {
        let (i, j) = if call { (slot, other) } else { (other, slot) };
        rendezvous(caps, tasks, i, j, active)?;
        // A malformed sender cannot consume the receive. Try the next
        // pending sender in FIFO order, bounded by the registry size.
        while !call && caps.store_mut().queue.rows[j].is_some() {
            let q = &mut caps.store_mut().queue;
            let r = q.rows[j].as_ref().ok_or(Error::Stale)?;
            if let Some(index) = q.find(r.ep, true, now) {
                rendezvous(caps, tasks, index, j, active)?;
            } else {
                if r.until == 0 {
                    let poll = q.rows[j].take().ok_or(Error::Stale)?;
                    complete(
                        tasks,
                        poll.actor.thread,
                        Err(Error::Timeout),
                        poll.committed,
                    )?;
                    release(caps, poll);
                }
                break;
            }
        }
    }
    Ok(())
}
struct Request {
    thread: ObjectId,
    op: Op,
    args: [u64; 6],
    now: u64,
    stack: u64,
}
impl Request {
    fn send<'a, H: Platform, T: Context, const N: usize>(
        self,
        caps: &mut Caps<'a, H>,
        tasks: &mut Registry<'a, T, N>,
        committed: &mut bool,
    ) -> Answer {
        let Self {
            thread,
            op,
            args: [target, raw, a, b, c, d],
            now,
            stack,
        } = self;
        let billed_through = tasks.accounting_time(now);
        let token = tasks.completion_token(thread, billed_through)?;
        let completing = token.is_some();
        if completing && token != Some(target) {
            return Err(Error::Quota);
        }
        if completing && !matches!(op, Op::IpcReply | Op::IpcReplyRecv) {
            return Err(Error::Quota);
        }
        if completing && tasks.base(thread)?.1.completion_slice(billed_through)? == 0 {
            // The donor can run out exactly on the reply trap. Reject
            // before snapshot, grant reservations or the first copy.
            let queue = &mut caps.store_mut().queue;
            if let Some(w) = queue
                .rows
                .iter_mut()
                .flatten()
                .find(|w| w.key == target && w.error.is_none())
            {
                w.error = Some(Error::Quota);
                queue.dirty = true;
            }
            return Err(Error::Quota);
        }
        let caller = tasks.caller(thread)?;
        if op == Op::EndpointCreate {
            if [target, raw, a, b, c, d] != [1, 0, 0, 0, 0, 0] {
                return Err(Error::Invalid);
            }
            return Ok(Some([create(caps, caller)?.raw(), 0, 0, 0, 0, 0]));
        }
        let medium = raw != u64::MAX && raw & MODE != 0;
        let until = if medium { raw ^ MODE } else { raw };
        if op == Op::IpcReply && until != 0 {
            return Err(Error::Invalid);
        }
        let owner = caller.owner();
        let mut bytes = [0; MAX];
        let msg = snapshot(
            &mut caps.store_mut().vm,
            caller,
            stack,
            [a, b, c, d],
            medium,
            op == Op::IpcRecv,
            &mut bytes,
        )?;
        if op == Op::IpcReply
            && msg
                .page
                .is_some_and(|p| p.header.capacity != 0 || p.header.accept != 0)
        {
            return Err(Error::Invalid);
        }
        if op == Op::CapGrant && msg.offers[0].is_none() {
            return Err(Error::Invalid);
        }
        let call = matches!(op, Op::IpcCall | Op::CapGrant);
        grants::validate(caps, owner, &msg.offers)?;
        let handle = if matches!(op, Op::IpcReply | Op::IpcReplyRecv) {
            let store = caps.store_mut();
            let (i, w) = store
                .queue
                .rows
                .iter()
                .enumerate()
                .find_map(|(i, r)| {
                    let w = r.as_ref()?;
                    (w.key == target && w.call && w.error.is_none()).then_some((i, w))
                })
                .ok_or(Error::Stale)?;
            let server = w.server.as_ref().ok_or(Error::Stale)?;
            if server.thread != thread {
                return Err(Error::Denied);
            }
            let handle = server.handle;
            if w.until != u64::MAX && now >= w.until {
                return Err(Error::Timeout);
            }
            let ep = w.ep;
            let slot = w.actor.thread;
            let dest = w.msg.page;
            if caps
                .lookup(owner, handle, Kind::Endpoint, Rights::RECEIVE)?
                .object
                != ep
            {
                return Err(Error::Denied);
            }
            if msg.offers.iter().flatten().any(|(h, _)| *h == handle) {
                return Err(Error::Denied);
            }
            let out = msg.commit(
                caps,
                owner,
                caller.space(),
                tasks.caller(slot)?,
                dest,
                &bytes,
            )?;
            let old = caps.store_mut().queue.rows[i].take().ok_or(Error::Stale)?;
            release(caps, old);
            complete(tasks, slot, Ok(out), false)?;
            tasks.suggest(slot, None);
            *committed = true;
            if op == Op::IpcReply {
                return Ok(Some([0; 6]));
            }
            if completing {
                return Err(Error::Quota);
            }
            handle
        } else {
            target.try_into()?
        };
        let caller = tasks.caller(thread)?;
        if call && msg.offers.iter().flatten().any(|(h, _)| *h == handle) {
            return Err(Error::Denied);
        }
        let ep = caps
            .lookup(
                owner,
                handle,
                Kind::Endpoint,
                if call { Rights::CALL } else { Rights::RECEIVE },
            )?
            .object;
        if until != 0 && until != u64::MAX && until <= now {
            return Err(Error::Timeout);
        }
        let w = Wait {
            _charge: caller.budget().charge(Cost {
                queued: 1,
                ..Cost::default()
            })?,
            key: ticket()?,
            ep,
            actor: Lease {
                thread,
                owner,
                handle,
                hold: None,
            },
            until,
            call,
            committed: *committed,
            server: None,
            msg: if call {
                msg
            } else {
                Message {
                    offers: [None; 2],
                    ..msg
                }
            },
            pins: [None, None],
            error: None,
        };
        post(caps, tasks, w, now, &bytes)?;
        Ok(None)
    }
}
pub fn request<'a, H: Platform, T: Context, const N: usize>(
    caps: &mut Caps<'a, H>,
    tasks: &mut Registry<'a, T, N>,
    thread: ObjectId,
    op: u64,
    args: [u64; 6],
    now: u64,
    child: bool,
) -> Checked<bool> {
    let Ok(
        op @ (Op::EndpointCreate
        | Op::CapGrant
        | Op::IpcCall
        | Op::IpcRecv
        | Op::IpcReply
        | Op::IpcReplyRecv),
    ) = Op::try_from(op)
    else {
        return Ok(false);
    };
    let stack = tasks
        .layout(thread)?
        .map_or(if child { TOP } else { STACK }, |pair| pair.stack());
    let mut committed = false;
    let result = Request {
        thread,
        op,
        args,
        now,
        stack,
    }
    .send(caps, tasks, &mut committed);
    match result {
        Ok(None) => {}
        Ok(Some(out)) => tasks.context(thread)?.1.complete(0, out),
        Err(e) => tasks
            .context(thread)?
            .1
            .complete(status(e, committed), [0; 6]),
    }
    Ok(true)
}

/// The boot-only IRQ fixture must observe a pending call, not a reply.
#[cfg(feature = "lab")]
pub fn pending<H: Platform>(
    caps: &mut Caps<'_, H>,
    owner: usize,
    handle: CapId,
    now: u64,
) -> Checked<bool> {
    let ep = caps
        .lookup(owner, handle, Kind::Endpoint, Rights::RECEIVE)?
        .object;
    Ok(caps.store_mut().queue.find(ep, true, now).is_some())
}

/// Account for the two independently parked receivers at a restart barrier.
/// Any active call or extra registration invalidates the sample.
#[cfg(feature = "lab")]
pub fn restart_receivers<H: Platform>(caps: &mut Caps<'_, H>) -> Option<[u64; 3]> {
    let mut receivers = [0; 3];
    for w in caps.store_mut().queue.rows.iter().flatten() {
        if w.call || w.error.is_some() || w.actor.owner == 0 {
            return None;
        }
        let n = receivers.get_mut(w.actor.owner)?;
        if *n != 0 {
            return None;
        }
        *n = 1;
    }
    Some(receivers)
}

/// Single outstanding request from the fixture's second client.
#[cfg(feature = "lab")]
pub fn restart_phase<H: Platform>(caps: &mut Caps<'_, H>) -> Option<usize> {
    let mut requests = caps
        .store_mut()
        .queue
        .rows
        .iter()
        .flatten()
        .filter(|w| w.call && w.actor.owner == 2);
    let Some(request) = requests.next() else {
        return Some(2);
    };
    if requests.next().is_some() || request.error.is_some() || request.msg.data != [8; 4] {
        return None;
    }
    match &request.server {
        None => Some(0),
        Some(server) if server.owner == 1 => Some(1),
        _ => None,
    }
}
