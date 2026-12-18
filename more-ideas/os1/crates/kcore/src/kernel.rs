use crate::{Cap, Frame, Frames, Hal, Id, Prot, Slab, Table};
use abi::{
    Error, IPC_IN_BYTES, IPC_OUT_BYTES, IpcBuf, MAX_MSG, MAX_MSG_HANDLES, PAGE, ProcStat, Result, STARTUP_VA, cache,
    event, kind, memflag, nr, prot, rights, stat,
};
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec::Vec;

pub const PRIOS: usize = 8;
const SLICE_NS: u64 = 4_000_000;
const NEVER: u64 = u64::MAX;
const VEC_BASE: usize = 48;
const VEC_END: usize = 240;
const MAP_LO: u64 = 0x10_0000_0000;
const MAP_HI: u64 = 0x7000_0000_0000;
const USER_END: u64 = 0x8000_0000_0000;

struct Mapping {
    cap: Cap,
    pages: u64,
}

struct Proc<S> {
    name: [u8; 32],
    space: Option<S>,
    table: Table,
    maps: BTreeMap<u64, Mapping>,
    pages: u64,
    page_limit: u64,
    prio: usize,
    threads: u32,
    alive: bool,
    code: i64,
    watchers: Vec<(Cap, u64)>,
    cpu_ns: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Wait {
    Send(Id),
    Reply(Id),
    Recv(Id, Option<Id>),
    Notif(Id),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Ready,
    Running,
    Blocked(Wait),
}

struct Thread {
    proc: Id,
    frame: Frame,
    state: State,
    deadline: u64,
    ipc: IpcBuf,
    ipc_va: u64,
    /// Capabilities travelling with a message that has not been received yet.
    caps: Vec<Cap>,
    badge: u64,
}

#[derive(Default)]
struct Endpoint {
    senders: VecDeque<Id>,
    receivers: VecDeque<Id>,
    recv_refs: u32,
    /// Live `SEND` capabilities per badge; hitting zero means "client left".
    badges: BTreeMap<u64, u32>,
    closed: VecDeque<u64>,
}

#[derive(Default)]
struct Notif {
    bits: u64,
    waiters: VecDeque<Id>,
}

enum Backing {
    Pages(Vec<u64>),
    Contig(u64),
    /// Device or firmware memory: never returned to the allocator.
    Phys(u64, u64),
}

struct Mem {
    backing: Backing,
    len: u64,
    owner: Id,
}
impl Mem {
    fn page(&self, i: u64) -> u64 {
        match &self.backing {
            Backing::Pages(v) => v[i as usize],
            Backing::Contig(b) | Backing::Phys(b, _) => b + i * PAGE,
        }
    }
}

struct Irq {
    vector: usize,
    gsi: Option<u32>,
    level: bool,
    target: Option<(Cap, u64)>,
}

enum Body<S> {
    Proc(Proc<S>),
    Ep(Endpoint),
    Notif(Notif),
    Mem(Mem),
    Irq(Irq),
    Ports { base: u16, len: u32 },
    Resource,
    Reply { caller: Option<Id> },
}

struct Obj<S> {
    refs: u32,
    body: Body<S>,
}

macro_rules! accessor {
    ($name:ident, $var:ident, $ty:ty) => {
        fn $name(&mut self, id: Id) -> Result<&mut $ty> {
            match self.objs.get_mut(id).map(|o| &mut o.body) {
                Some(Body::$var(x)) => Ok(x),
                Some(_) => Err(Error::WrongKind),
                None => Err(Error::BadHandle),
            }
        }
    };
}

pub struct FaultInfo {
    pub what: &'static str,
    pub addr: u64,
}

pub enum Event {
    Syscall,
    Timer,
    Irq(u8),
    /// The running thread did something the CPU refused.
    Fault(FaultInfo),
    Nothing,
}

enum Ret {
    Val(u64, u64),
    /// The thread's result will be filled in when it wakes.
    Block,
}
fn ok(v: u64) -> Result<Ret> {
    Ok(Ret::Val(v, 0))
}

pub struct Kernel<H: Hal> {
    pub hal: H,
    pub frames: Frames,
    objs: Slab<Obj<H::Space>>,
    threads: Slab<Thread>,
    runq: [VecDeque<Id>; PRIOS],
    current: Option<Id>,
    slice_end: u64,
    sleepers: BTreeSet<(u64, Id)>,
    /// Capabilities waiting to be released. Dropping is iterative so a long
    /// chain of objects can never overflow the kernel stack.
    trash: Vec<Cap>,
    vectors: Vec<Option<Id>>,
    last: u64,
    idle_ns: u64,
}

impl<H: Hal> Kernel<H> {
    pub fn new(hal: H, frames: Frames) -> Self {
        Kernel {
            hal,
            frames,
            objs: Slab::default(),
            threads: Slab::default(),
            runq: Default::default(),
            current: None,
            slice_end: 0,
            sleepers: BTreeSet::new(),
            trash: Vec::new(),
            vectors: (0..256).map(|_| None).collect(),
            last: 0,
            idle_ns: 0,
        }
    }

    accessor!(proc, Proc, Proc<H::Space>);
    accessor!(ep, Ep, Endpoint);
    accessor!(notif, Notif, Notif);
    accessor!(mem, Mem, Mem);
    accessor!(irq, Irq, Irq);

    // ----- boot-time construction of the root task --------------------------

    /// Create the first process. `segments` are `(va, bytes, zero-extended
    /// length, prot)`. It receives the root resource plus `extra` physical
    /// ranges `(name, pa, len, cache, rights)`.
    pub fn spawn_root(
        &mut self,
        entry: u64,
        segments: &[(u64, &[u8], u64, u64)],
        extra: &[(&str, u64, u64, u64, u32)],
        args: &str,
    ) -> Result<()> {
        let pid = self.new_proc(b"init", NEVER, 2)?;
        for &(va, data, len, bits) in segments {
            let base = va & !(PAGE - 1);
            let mem = self.new_mem(pid, (va + len).next_multiple_of(PAGE) - base, 0)?;
            self.write_mem(mem.obj, va - base, data)?;
            self.map_mem(pid, &mem, base, 0, None, bits)?;
            self.drop_cap(mem);
        }
        let stack = self.new_mem(pid, abi::STACK_SIZE, 0)?;
        self.map_mem(pid, &stack, abi::STACK_TOP - abi::STACK_SIZE, 0, None, prot::R | prot::W)?;
        self.drop_cap(stack);

        let mut caps: Vec<(&str, u32)> = Vec::new();
        let res = self.new_obj(Body::Resource);
        caps.push(("resource", self.install(pid, Cap::new(res, rights::ALL))?));
        for &(name, pa, len, cache, r) in extra {
            let pages = len.div_ceil(PAGE) * PAGE;
            let id = self.new_obj(Body::Mem(Mem { backing: Backing::Phys(pa, cache), len: pages, owner: pid }));
            let h = self.install(pid, Cap::new(id, r | rights::DUP | rights::GRANT))?;
            caps.push((name, h));
        }
        let mut page = alloc::vec![0u8; PAGE as usize];
        abi::startup_write(&mut page, &caps, args)?;
        let st = self.new_mem(pid, PAGE, 0)?;
        self.write_mem(st.obj, 0, &page)?;
        self.map_mem(pid, &st, STARTUP_VA, 0, None, prot::R)?;
        self.drop_cap(st);
        self.new_thread(pid, entry, abi::STACK_TOP - 16, STARTUP_VA)?;
        self.reap();
        Ok(())
    }

