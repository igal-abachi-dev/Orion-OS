//! Boot-only assertions and failure injection for the registry adapter.
mod bench;
mod stress;
use super::super::qdbg;
use super::*;
use quartz_core::{mem::ObjectId, task::Death};

pub(super) struct Checks<'s, 'a> {
    pub(super) profile: Profile,
    pub(super) probe: &'s mut Probe,
    pub(super) corrupt: Option<usize>,
    pub(super) supervisor: &'a Budget<'a>,
    pub(super) other: &'a Budget<'a>,
    pub(super) banks: &'a [Budget<'a>],
    pub(super) inspection: Option<(ObjectId, qdbg::Lease)>,
}
impl<'a> Checks<'_, 'a> {
    pub(super) fn inject(
        &self,
        f: &mut ring::Frame,
        mut state: xstate::State<'a>,
    ) -> xstate::State<'a> {
        if handoff::fault() == 35 && self.probe.started == 1 {
            f.sp = 1 << 47;
        }
        state.trap_vectors();
        state
    }
    pub(super) fn intercept(
        &mut self,
        vm: &Memory<'a, '_>,
        caller: &Caller<'a>,
        c: &mut Context<'a>,
    ) -> Checked<bool> {
        if self.probe.handshake {
            if handoff::fault() == 55 && c.frame.vector == ring::SYSCALL {
                self.probe
                    .stress
                    .syscall(c.frame.rax, self.supervisor, self.banks)?;
            }
            return Ok(false);
        }
        self.probe.entry(vm, caller, c, self.corrupt)?;
        Ok(true)
    }
    pub(super) fn observe(
        &mut self,
        n: Notice,
        tasks: &mut Tasks<'a>,
        caps: &mut Caps<'a, '_>,
        managed: &Managed<'a, '_>,
    ) -> Checked<()> {
        let profile = self.profile;
        let probe = &mut self.probe;
        if handoff::fault() == 55 {
            probe.stress.observe(&n, caps)?;
        }
        if matches!(handoff::fault(), 48 | 49) {
            match n {
                Notice::Selection(id, direct) => {
                    probe
                        .bench
                        .selected(tasks.caller(id)?.owner(), direct, tasks.cpu_ns()?)
                }
                Notice::Idle(_) => probe.bench.idle(),
                _ => {}
            }
        }
        match n {
            Notice::Boosted(id) if handoff::fault() == 46 => {
                if tasks.caller(id)?.owner() != 0 {
                    return Err(Error::Invalid);
                }
                probe.boosted = true;
            }
            Notice::Drained => {
                if handoff::fault() == 56 && probe.started == 1 && probe.completed == 0 {
                    let absent = caps
                        .store_mut()
                        .vm
                        .platform()
                        .unmapped(quartz_core::hal::Space(4), quartz_abi::task::MAP_START);
                    if !absent && probe.denials == 2 {
                        probe.demo_mapped = true;
                    }
                    if absent && probe.demo_mapped && probe.revoked {
                        probe.unmapped = true;
                    }
                }
                if handoff::fault() == 53 && probe.retired == 0 {
                    let hw = caps.store_mut().vm.platform();
                    let user = quartz_core::hal::Space(3);
                    let base = quartz_abi::task::MAP_START;
                    let first = !hw.unmapped(user, base);
                    let second = !hw.unmapped(user, base + PAGE);
                    if first && second {
                        probe.mapped_pair = true;
                    }
                    if probe.mapped_pair && !first && second {
                        probe.unmapped = true;
                    }
                }
                if matches!(handoff::fault(), 34 | 35 | 37..=39) && !probe.reported {
                    let now = timer::now();
                    let first = *probe.first.get_or_insert(now);
                    if now.saturating_sub(first) > 3_000_000_000 {
                        probe.reported = true;
                        serial::line(format_args!(
                            "[QZ:RUNS] entries={:?} expired={:?} child=(vector,turn_ns,actual_ns){:?}",
                            probe.dispatches, probe.expired, probe.last_child
                        ));
                        serial::line(format_args!(
                            "[QZ:WATCH] owners={:?} managed={} running={}",
                            tasks.watchdog(now),
                            probe.stopped,
                            managed.running()
                        ));
                        serial::line(format_args!(
                            "[QZ:STALL] last={:?} started={} completed={} child_yields={} parent_yields={} irqs={} traps={} ready={:?} next={:?}",
                            probe.last,
                            probe.started,
                            probe.completed,
                            probe.child_yields,
                            probe.yields[0],
                            probe.irqs,
                            probe.traps,
                            tasks.next_ready(now),
                            syscall::events::next(caps)
                        ));
                    }
                }
                if let Some((id, lease)) = self.inspection
                    && syscall::events::next(caps).is_none()
                {
                    qdbg::resumed(caps, tasks, id, lease)?;
                    self.inspection = None
                }
            }
            Notice::Idle(true) if profile == Profile::Events => probe.idled = true,
            Notice::Blocked(id, deadline)
                if handoff::fault() == 39 && profile == Profile::Events && deadline != u64::MAX =>
            {
                self.inspection = Some((
                    id,
                    qdbg::blocked(caps, tasks, id, self.supervisor, self.other)?,
                ));
            }
            Notice::Interrupt(id, child) => {
                probe.irqs += 1;
                if let Some((handle, event)) = probe.binding
                    && tasks.caller(id)?.owner() == 0
                    && syscall::ipc::pending(caps, 0, handle, timer::now())?
                {
                    let result = syscall::events::request(
                        caps,
                        tasks.caller(id)?,
                        id,
                        Syscall::EventSignal as u64,
                        [event, 1, 0, 0, 0, 0],
                        timer::now(),
                    )
                    .ok_or(Error::Invalid)??;
                    if result != Some([0; 4]) {
                        return Err(Error::Invalid);
                    }
                    probe.binding = None;
                }
                if child && probe.started == 2 && probe.traps == 8 {
                    probe.spinner_preempted = true;
                }
                if matches!(profile, Profile::Workers | Profile::Group)
                    && tasks.caller(id)?.owner() == 0
                {
                    probe.irq[usize::from(tasks.layout(id)?.is_some())] += 1;
                }
            }
            Notice::ChildTrap(trap) => match trap {
                Trap::Rejected(_) => probe.rejected += 1,
                Trap::Call(op, _) if op == Syscall::ThreadYield as u64 => probe.child_yields += 1,
                _ => probe.traps += 1,
            },
            Notice::Started => probe.started += 1,
            Notice::Stopped => probe.stopped += 1,
            Notice::Completed => probe.completed += 1,
            Notice::Returned(id, op, status) => {
                let owner = tasks.caller(id)?.owner();
                probe.last = Some((owner, op, status));
                if handoff::fault() == 56 {
                    if owner == 1 && status == Error::Denied as u64 {
                        match Syscall::try_from(op) {
                            Ok(Syscall::VmMap) if probe.denials == 0 => {
                                serial::line(format_args!("[QZ:DENY] vmo write"));
                                probe.denials = 1;
                            }
                            Ok(Syscall::DeviceControl) if probe.denials == 1 => {
                                if [Kind::Device, Kind::Dma, Kind::Debug, Kind::CodeFactory]
                                    .into_iter()
                                    .any(|kind| caps.holds_kind(owner, kind))
                                {
                                    return Err(Error::Denied);
                                }
                                serial::line(format_args!("[QZ:DENY] disk control"));
                                probe.denials = 2;
                            }
                            _ => {}
                        }
                    }
                    if owner == 0
                        && op == Syscall::CapRevoke as u64
                        && status == 0
                        && probe.demo_mapped
                    {
                        probe.revoked = true;
                    }
                }
                if profile == Profile::Pairs {
                    probe.observe(owner, op, status)?
                }
                if op == Syscall::ThreadYield as u64 && status == 0 {
                    let slot = if tasks.layout(id)?.is_some() {
                        3
                    } else {
                        owner
                    };
                    probe.yields[slot] += 1;
                }
            }
            Notice::Reaped(false, false) => return Err(Error::Busy),
            Notice::Exit(id, trap, last, manager) => {
                let exit = matches!(trap, Trap::Call(..));
                let result = match trap {
                    Trap::Rejected(e) => Err(e),
                    Trap::Fault(Death::Fault { address, .. }) => Ok((address, false)),
                    _ => Ok((0, false)),
                };
                let layout = tasks.layout(id)?;
                let (caller, context) = tasks.context(id)?;
                if manager {
                    if !exit || context.frame.rdi != 0x33 {
                        serial::line(format_args!(
                            "[QZ:MANAGER-ERR] code={} vector={} last={:?}",
                            context.frame.rdi, context.frame.vector, probe.last
                        ));
                        return Err(Error::Invalid);
                    }
                    if handoff::stage() >= 6 {
                        context.calls.check(&caps.store_mut().vm)?;
                    }
                    if handoff::stage() >= 7 {
                        managed.evidence.check()?;
                    }
                }

                let f = &mut context.frame;
                match profile {
                    Profile::Workers | Profile::Group if caller.owner() == 0 => {
                        probe.worker_death(layout, f, exit, result?.0, last)?
                    }
                    Profile::Pairs => probe.death(caller.owner(), f, exit, result.is_ok())?,
                    Profile::Rendezvous => {
                        if !exit || f.rdi != 0x73 + caller.owner() as u64 {
                            serial::line(format_args!(
                                "[QZ:IPC-EXIT] owner={} code={} vector={}",
                                caller.owner(),
                                f.rdi,
                                f.vector
                            ));
                            return Err(Error::Invalid);
                        }
                        probe.retired += 1;
                    }
                    Profile::Events => {
                        if !exit || f.rdi != if layout.is_some() { 0x72 } else { 0x71 } {
                            serial::line(format_args!(
                                "[QZ:EVENT-EXIT] exit={exit} code={} vector={}",
                                f.rdi, f.vector
                            ));
                            return Err(Error::Invalid);
                        }
                        probe.retired += 1;
                    }
                    Profile::Group if !exit || f.rdi != 0 => return Err(Error::Invalid),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
}
#[derive(Default)]
pub(super) struct Probe {
    denials: u8,
    demo_mapped: bool,
    revoked: bool,
    stress: stress::Stress,
    pub(super) bench: bench::Bench,
    first: Option<u64>,
    reported: bool,
    last: Option<(usize, u64, u64)>,
    irqs: u64,
    pub(super) dispatches: [u64; 2],
    pub(super) expired: [u64; 2],
    pub(super) last_child: (u64, u64, u64),
    pub(super) binding: Option<(CapId, u64)>,
    mapped_pair: bool,
    unmapped: bool,
    ring: Option<[u64; 3]>,
    samples: [[u64; 17]; 2],
    start: Option<u64>,
    entries: usize,
    rounds: usize,
    yields: [u64; 4],
    child_yields: u64,
    rejected: u64,
    stopped: u64,
    spinner_preempted: bool,
    started: u64,
    completed: u64,
    traps: u64,
    handshake: bool,
    idled: bool,
    irq: [u64; 2],
    retired: usize,
    boosted: bool,
    foreign: u64,
    denied: bool,
    progress: [usize; 2],
    fault: Option<usize>,
    closed: bool,
}
#[cfg(feature = "lab")]
impl Probe {
    pub(super) fn trap(&mut self, space: quartz_core::hal::Space, f: &ring::Frame) {
        let client = space == quartz_core::hal::Space(4);
        if matches!(handoff::fault(), 51 | 52) {
            if client && f.rax == Syscall::IpcCall as u64 && f.rdx == 0xc2 {
                self.ring = Some([f.r10, f.r8, f.r9]);
            }
            return;
        }
        // The final combined reply can complete before the client runs.
        // Stop counting at its entry, while still timing until client resume.
        if self.rounds == 34 || (self.rounds == 33 && self.entries == 68) {
            return;
        }
        if self.entries == 0 && (!client || f.rax != Syscall::IpcCall as u64 || f.rdx != 1) {
            return;
        }
        // A cold caller can arrive before the initial receive is installed.
        if self.rounds == 0 && self.entries == 1 && f.rax != Syscall::IpcReplyRecv as u64 {
            return;
        }
        if client
            && self.entries == 2 * self.rounds
            && f.rax == Syscall::IpcCall as u64
            && f.rdx == self.rounds as u64 + 1
        {
            self.start = Some(timer::now());
        } else if client
            || self.entries != 2 * self.rounds + 1
            || f.rax != Syscall::IpcReplyRecv as u64
            || f.rdx != self.rounds as u64 + 2
        {
            self.entries = 1000;
            return;
        }
        self.entries += 1;
    }
    pub(super) fn resume(&mut self, f: &ring::Frame) {
        if f.rax == 0
            && self.entries == 2 * self.rounds + 2
            && f.r10 == 444
            && let Some(t) = self.start.take()
        {
            self.samples[self.rounds / 17][self.rounds % 17] = timer::now().saturating_sub(t);
            self.rounds += 1;
        }
    }
    fn entry(
        &mut self,
        vm: &Memory<'_, '_>,
        caller: &Caller<'_>,
        context: &mut Context<'_>,
        corrupt: Option<usize>,
    ) -> Checked<()> {
        let f = &mut context.frame;
        if f.vector != ring::SYSCALL || f.rdi != 0x33 || f.rax != Syscall::ClockRead as u64 {
            return Err(Error::Invalid);
        }
        self.handshake = true;
        reply(f, Error::Denied as u64, [0; 4]);
        if let Some(index) = corrupt {
            match index {
                0 => f.sp = 1 << 47,
                1 => f.pc = u64::MAX,
                2 => f.cs = 8,
                3 => f.ss = 16,
                _ => f.flags |= 0x3000,
            }
            return match entry::enter(vm, caller.space(), f, &mut context.state) {
                Err(Error::Invalid) => Err(Error::Cancelled),
                _ => Err(Error::Denied),
            };
        }
        Ok(())
    }
    pub(super) fn check(&self, profile: Profile, trace: &Trace, build: u64) -> Checked<()> {
        match profile {
            Profile::Rendezvous if matches!(handoff::fault(), 51 | 52) => {
                let [data, credit, tail] = self.ring.ok_or(Error::Invalid)?;
                let (batch, size) = if handoff::fault() == 51 {
                    (1, 64)
                } else {
                    (64, 1500)
                };
                let max_credit = if batch == 1 { 0 } else { 15 };
                if self.retired != 2 || data == 0 || data > 16 || credit > max_credit || tail == 0 {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!(
                    "[QZ:RING] batch={batch} bytes={size} rounds=16 data={data} credit={credit} p99={tail}"
                ));
            }
            Profile::Rendezvous if handoff::fault() == 53 => {
                if self.retired != 2 || !self.unmapped {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!(
                    "[QZ:REVOKE] alias gone queued cancelled sibling live"
                ));
            }
            Profile::Rendezvous if handoff::fault() == 50 => {
                if self.retired != 2 {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!("[QZ:FUTEX] aliases compare timeout wake"));
            }
            Profile::Rendezvous if matches!(handoff::fault(), 48 | 49) => {
                if self.retired != 2 {
                    return Err(Error::Invalid);
                }
                self.bench.report()?;
            }
            Profile::Rendezvous if handoff::fault() == 47 => {
                if self.retired != 2 {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!("[QZ:INHERIT] reserve exhausted stale reply"));
            }
            Profile::Rendezvous if handoff::fault() == 46 => {
                if self.retired != 3 || !self.boosted || self.yields[2] < 8 {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!(
                    "[QZ:INHERIT] input server display cycle rejected"
                ));
            }
            Profile::Rendezvous if matches!(handoff::fault(), 43..=45) => {
                if self.retired != 2 {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!(
                    "[QZ:CANCEL] scenario={} peers=2",
                    handoff::fault()
                ));
            }
            Profile::Rendezvous if handoff::fault() == 42 => {
                if self.retired != 2 {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!(
                    "[QZ:GRANT] pair moved query rollback revoke reclaimed"
                ));
            }
            Profile::Rendezvous => {
                if self.rounds != 34
                    || self.entries != 68
                    || self.retired != 2
                    || self.binding.is_some()
                {
                    serial::line(format_args!(
                        "[QZ:IPC-COUNT] rounds={} entries={} retired={}",
                        self.rounds, self.entries, self.retired
                    ));
                    return Err(Error::Invalid);
                }
                for (i, mut set) in self.samples.into_iter().enumerate() {
                    let delayed = (i == 1) ^ (handoff::fault() == 41);
                    let cold = set[0];
                    set[1..].sort_unstable();
                    if cold == 0 || set[1] == 0 {
                        return Err(Error::Invalid);
                    }
                    serial::line(format_args!(
                        "[QZ:IPC] delayed={} entries=34 cold_ns={} median_ns={} max_ns={}",
                        delayed as u8, cold, set[9], set[16]
                    ));
                }
            }
            Profile::Events
                if !self.idled
                    || self.retired != 2
                    || !schedule::EARLY.load(core::sync::atomic::Ordering::Relaxed) =>
            {
                serial::line(format_args!(
                    "[QZ:EVENT-CHECK] idle={} retired={} early={}",
                    self.idled,
                    self.retired,
                    schedule::EARLY.load(core::sync::atomic::Ordering::Relaxed)
                ));
                return Err(Error::Invalid);
            }
            Profile::Pairs if trace.count(Some(Syscall::CapClose), Error::Denied) != 1 => {
                return Err(Error::Invalid);
            }
            Profile::Group if self.retired != 3 || self.yields.iter().any(|n| *n < 256) => {
                return Err(Error::Invalid);
            }
            Profile::Workers if self.retired != 3 => return Err(Error::Invalid),
            Profile::Init if handoff::fault() == 56 => {
                if (self.started, self.completed, self.stopped) != (2, 1, 1)
                    || !self.unmapped
                    || self.denials != 2
                {
                    return Err(Error::Invalid);
                }
            }
            Profile::Init if handoff::fault() == 55 => {
                if self.started != 1002 || self.completed != 0 || self.stopped != 1002 {
                    return Err(Error::Invalid);
                }
                self.stress.check()?;
            }
            Profile::Init if handoff::fault() == 54 => {
                if self.started != 4 || self.completed != 3 || self.stopped != 1 {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!(
                    "[QZ:RESTART] named siblings fault stale discarded=1 reconnected ceiling subtree"
                ));
            }
            Profile::Init if handoff::fault() == 18 => {
                if (self.started, self.completed, self.traps) != (1, 1, 3) {
                    return Err(Error::Invalid);
                }
                serial::line(format_args!(
                    "[QZ:VMO-CHILD] typed wait denied exit=42 reclaimed"
                ));
            }
            Profile::Init if handoff::stage() == 9 => {
                if !checks::denials(trace, build) {
                    serial::line(format_args!("[QZ:FAIL] missing denial trace"));
                    return Err(Error::Denied);
                }
                if handoff::fault() == 35 {
                    if (
                        self.started,
                        self.completed,
                        self.stopped,
                        self.rejected,
                        self.traps,
                    ) != (13, 13, 0, 1, 36)
                    {
                        return Err(Error::Invalid);
                    }
                    serial::line(format_args!(
                        "[QZ:DISPATCH] started=13 completed=13 rejected=1 child-traps=36 survivor"
                    ));
                } else if handoff::fault() == 34 {
                    if self.yields[0] < 512
                        || self.child_yields != 256
                        || !self.spinner_preempted
                        || (self.started, self.completed, self.stopped, self.traps)
                            != (13, 12, 1, 41)
                    {
                        serial::line(format_args!(
                            "[QZ:GROUP-CHECK] yields={} child={} irq={} started={} completed={} stopped={} traps={}",
                            self.yields[0],
                            self.child_yields,
                            self.spinner_preempted,
                            self.started,
                            self.completed,
                            self.stopped,
                            self.traps
                        ));
                        return Err(Error::Invalid);
                    }
                    serial::line(format_args!(
                        "[QZ:GROUP] processes=3 workers=2 yields=256 each reclaimed"
                    ));
                    serial::line(format_args!(
                        "[QZ:DISPATCH] started=13 completed=12 stopped=1 child-traps=41 async local preempted"
                    ));
                } else {
                    if (self.started, self.completed, self.stopped, self.traps) != (12, 12, 0, 36) {
                        return Err(Error::Invalid);
                    }
                    serial::line(format_args!(
                        "[QZ:DISPATCH] started={} completed={} child-traps={}",
                        self.started, self.completed, self.traps
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn worker_death(
        &mut self,
        pair: Option<quartz_abi::task::ThreadLayout>,
        f: &ring::Frame,
        exit: bool,
        addr: u64,
        last: bool,
    ) -> Checked<()> {
        match (self.retired, pair, last) {
            (2, Some(layout), true)
                if f.vector == 14
                    && f.error == 4
                    && addr == layout.stack() - STACK_BYTES - 1
                    && self.irq.iter().all(|&n| n >= 4) => {}
            (1, Some(_), false) if exit && f.rdi == 42 => {}
            (0, Some(_), false) if exit && f.rdi == 41 => {}
            _ => return Err(Error::Invalid),
        }
        self.retired += 1;
        Ok(())
    }
    pub(super) fn bootstrap<'a>(
        &mut self,
        caps: &mut Caps<'a, '_>,
        caller: &Caller<'a>,
        f: &mut ring::Frame,
    ) -> Checked<Bootstrap> {
        let mut boot = Bootstrap::new();
        if caller.owner() == 0 {
            let b = caller.budget();
            let object = caps.store_mut().space.insert(b, caller.space())?;
            let handle = caps.grant(caller.owner(), b, object, Rights::MAP);
            caps.store_mut().release(object);
            self.foreign = handle?.raw();
            boot.handles[0] = self.foreign;
            boot.count = 1;
            f.rdx = 0x50;
        } else {
            f.rdx = self.foreign;
        }
        Ok(boot)
    }
    fn observe(&mut self, slot: usize, op: u64, status: u64) -> Checked<()> {
        match (slot, Syscall::try_from(op)?, status) {
            (1, Syscall::CapClose, e) if e == Error::Denied as u64 => self.denied = true,
            (0, Syscall::CapClose, 0) if self.fault.is_some() => self.closed = true,
            (0 | 1, Syscall::ThreadYield, 0) => self.progress[slot] += 1,
            _ => return Err(Error::Denied),
        }
        Ok(())
    }
    fn death(&mut self, slot: usize, f: &ring::Frame, exit: bool, captured: bool) -> Checked<()> {
        match slot {
            1 if captured
                && f.vector == 6
                && self.denied
                && self.progress[1] == 4
                && self.progress[0] > 0 =>
            {
                self.fault = Some(self.progress[0]);
                Ok(())
            }
            0 if exit
                && f.rdi == 0
                && self.closed
                && self.progress[0] == 64
                && self.fault.is_some_and(|n| n < 64) =>
            {
                Ok(())
            }
            _ => Err(Error::Invalid),
        }
    }
}