    // ----- object and capability bookkeeping --------------------------------

    fn new_obj(&mut self, body: Body<H::Space>) -> Id {
        self.objs.insert(Obj { refs: 0, body })
    }

    fn retain(&mut self, cap: &Cap) {
        if let Some(o) = self.objs.get_mut(cap.obj) {
            o.refs += 1;
            if let Body::Ep(e) = &mut o.body {
                if cap.has(rights::RECV) {
                    e.recv_refs += 1;
                }
                if cap.badge != 0 && cap.has(rights::SEND) {
                    *e.badges.entry(cap.badge).or_insert(0) += 1;
                }
            }
        }
    }

    /// Give a *counted* capability to a process.
    fn install_counted(&mut self, pid: Id, cap: Cap) -> Result<u32> {
        let p = match self.proc(pid) {
            Ok(p) if p.alive => p,
            _ => {
                self.trash.push(cap);
                return Err(Error::Dead);
            }
        };
        match p.table.insert(cap) {
            Ok(h) => Ok(h),
            Err(cap) => {
                self.trash.push(cap);
                Err(Error::Quota)
            }
        }
    }
    fn install(&mut self, pid: Id, cap: Cap) -> Result<u32> {
        self.retain(&cap);
        self.install_counted(pid, cap)
    }
    fn drop_cap(&mut self, cap: Cap) {
        self.trash.push(cap);
    }

    /// Release queued capabilities, destroying objects that lose their last
    /// reference. Destruction may queue more; this loops until quiet.
    fn reap(&mut self) {
        while let Some(cap) = self.trash.pop() {
            let Some(o) = self.objs.get_mut(cap.obj) else { continue };
            o.refs -= 1;
            let gone = o.refs == 0;
            let (mut pump, mut orphans) = (false, VecDeque::new());
            if let Body::Ep(e) = &mut o.body {
                if cap.badge != 0
                    && cap.has(rights::SEND)
                    && let Some(n) = e.badges.get_mut(&cap.badge)
                {
                    *n -= 1;
                    if *n == 0 {
                        e.badges.remove(&cap.badge);
                        if e.recv_refs > 0 {
                            e.closed.push_back(cap.badge);
                            pump = true;
                        }
                    }
                }
                if cap.has(rights::RECV) {
                    e.recv_refs -= 1;
                    if e.recv_refs == 0 {
                        orphans = core::mem::take(&mut e.senders);
                    }
                }
            }
            for t in orphans {
                self.complete(t, Err(Error::PeerClosed));
            }
            if gone {
                self.destroy(cap.obj);
            } else if pump {
                self.pump(cap.obj);
            }
        }
    }

    fn destroy(&mut self, id: Id) {
        if let Ok(p) = self.proc(id) {
            if p.alive && p.threads > 0 {
                return; // still running; the last exit cleans up
            }
            if p.alive {
                self.kill(id, -1);
                return;
            }
        }
        match self.objs.remove(id).map(|o| o.body) {
            Some(Body::Mem(m)) => {
                let n = m.len / PAGE;
                let charged = match m.backing {
                    Backing::Pages(v) => {
                        v.iter().for_each(|&pa| self.frames.release(pa));
                        n
                    }
                    Backing::Contig(b) => {
                        (0..n).for_each(|i| self.frames.release(b + i * PAGE));
                        n
                    }
                    Backing::Phys(..) => 0,
                };
                if let Ok(p) = self.proc(m.owner) {
                    p.pages -= charged;
                }
            }
            Some(Body::Reply { caller: Some(t) }) => self.complete(t, Err(Error::PeerClosed)),
            Some(Body::Notif(n)) => n.waiters.into_iter().for_each(|t| self.complete(t, Err(Error::PeerClosed))),
            Some(Body::Irq(i)) => {
                if let Some(g) = i.gsi {
                    self.hal.irq_mask(g, true);
                }
                self.vectors[i.vector] = None;
                self.trash.extend(i.target.map(|t| t.0));
            }
            _ => {}
        }
    }

    /// Resolve a handle, checking kind-independent rights.
    fn look(&mut self, pid: Id, h: u64, need: u32) -> Result<(Id, u64)> {
        let h = u32::try_from(h).map_err(|_| Error::BadHandle)?;
        let c = self.proc(pid)?.table.get(h)?;
        if c.has(need) { Ok((c.obj, c.badge)) } else { Err(Error::Denied) }
    }
    fn look_res(&mut self, pid: Id, h: u64, need: u32) -> Result<()> {
        let (id, _) = self.look(pid, h, need)?;
        match self.objs.get(id).map(|o| &o.body) {
            Some(Body::Resource) => Ok(()),
            _ => Err(Error::WrongKind),
        }
    }

    // ----- processes and threads --------------------------------------------

    fn new_proc(&mut self, name: &[u8], page_limit: u64, prio: usize) -> Result<Id> {
        let space = self.hal.space_new(&mut self.frames)?;
        let mut n = [0; 32];
        let l = name.len().min(31);
        n[..l].copy_from_slice(&name[..l]);
        Ok(self.new_obj(Body::Proc(Proc {
            name: n,
            space: Some(space),
            table: Table::default(),
            maps: BTreeMap::new(),
            pages: 0,
            page_limit,
            prio: prio.min(PRIOS - 1),
            threads: 0,
            alive: true,
            code: 0,
            watchers: Vec::new(),
            cpu_ns: 0,
        })))
    }

    fn new_thread(&mut self, pid: Id, entry: u64, sp: u64, arg: u64) -> Result<()> {
        if entry >= USER_END || sp >= USER_END {
            return Err(Error::BadArg);
        }
        let p = self.proc(pid)?;
        if !p.alive {
            return Err(Error::Dead);
        }
        if p.threads >= 64 {
            return Err(Error::Quota);
        }
        p.threads += 1;
        let prio = p.prio;
        let t = self.threads.insert(Thread {
            proc: pid,
            frame: Frame::user(entry, sp, arg),
            state: State::Ready,
            deadline: NEVER,
            ipc: IpcBuf::default(),
            ipc_va: 0,
            caps: Vec::new(),
            badge: 0,
        });
        self.runq[prio].push_back(t);
        Ok(())
    }

    fn kill(&mut self, pid: Id, code: i64) {
        let Ok(p) = self.proc(pid) else { return };
        if !p.alive {
            return;
        }
        p.alive = false;
        p.code = code;
        p.threads = 0;
        let watchers = core::mem::take(&mut p.watchers);
        let maps = core::mem::take(&mut p.maps);
        let space = p.space.take();
        let mut caps = Vec::new();
        p.table.drain(false, &mut caps);

        let mine: Vec<Id> = self.threads.iter().filter(|(_, t)| t.proc == pid).map(|(i, _)| i).collect();
        for t in mine {
            self.detach(t);
            self.runq.iter_mut().for_each(|q| q.retain(|x| *x != t));
            if self.current == Some(t) {
                self.current = None;
            }
            self.threads.remove(t);
        }
        if let Some(s) = space {
            self.hal.space_free(&mut self.frames, s);
        }
        self.trash.extend(caps);
        self.trash.extend(maps.into_values().map(|m| m.cap));
        for (cap, bits) in watchers {
            self.signal(cap.obj, bits);
            self.trash.push(cap);
        }
        // Nobody holds a handle: the object itself can go too.
        if self.objs.get(pid).is_some_and(|o| o.refs == 0) {
            self.objs.remove(pid);
        }
    }

    // ----- blocking and waking ----------------------------------------------

    /// Remove a blocked thread from whatever queue it is waiting in.
    fn detach(&mut self, t: Id) {
        let Some(th) = self.threads.get_mut(t) else { return };
        let (state, deadline) = (th.state, th.deadline);
        let caps = core::mem::take(&mut th.caps);
        self.trash.extend(caps);
        self.sleepers.remove(&(deadline, t));
        if let State::Blocked(w) = state {
            match w {
                Wait::Send(e) => {
                    let _ = self.ep(e).map(|e| e.senders.retain(|x| *x != t));
                }
                Wait::Recv(e, n) => {
                    let _ = self.ep(e).map(|e| e.receivers.retain(|x| *x != t));
                    if let Some(n) = n {
                        let _ = self.notif(n).map(|n| n.waiters.retain(|x| *x != t));
                    }
                }
                Wait::Notif(n) => {
                    let _ = self.notif(n).map(|n| n.waiters.retain(|x| *x != t));
                }
                Wait::Reply(r) => {
                    if let Some(Body::Reply { caller }) = self.objs.get_mut(r).map(|o| &mut o.body) {
                        *caller = None;
                    }
                }
            }
        }
    }

    /// Finish a blocked system call and make the thread runnable.
    fn complete(&mut self, t: Id, r: Result<(u64, u64)>) {
        self.detach(t);
        let Some(th) = self.threads.get_mut(t) else { return };
        set_result(&mut th.frame, r);
        th.deadline = NEVER;
        let pid = th.proc;
        if self.current == Some(t) {
            th.state = State::Running;
        } else {
            th.state = State::Ready;
            let prio = self.proc(pid).map_or(0, |p| p.prio);
            self.runq[prio].push_back(t);
        }
    }

    fn block(&mut self, t: Id, w: Wait, deadline: u64) {
        if let Some(th) = self.threads.get_mut(t) {
            th.state = State::Blocked(w);
            th.deadline = deadline;
        }
    }
    /// Arm the timeout of a thread that is still blocked after a pump, or
    /// fail it at once if the deadline already passed (a poll).
    fn arm(&mut self, t: Id) {
        let Some(th) = self.threads.get(t) else { return };
        if !matches!(th.state, State::Blocked(_)) || th.deadline == NEVER {
            return;
        }
        if th.deadline <= self.hal.now() {
            self.complete(t, Err(Error::TimedOut));
        } else {
            self.sleepers.insert((th.deadline, t));
        }
    }

    fn signal(&mut self, n: Id, bits: u64) {
        let Ok(no) = self.notif(n) else { return };
        no.bits |= bits;
        if no.bits == 0 {
            return;
        }
        let Some(&t) = no.waiters.front() else { return };
        match self.threads.get(t).map(|t| t.state) {
            Some(State::Blocked(Wait::Recv(e, _))) => self.pump(e),
            Some(State::Blocked(Wait::Notif(_))) => {
                if let Ok(no) = self.notif(n) {
                    let bits = core::mem::take(&mut no.bits);
                    self.complete(t, Ok((0, bits)));
                }
            }
            _ => {}
        }
    }

    // ----- IPC ---------------------------------------------------------------

    /// Match waiting receivers with whatever an endpoint has to offer:
    /// departed clients first, then notification bits, then callers.
    fn pump(&mut self, e: Id) {
        loop {
            let Ok(ep) = self.ep(e) else { return };
            let Some(&rx) = ep.receivers.front() else { return };
            if let Some(badge) = ep.closed.pop_front() {
                self.finish_recv(rx, IpcBuf { kind: event::CLOSED, badge, ..Default::default() });
                continue;
            }
            if let Some(State::Blocked(Wait::Recv(_, Some(n)))) = self.threads.get(rx).map(|t| t.state)
                && let Ok(no) = self.notif(n)
                && no.bits != 0
            {
                let bits = core::mem::take(&mut no.bits);
                self.finish_recv(rx, IpcBuf { kind: event::NOTIFY, bits, ..Default::default() });
                continue;
            }
            let Some(tx) = self.ep(e).ok().and_then(|ep| ep.senders.pop_front()) else { return };
            if let Err(err) = self.deliver(tx, rx) {
                self.complete(tx, Err(err));
            }
        }
    }

    fn finish_recv(&mut self, rx: Id, out: IpcBuf) {
        let Some((pid, va)) = self.threads.get(rx).map(|t| (t.proc, t.ipc_va)) else { return };
        let r = self.write_user(pid, va + IPC_IN_BYTES as u64, &out.emit_out());
        self.complete(rx, r.map(|_| (0, 0)));
    }

    fn deliver(&mut self, tx: Id, rx: Id) -> Result<()> {
        let (Some(s), Some(r)) = (self.threads.get(tx), self.threads.get(rx)) else { return Err(Error::Dead) };
        let (sp, rp, si, ri, badge) = (s.proc, r.proc, s.ipc, r.ipc, s.badge);
        if si.tx_len > ri.rx_cap {
            return Err(Error::TooBig);
        }
        self.copy_user(sp, si.tx_ptr, rp, ri.rx_ptr, si.tx_len as usize)?;
        let reply = self.new_obj(Body::Reply { caller: None });
        let rh = self.install(rp, Cap::new(reply, rights::SEND | rights::GRANT))?;
        let caps = self.threads.get_mut(tx).map(|t| core::mem::take(&mut t.caps)).unwrap_or_default();
        let mut out = IpcBuf { kind: event::MESSAGE, rx_len: si.tx_len, reply: rh, badge, ..Default::default() };
        out.rx_n = caps.len() as u32;
        for (i, c) in caps.into_iter().enumerate() {
            out.rx_h[i] = self.install_counted(rp, c).unwrap_or(0);
        }
        if let Some(Body::Reply { caller }) = self.objs.get_mut(reply).map(|o| &mut o.body) {
            *caller = Some(tx);
        }
        if let Some(t) = self.threads.get_mut(tx) {
            t.state = State::Blocked(Wait::Reply(reply));
        }
        self.finish_recv(rx, out);
        Ok(())
    }

    /// Detach the capabilities named in an outgoing message from the sender.
    /// They are consumed even if the send later fails, exactly like a move.
    fn take_caps(&mut self, pid: Id, buf: &IpcBuf) -> Result<Vec<Cap>> {
        let n = buf.tx_n as usize;
        if n > MAX_MSG_HANDLES || buf.tx_len as usize > MAX_MSG {
            return Err(Error::TooBig);
        }
        let p = self.proc(pid)?;
        let (mut caps, mut err) = (Vec::new(), None);
        for &h in &buf.tx_h[..n] {
            match p.table.get(h).map(|c| c.has(rights::GRANT)) {
                Ok(true) => caps.extend(p.table.take(h)),
                Ok(false) => err = Some(Error::Denied),
                Err(e) => err = Some(e),
            }
        }
        match err {
            None => Ok(caps),
            Some(e) => {
                self.trash.extend(caps);
                Err(e)
            }
        }
    }

    fn reply(&mut self, pid: Id, h: u32, buf: &IpcBuf) -> Result<()> {
        let caps = self.take_caps(pid, buf)?;
        let Some(cap) = self.proc(pid)?.table.take(h) else {
            self.trash.extend(caps);
            return Err(Error::BadHandle);
        };
        let caller = match self.objs.get_mut(cap.obj).map(|o| &mut o.body) {
            Some(Body::Reply { caller }) => caller.take(),
            _ => {
                self.trash.push(cap);
                self.trash.extend(caps);
                return Err(Error::WrongKind);
            }
        };
        self.trash.push(cap);
        let Some((t, cp, ci, va)) = caller.and_then(|c| self.threads.get(c).map(|t| (c, t.proc, t.ipc, t.ipc_va)))
        else {
            self.trash.extend(caps);
            return Err(Error::PeerClosed); // the caller timed out or died
        };
        let sent = if buf.tx_len > ci.rx_cap {
            Err(Error::TooBig)
        } else {
            self.copy_user(pid, buf.tx_ptr, cp, ci.rx_ptr, buf.tx_len as usize)
        };
        if let Err(e) = sent {
            self.trash.extend(caps);
            self.complete(t, Err(e));
            return Err(e);
        }
        let mut out = IpcBuf { rx_len: buf.tx_len, rx_n: caps.len() as u32, ..Default::default() };
        for (i, c) in caps.into_iter().enumerate() {
            out.rx_h[i] = self.install_counted(cp, c).unwrap_or(0);
        }
        let r = self.write_user(cp, va + IPC_IN_BYTES as u64, &out.emit_out());
        self.complete(t, r.map(|_| (0, 0)));
        Ok(())
    }

    // ----- user memory -------------------------------------------------------

    /// Split a user range into physically contiguous pieces, checking every
    /// page. The kernel never dereferences a user pointer.
    fn walk(&self, pid: Id, va: u64, len: usize, need: u64, mut f: impl FnMut(&H, u64, usize, usize)) -> Result<()> {
        let Some(Body::Proc(Proc { space: Some(s), .. })) = self.objs.get(pid).map(|o| &o.body) else {
            return Err(Error::Dead);
        };
        if va.checked_add(len as u64).is_none_or(|e| e > USER_END) {
            return Err(Error::Fault);
        }
        let mut done = 0;
        while done < len {
            let at = va + done as u64;
            let n = ((PAGE - at % PAGE) as usize).min(len - done);
            let (pa, p) = self.hal.translate(s, at & !(PAGE - 1)).ok_or(Error::Fault)?;
            if p.bits & need != need {
                return Err(Error::Fault);
            }
            f(&self.hal, pa + at % PAGE, done, n);
            done += n;
        }
        Ok(())
    }
    fn read_user(&self, pid: Id, va: u64, buf: &mut [u8]) -> Result<()> {
        self.walk(pid, va, buf.len(), prot::R, |h, pa, o, n| h.phys_read(pa, &mut buf[o..o + n]))
    }
    fn write_user(&mut self, pid: Id, va: u64, buf: &[u8]) -> Result<()> {
        let mut parts = Vec::new();
        self.walk(pid, va, buf.len(), prot::W, |_, pa, o, n| parts.push((pa, o, n)))?;
        parts.into_iter().for_each(|(pa, o, n)| self.hal.phys_write(pa, &buf[o..o + n]));
        Ok(())
    }
    fn copy_user(&mut self, sp: Id, sva: u64, dp: Id, dva: u64, len: usize) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let (mut src, mut dst) = (Vec::new(), Vec::new());
        self.walk(sp, sva, len, prot::R, |_, pa, _, n| src.push((pa, n)))?;
        self.walk(dp, dva, len, prot::W, |_, pa, _, n| dst.push((pa, n)))?;
        let (mut i, mut j, mut si, mut di) = (0, 0, 0, 0);
        while i < src.len() && j < dst.len() {
            let n = (src[i].1 - si).min(dst[j].1 - di);
            self.hal.phys_copy(dst[j].0 + di as u64, src[i].0 + si as u64, n);
            si += n;
            di += n;
            if si == src[i].1 {
                (i, si) = (i + 1, 0);
            }
            if di == dst[j].1 {
                (j, di) = (j + 1, 0);
            }
        }
        Ok(())
    }
    fn read_ipc(&self, pid: Id, va: u64) -> Result<IpcBuf> {
        let mut b = [0; IPC_IN_BYTES];
        self.read_user(pid, va, &mut b)?;
        va.checked_add((IPC_IN_BYTES + IPC_OUT_BYTES) as u64).ok_or(Error::Fault)?;
        Ok(IpcBuf::parse_in(&b))
    }

    // ----- memory objects ----------------------------------------------------

    /// Returns a counted capability with full memory rights.
    fn new_mem(&mut self, owner: Id, len: u64, flags: u64) -> Result<Cap> {
        let pages = len.div_ceil(PAGE);
        if pages == 0 || pages > 1 << 24 {
            return Err(Error::BadArg);
        }
        let p = self.proc(owner)?;
        if p.pages.saturating_add(pages) > p.page_limit {
            return Err(Error::Quota);
        }
        if pages > self.frames.available() {
            return Err(Error::NoMemory);
        }
        let backing = if flags & memflag::CONTIG != 0 {
            let b = self.frames.alloc_contig(pages)?;
            self.hal.phys_zero(b, (pages * PAGE) as usize);
            Backing::Contig(b)
        } else {
            let mut v = Vec::with_capacity(pages as usize);
            for _ in 0..pages {
                let pa = self.frames.alloc()?; // availability checked above
                self.hal.phys_zero(pa, PAGE as usize);
                v.push(pa);
            }
            Backing::Pages(v)
        };
        self.proc(owner)?.pages += pages;
        let id = self.new_obj(Body::Mem(Mem { backing, len: pages * PAGE, owner }));
        let r = rights::READ | rights::WRITE | rights::EXEC | rights::DUP | rights::GRANT | rights::MANAGE;
        let cap = Cap::new(id, r);
        self.retain(&cap);
        Ok(cap)
    }

    fn write_mem(&mut self, id: Id, off: u64, data: &[u8]) -> Result<()> {
        let mut done = 0;
        while done < data.len() {
            let at = off + done as u64;
            let n = ((PAGE - at % PAGE) as usize).min(data.len() - done);
            let pa = self.mem(id)?.page(at / PAGE) + at % PAGE;
            self.hal.phys_write(pa, &data[done..done + n]);
            done += n;
        }
        Ok(())
    }

    fn map_mem(&mut self, pid: Id, cap: &Cap, va: u64, off: u64, len: Option<u64>, bits: u64) -> Result<u64> {
        let m = self.mem(cap.obj)?;
        let len = len.unwrap_or(m.len - off.min(m.len));
        let aligned = off.is_multiple_of(PAGE) && len.is_multiple_of(PAGE) && va.is_multiple_of(PAGE);
        if !aligned || len == 0 || off.checked_add(len).is_none_or(|e| e > m.len) {
            return Err(Error::BadArg);
        }
        if bits & !7 != 0 || bits & prot::R == 0 || bits & (prot::W | prot::X) == prot::W | prot::X {
            return Err(Error::BadArg); // W^X is not negotiable
        }
        if !cap.has(bits as u32) {
            return Err(Error::Denied); // prot bits equal READ/WRITE/EXEC rights
        }
        let cache = if let Backing::Phys(_, c) = m.backing { c } else { cache::WB };
        let pages = len / PAGE;
        let pas: Vec<u64> = (0..pages).map(|i| m.page(off / PAGE + i)).collect();

        let frames = &mut self.frames;
        let Some(Body::Proc(p)) = self.objs.get_mut(pid).map(|o| &mut o.body) else { return Err(Error::WrongKind) };
        let Some(space) = p.space.as_mut() else { return Err(Error::Dead) };
        let va = if va == 0 {
            let mut at = MAP_LO;
            for (&b, m) in p.maps.range(MAP_LO..MAP_HI) {
                if b > at && b - at > len {
                    break;
                }
                at = at.max(b + (m.pages + 1) * PAGE); // leave a guard page between mappings
            }
            at
        } else {
            va
        };
        let end = va.checked_add(len).filter(|&e| e <= USER_END - PAGE && va >= 0x1_0000).ok_or(Error::BadArg)?;
        if p.maps.range(..end).next_back().is_some_and(|(&b, m)| b + m.pages * PAGE > va) {
            return Err(Error::Exists);
        }
        for (i, &pa) in pas.iter().enumerate() {
            if let Err(e) = self.hal.map(frames, space, va + i as u64 * PAGE, pa, Prot { bits, cache }) {
                (0..i as u64).for_each(|i| self.hal.unmap(space, va + i * PAGE));
                return Err(e);
            }
        }
        let mut alias = cap.alias();
        alias.badge = 0;
        self.retain(&alias);
        self.proc(pid)?.maps.insert(va, Mapping { cap: alias, pages });
        Ok(va)
    }

    fn unmap(&mut self, pid: Id, va: u64) -> Result<()> {
        let Some(Body::Proc(p)) = self.objs.get_mut(pid).map(|o| &mut o.body) else { return Err(Error::WrongKind) };
        let m = p.maps.remove(&va).ok_or(Error::NotFound)?;
        if let Some(s) = p.space.as_mut() {
            (0..m.pages).for_each(|i| self.hal.unmap(s, va + i * PAGE));
        }
        self.trash.push(m.cap);
        Ok(())
    }

    /// Enforce a revocation everywhere at once: handles, mappings and
    /// capabilities still in flight inside messages.
    fn sweep_revoked(&mut self) {
        for id in self.objs.ids() {
            let mut caps = Vec::new();
            let Ok(p) = self.proc(id) else { continue };
            p.table.drain(true, &mut caps);
            let dead: Vec<u64> = p.maps.iter().filter(|(_, m)| !m.cap.valid()).map(|(&v, _)| v).collect();
            self.trash.extend(caps);
            for va in dead {
                let _ = self.unmap(id, va);
            }
        }
        for t in self.threads.ids() {
            let stale = self.threads.get(t).is_some_and(|t| t.caps.iter().any(|c| !c.valid()));
            if stale {
                self.complete(t, Err(Error::BadHandle));
            }
        }
    }

    // ----- system calls ------------------------------------------------------

    fn syscall(&mut self, t: Id, n: u64, a: [u64; 6]) -> Result<Ret> {
        let pid = self.threads.get(t).ok_or(Error::Dead)?.proc;
        match n {
            nr::LOG => {
                self.look_res(pid, a[0], rights::RES_LOG)?;
                let mut buf = [0; 512];
                let n = (a[2] as usize).min(buf.len());
                self.read_user(pid, a[1], &mut buf[..n])?;
                self.hal.log(&buf[..n]);
                ok(n as u64)
            }
            nr::CLOCK => ok(self.hal.now() + if a[0] == 1 { self.hal.unix_base_ns() } else { 0 }),
            nr::RANDOM => {
                let mut buf = [0; 256];
                let n = (a[1] as usize).min(buf.len());
                self.hal.random(&mut buf[..n]);
                self.write_user(pid, a[0], &buf[..n])?;
                ok(n as u64)
            }
            nr::CLOSE => {
                let c = self.proc(pid)?.table.take(a[0] as u32).ok_or(Error::BadHandle)?;
                self.drop_cap(c);
                ok(0)
            }
            nr::MINT => {
                let c = self.proc(pid)?.table.get(a[0] as u32)?.derive(a[1] as u32, a[2])?;
                ok(self.install(pid, c)? as u64)
            }
            nr::REVOKE => {
                let c = self.proc(pid)?.table.get(a[0] as u32)?;
                if !c.has(rights::DUP) {
                    return Err(Error::Denied);
                }
                c.revoke_children();
                self.sweep_revoked();
                ok(0)
            }
            nr::INFO => {
                let c = self.proc(pid)?.table.get(a[0] as u32)?;
                let (id, r) = (c.obj, c.rights);
                let k = match self.objs.get(id).map(|o| &o.body) {
                    Some(Body::Proc(_)) => kind::PROC,
                    Some(Body::Ep(_)) => kind::ENDPOINT,
                    Some(Body::Notif(_)) => kind::NOTIF,
                    Some(Body::Mem(_)) => kind::MEM,
                    Some(Body::Irq(_)) => kind::IRQ,
                    Some(Body::Ports { .. }) => kind::PORTS,
                    Some(Body::Resource) => kind::RESOURCE,
                    Some(Body::Reply { .. }) => kind::REPLY,
                    None => return Err(Error::BadHandle),
                };
                Ok(Ret::Val(k, r as u64))
            }
            nr::EP_CREATE => {
                let id = self.new_obj(Body::Ep(Endpoint::default()));
                let r = rights::SEND | rights::RECV | rights::DUP | rights::GRANT | rights::MANAGE;
                ok(self.install(pid, Cap::new(id, r))? as u64)
            }
            nr::CALL => {
                let (e, badge) = self.look(pid, a[0], rights::SEND)?;
                self.ep(e)?;
                let buf = self.read_ipc(pid, a[1])?;
                let caps = self.take_caps(pid, &buf)?;
                if self.ep(e)?.recv_refs == 0 {
                    self.trash.extend(caps);
                    return Err(Error::PeerClosed);
                }
                self.block(t, Wait::Send(e), a[2]);
                if let Some(th) = self.threads.get_mut(t) {
                    (th.ipc, th.ipc_va, th.caps, th.badge) = (buf, a[1], caps, badge);
                }
                self.ep(e)?.senders.push_back(t);
                self.pump(e);
                self.arm(t);
                Ok(Ret::Block)
            }
            nr::RECV => {
                let (e, _) = self.look(pid, a[0], rights::RECV)?;
                self.ep(e)?;
                let n = if a[1] != 0 { Some(self.look(pid, a[1], rights::READ)?.0) } else { None };
                if let Some(n) = n {
                    self.notif(n)?;
                }
                let buf = self.read_ipc(pid, a[2])?;
                if buf.reply_to != 0 {
                    // The caller may be gone; that must not stop the server.
                    let _ = self.reply(pid, buf.reply_to, &buf);
                }
                self.block(t, Wait::Recv(e, n), a[3]);
                if let Some(th) = self.threads.get_mut(t) {
                    (th.ipc, th.ipc_va) = (buf, a[2]);
                }
                self.ep(e)?.receivers.push_back(t);
                if let Some(n) = n {
                    self.notif(n)?.waiters.push_back(t);
                }
                self.pump(e);
                self.arm(t);
                Ok(Ret::Block)
            }
            nr::REPLY => {
                let buf = self.read_ipc(pid, a[1])?;
                self.reply(pid, a[0] as u32, &buf)?;
                ok(0)
            }
            nr::NOTIF_CREATE => {
                let id = self.new_obj(Body::Notif(Notif::default()));
                let r = rights::READ | rights::WRITE | rights::DUP | rights::GRANT;
                ok(self.install(pid, Cap::new(id, r))? as u64)
            }
            nr::SIGNAL => {
                let (n, _) = self.look(pid, a[0], rights::WRITE)?;
                self.notif(n)?;
                self.signal(n, a[1]);
                ok(0)
            }
            nr::WAIT => {
                let (n, _) = self.look(pid, a[0], rights::READ)?;
                let no = self.notif(n)?;
                if no.bits != 0 {
                    return Ok(Ret::Val(0, core::mem::take(&mut no.bits)));
                }
                no.waiters.push_back(t);
                self.block(t, Wait::Notif(n), a[1]);
                self.arm(t);
                Ok(Ret::Block)
            }
            nr::MEM_CREATE => {
                let c = self.new_mem(pid, a[0], a[1])?;
                ok(self.install_counted(pid, c)? as u64)
            }
            nr::MEM_PHYS => {
                self.look_res(pid, a[0], rights::RES_MMIO)?;
                let (pa, len) = (a[1], a[2].div_ceil(PAGE).saturating_mul(PAGE));
                if pa % PAGE != 0 || len == 0 || a[3] > cache::UC || pa.checked_add(len).is_none_or(|e| e > 1 << 52) {
                    return Err(Error::BadArg);
                }
                if self.frames.overlaps_ram(pa, len) {
                    return Err(Error::Denied);
                }
                let id = self.new_obj(Body::Mem(Mem { backing: Backing::Phys(pa, a[3]), len, owner: pid }));
                let r = rights::READ | rights::WRITE | rights::DUP | rights::GRANT | rights::MANAGE;
                ok(self.install(pid, Cap::new(id, r))? as u64)
            }
            nr::MEM_MAP => {
                let target = if a[0] == 0 { pid } else { self.look(pid, a[0], rights::MANAGE)?.0 };
                let cap = self.proc(pid)?.table.get(a[1] as u32)?.alias();
                ok(self.map_mem(target, &cap, a[2], a[3], (a[4] != 0).then_some(a[4]), a[5])?)
            }
            nr::MEM_UNMAP => {
                self.unmap(pid, a[0])?;
                ok(0)
            }
            nr::MEM_PADDR => {
                self.look_res(pid, a[0], rights::RES_DMA)?;
                let (m, _) = self.look(pid, a[1], rights::READ)?;
                let m = self.mem(m)?;
                if a[2] >= m.len {
                    return Err(Error::BadArg);
                }
                ok(m.page(a[2] / PAGE) + a[2] % PAGE)
            }
            nr::MEM_SIZE => {
                let (m, _) = self.look(pid, a[0], 0)?;
                ok(self.mem(m)?.len)
            }
            nr::PROC_CREATE => {
                let mut name = [0; 31];
                let n = (a[1] as usize).min(31);
                self.read_user(pid, a[0], &mut name[..n])?;
                let p = self.proc(pid)?;
                // A child can never be given more memory or urgency than its parent.
                let (limit, prio) = (a[2].min(p.page_limit), (a[3] as usize).max(p.prio));
                let id = self.new_proc(&name[..n], limit, prio)?;
                let r = rights::READ | rights::DUP | rights::GRANT | rights::MANAGE;
                ok(self.install(pid, Cap::new(id, r))? as u64)
            }
            nr::PROC_GRANT => {
                let (c, _) = self.look(pid, a[0], rights::MANAGE)?;
                self.proc(c)?;
                if !self.proc(pid)?.table.get(a[1] as u32)?.has(rights::GRANT) {
                    return Err(Error::Denied);
                }
                let cap = self.proc(pid)?.table.take(a[1] as u32).ok_or(Error::BadHandle)?;
                ok(self.install_counted(c, cap)? as u64)
            }
            nr::THREAD_START => {
                let target = if a[0] == 0 { pid } else { self.look(pid, a[0], rights::MANAGE)?.0 };
                self.new_thread(target, a[1], a[2], a[3])?;
                ok(0)
            }
            nr::PROC_KILL => {
                let (c, _) = self.look(pid, a[0], rights::MANAGE)?;
                self.proc(c)?;
                self.kill(c, -9);
                if self.threads.get(t).is_none() { Ok(Ret::Block) } else { ok(0) }
            }
            nr::PROC_WATCH => {
                let (c, _) = self.look(pid, a[0], rights::READ)?;
                let (n, _) = self.look(pid, a[1], rights::WRITE)?;
                self.notif(n)?;
                if !self.proc(c)?.alive {
                    self.signal(n, a[2]);
                    return ok(0);
                }
                let cap = self.proc(pid)?.table.get(a[1] as u32)?.alias();
                self.retain(&cap);
                self.proc(c)?.watchers.push((cap, a[2]));
                ok(0)
            }
            nr::PROC_STATUS => {
                let (c, _) = self.look(pid, a[0], rights::READ)?;
                let p = self.proc(c)?;
                Ok(Ret::Val(p.alive as u64, p.code as u64))
            }
            nr::EXIT => {
                self.kill(pid, a[0] as i64);
                Ok(Ret::Block)
            }
            nr::YIELD => {
                self.slice_end = 0;
                ok(0)
            }
            nr::IRQ_CREATE | nr::MSI_CREATE => {
                self.look_res(pid, a[0], rights::RES_IRQ)?;
                let vector = (VEC_BASE..VEC_END).find(|&v| self.vectors[v].is_none()).ok_or(Error::Quota)?;
                let (gsi, level) = if n == nr::IRQ_CREATE {
                    let (gsi, level) = self.hal.irq_setup(a[1] as u32, a[2], vector as u8)?;
                    (Some(gsi), level)
                } else {
                    (None, false)
                };
                let id = self.new_obj(Body::Irq(Irq { vector, gsi, level, target: None }));
                self.vectors[vector] = Some(id);
                let h = self.install(pid, Cap::new(id, rights::READ | rights::WRITE | rights::GRANT | rights::DUP))?;
                let (addr, data) = self.hal.msi_message(vector as u8);
                Ok(Ret::Val(h as u64, (addr as u64) << 32 | data as u64))
            }
            nr::IRQ_BIND => {
                let (i, _) = self.look(pid, a[0], rights::WRITE)?;
                let (no, _) = self.look(pid, a[1], rights::WRITE)?;
                self.notif(no)?;
                self.irq(i)?;
                let cap = self.proc(pid)?.table.get(a[1] as u32)?.alias();
                self.retain(&cap);
                let irq = self.irq(i)?;
                let (old, gsi) = (irq.target.replace((cap, a[2])), irq.gsi);
                self.trash.extend(old.map(|o| o.0));
                if let Some(g) = gsi {
                    self.hal.irq_mask(g, false);
                }
                ok(0)
            }
            nr::IRQ_ACK => {
                let (i, _) = self.look(pid, a[0], rights::WRITE)?;
                if let Some(g) = self.irq(i)?.gsi {
                    self.hal.irq_mask(g, false);
                }
                ok(0)
            }
            nr::PORTS_CREATE => {
                self.look_res(pid, a[0], rights::RES_PORT)?;
                if a[2] == 0 || a[1] > 0xFFFF || a[2] > 0x1_0000 || a[1] + a[2] > 0x1_0000 {
                    return Err(Error::BadArg);
                }
                let id = self.new_obj(Body::Ports { base: a[1] as u16, len: a[2] as u32 });
                let r = rights::READ | rights::WRITE | rights::DUP | rights::GRANT;
                ok(self.install(pid, Cap::new(id, r))? as u64)
            }
            nr::PORT_IN | nr::PORT_OUT => {
                let write = n == nr::PORT_OUT;
                let (id, _) = self.look(pid, a[0], if write { rights::WRITE } else { rights::READ })?;
                let Some(Body::Ports { base, len }) = self.objs.get(id).map(|o| &o.body) else {
                    return Err(Error::WrongKind);
                };
                if !matches!(a[2], 1 | 2 | 4) || a[1].checked_add(a[2]).is_none_or(|e| e > *len as u64) {
                    return Err(Error::BadArg);
                }
                let port = base + a[1] as u16;
                if write {
                    self.hal.port_out(port, a[2] as u8, a[3] as u32);
                    ok(0)
                } else {
                    ok(self.hal.port_in(port, a[2] as u8) as u64)
                }
            }
            nr::SYS_STAT => {
                self.look_res(pid, a[0], rights::RES_INFO)?;
                let mut out = Vec::new();
                match a[1] {
                    stat::PROCS => self.proc_stats(&mut out),
                    stat::MEMORY => {
                        for v in [self.frames.total(), self.frames.available(), self.hal.now(), self.idle_ns] {
                            out.extend(v.to_le_bytes());
                        }
                    }
                    stat::KLOG => self.hal.klog_read(&mut out),
                    _ => return Err(Error::BadArg),
                }
                let n = out.len().min(a[3] as usize);
                let from = if a[1] == stat::KLOG { out.len() - n } else { 0 };
                self.write_user(pid, a[2], &out[from..from + n])?;
                ok(n as u64)
            }
            nr::POWER => {
                let need = if a[1] == abi::power::CONSOLE_OFF { rights::RES_LOG } else { rights::RES_POWER };
                self.look_res(pid, a[0], need)?;
                self.hal.power(a[1]);
                ok(0)
            }
            _ => Err(Error::BadSyscall),
        }
    }

    fn proc_stats(&mut self, out: &mut Vec<u8>) {
        for (id, o) in self.objs.iter() {
            if let Body::Proc(p) = &o.body
                && p.alive
            {
                let s = ProcStat {
                    id: id.idx,
                    prio: p.prio as u32,
                    pages: p.pages,
                    handles: p.table.len() as u32,
                    threads: p.threads,
                    cpu_ns: p.cpu_ns,
                    name: p.name,
                };
                out.extend(s.to_bytes());
            }
        }
    }

    // ----- trap handling and scheduling ---------------------------------------

    /// The kernel's only entry point. `frame` holds the interrupted context on
    /// entry and the context to resume on return.
    pub fn trap(&mut self, frame: &mut Frame, ev: Event) {
        let now = self.hal.now();
        let spent = now.saturating_sub(self.last);
        self.last = now;
        match self.current {
            Some(t) => {
                let pid = self.threads.get_mut(t).map(|th| {
                    th.frame = *frame;
                    th.proc
                });
                if let Some(Ok(p)) = pid.map(|p| self.proc(p)) {
                    p.cpu_ns += spent;
                }
            }
            None => self.idle_ns += spent,
        }
        match (ev, self.current) {
            (Event::Syscall, Some(t)) => {
                let a = [frame.rdi, frame.rsi, frame.rdx, frame.r10, frame.r8, frame.r9];
                let r = match self.syscall(t, frame.rax, a) {
                    Ok(Ret::Val(v, w)) => Some(Ok((v, w))),
                    Ok(Ret::Block) => None,
                    Err(e) => Some(Err(e)),
                };
                if let (Some(r), Some(th)) = (r, self.threads.get_mut(t)) {
                    set_result(&mut th.frame, r);
                }
            }
            (Event::Irq(v), _) => {
                if let Some(id) = self.vectors[v as usize]
                    && let Ok(i) = self.irq(id)
                {
                    let target = i.target.as_ref().filter(|(c, _)| c.valid()).map(|(c, b)| (c.obj, *b));
                    // Level lines stay masked until the driver has quietened the
                    // device and acknowledged; edges would be lost if masked.
                    if let (Some(g), true) = (i.gsi, i.level) {
                        self.hal.irq_mask(g, true);
                    }
                    if let Some((n, bits)) = target {
                        self.signal(n, bits);
                    }
                }
            }
            (Event::Fault(f), Some(t)) => {
                if let Some(pid) = self.threads.get(t).map(|t| t.proc) {
                    let name = self.proc(pid).map(|p| p.name).unwrap_or_default();
                    let n = name.iter().position(|&c| c == 0).unwrap_or(32);
                    let m = alloc::format!(
                        "[kernel] {} killed: {} at {:#x} (rip {:#x} rsp {:#x})\n",
                        core::str::from_utf8(&name[..n]).unwrap_or("?"),
                        f.what,
                        f.addr,
                        frame.rip,
                        frame.rsp
                    );
                    self.hal.log(m.as_bytes());
                    self.kill(pid, -14);
                }
            }
            _ => {}
        }
        while let Some(&(d, t)) = self.sleepers.first() {
            if d > now {
                break;
            }
            self.complete(t, Err(Error::TimedOut));
        }
        self.reap();
        self.schedule(frame, now);
    }

    fn schedule(&mut self, frame: &mut Frame, now: u64) {
        if let Some(t) = self.current {
            let running = self.threads.get(t).filter(|t| t.state == State::Running).map(|t| t.proc);
            match running.and_then(|p| self.proc(p).ok().map(|p| p.prio)) {
                Some(p) => {
                    let urgent = self.runq[..p].iter().any(|q| !q.is_empty());
                    let turn = now >= self.slice_end && !self.runq[p].is_empty();
                    if urgent || turn {
                        if let Some(th) = self.threads.get_mut(t) {
                            th.state = State::Ready;
                        }
                        if turn { self.runq[p].push_back(t) } else { self.runq[p].push_front(t) }
                        self.current = None;
                    }
                }
                None => self.current = None,
            }
        }
        if self.current.is_none()
            && let Some(t) = self.runq.iter_mut().find_map(|q| q.pop_front())
        {
            self.current = Some(t);
            self.slice_end = now + SLICE_NS;
            if let Some(th) = self.threads.get_mut(t) {
                th.state = State::Running;
            }
        }
        match self.current.and_then(|t| self.threads.get(t)) {
            Some(th) => {
                if let Some(Body::Proc(Proc { space: Some(s), .. })) = self.objs.get(th.proc).map(|o| &o.body) {
                    self.hal.space_activate(s);
                }
                *frame = th.frame;
            }
            None => *frame = self.hal.idle_frame(),
        }
        let mut next = self.sleepers.first().map_or(NEVER, |s| s.0);
        if self.runq.iter().any(|q| !q.is_empty()) {
            next = next.min(self.slice_end.max(now + 100_000));
        }
        self.hal.set_timer(next);
    }

    /// Number of live kernel objects (used by tests to prove nothing leaks).
    pub fn object_count(&self) -> usize {
        self.objs.len()
    }
}

fn set_result(f: &mut Frame, r: Result<(u64, u64)>) {
    match r {
        Ok((a, b)) => (f.rax, f.rdx) = (a, b),
        Err(e) => (f.rax, f.rdx) = (-(e as i64) as u64, 0),
    }
}
