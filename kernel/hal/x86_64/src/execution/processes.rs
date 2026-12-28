//! One BSP, one active user root. Runnable state is entirely in the registry.
use super::*;
use crate::timer;
use quartz_abi::Syscall;
use quartz_core::{
    syscall::Calls,
    task::{Caller, Registry},
};

struct Context<'a> {
    frame: ring::Frame,
    state: xstate::State<'a>,
    calls: Calls,
    subject: quartz_core::trace::Subject,
}
type Tasks<'a> = Registry<'a, Context<'a>, BSP_SLOTS>;

fn populate<'a>(
    vm: &mut Memory<'a, '_>,
    caller: &Caller<'a>,
    image: &orion_elf::Plan<'_>,
    boot: &Bootstrap,
) -> Checked<()> {
    let space = caller.space();
    vm.platform().switch(space)?;
    for s in image.segments() {
        if s.address + s.bytes > BOOT {
            return Err(Error::Invalid);
        }
        let access = match s.access {
            orion_elf::Access::Read => Access::Read,
            orion_elf::Access::ReadWrite => Access::ReadWrite,
            orion_elf::Access::ReadExecute => Access::ReadExecute,
        };
        load_into(
            vm,
            caller.budget(),
            space,
            s.address,
            s.pages() * PAGE,
            s.data,
            access,
        )?;
    }
    load_into(
        vm,
        caller.budget(),
        space,
        STACK - STACK_BYTES,
        STACK_BYTES,
        &[],
        Access::ReadWrite,
    )?;
    load_into(
        vm,
        caller.budget(),
        space,
        TLS,
        PAGE,
        &[],
        Access::ReadWrite,
    )?;
    load_into(
        vm,
        caller.budget(),
        space,
        BOOT,
        PAGE,
        &boot.encode()?,
        Access::Read,
    )?;
    load_into(
        vm,
        caller.budget(),
        space,
        quartz_abi::time::PAGE,
        PAGE,
        &[],
        Access::Read,
    )?;
    for guard in [STACK - STACK_BYTES - PAGE, STACK, SCRATCH, ARCHIVE] {
        if !vm.platform().unmapped(space, guard) {
            return Err(Error::Denied);
        }
    }
    Ok(())
}

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Profile {
    Init,
    #[cfg(feature = "lab")]
    Pairs,
    #[cfg(feature = "lab")]
    Workers,
    #[cfg(feature = "lab")]
    Events,
    #[cfg(feature = "lab")]
    Group,
}
pub(super) fn start(setup: &mut Setup, pool: &Pool<'static>, archive: &[u8]) -> Checked<()> {
    #[cfg(feature = "lab")]
    let profile = match handoff::fault() {
        37 | 38 => Profile::Events,
        33 => Profile::Workers,
        34 => Profile::Group,
        _ => Profile::Pairs,
    };
    #[cfg(not(feature = "lab"))]
    let profile = Profile::Init;
    group(setup, pool, archive, profile, INIT_SLOTS, None)
}
struct Launch<'b> {
    image: orion_elf::Plan<'b>,
    profile: Profile,
    #[cfg(feature = "lab")]
    archive: &'b [u8],
    #[cfg(feature = "lab")]
    corrupt: Option<usize>,
}
pub(super) fn group(
    setup: &mut Setup,
    pool: &Pool<'static>,
    archive: &[u8],
    profile: Profile,
    slots: u64,
    _corrupt: Option<usize>,
) -> Checked<()> {
    let baseline = pool.remaining();
    #[cfg(feature = "lab")]
    let metadata = crate::heap::occupancy();
    let files = quartz_boot::archive::Archive::parse(archive).map_err(|_| Error::Invalid)?;
    let image = orion_elf::plan(
        files.get("init").ok_or(Error::Invalid)?,
        orion_elf::Machine::X86_64,
    )?;
    let supervisor = boot_budget(INIT_SLOTS).map_err(|_| Error::Quota)?;
    let parent = CpuQuota::new(20_000_000, 20_000_000)?;

    let launch = Launch {
        image,
        profile,
        #[cfg(feature = "lab")]
        archive,
        #[cfg(feature = "lab")]
        corrupt: _corrupt,
    };
    let bank = |n| boot_budget(n).map_err(|_| Error::Quota);
    let banks = [bank(slots)?, bank(INIT_SLOTS)?, bank(INIT_SLOTS)?];
    let quotas = [
        parent.child(10_000_000, 20_000_000)?,
        parent.child(5_000_000, 20_000_000)?,
        parent.child(5_000_000, 20_000_000)?,
    ];
    let result = {
        let mut user = setup.bind(pool, &supervisor)?;
        let result = launch_group(&mut user, pool, &supervisor, &banks, &quotas, &launch);
        user.cleanup()?;
        #[cfg(feature = "lab")]
        if user.has_init_leaf() {
            return Err(Error::Busy);
        }
        result
    };
    #[cfg(feature = "lab")]
    if crate::heap::occupancy() != metadata {
        return Err(Error::Busy);
    }
    if pool.remaining() != baseline
        || supervisor.used() != Cost::default()
        || banks.iter().any(|b| b.used() != Cost::default())
    {
        return Err(Error::Busy);
    }
    result
}

fn launch_group<'a>(
    user: &mut User<'a>,
    pool: &Pool<'static>,
    supervisor: &Budget<'_>,
    banks: &'a [Budget<'a>],
    quotas: &'a [CpuQuota<'a>],

    launch: &Launch<'_>,
) -> Checked<()> {
    let image = &launch.image;
    let profile = launch.profile;
    let count = match profile {
        #[cfg(feature = "lab")]
        Profile::Pairs => 2,
        #[cfg(feature = "lab")]
        Profile::Group => 3,
        _ => 1,
    };
    #[cfg(feature = "lab")]
    let build = serial::build_id().ok_or(Error::Invalid)?;
    #[cfg(not(feature = "lab"))]
    let build = 0;
    let mut trace = Trace::new(build, 0);
    let mut tasks = Tasks::with_recovery(&banks[0]);
    let mut ids = [None; BSP_SLOTS];
    for ((b, q), slot) in banks[..count].iter().zip(quotas).zip(&mut ids) {
        let context = Context {
            frame: ring::Frame::new(image.entry, STACK, BOOT, TLS),
            state: xstate::State::packed(user.cpu()?),
            calls: Calls::default(),
            subject: trace.subject(),
        };
        let id = tasks.admit(b, q, context)?;
        let caller = tasks.context(id)?.0;
        user.attach(caller.space(), b)?;
        *slot = Some(id);
    }

    if profile == Profile::Init {
        user.attach(quartz_core::hal::Space(4), &banks[0])?;
    }
    let mut managed = Managed::in_registry(Default::default());
    let mut caps = Caps::for_owners(
        Inventory::new(Memory::new(pool, user)),
        supervisor,
        BSP_SLOTS,
        INIT_SLOTS,
    )?;
    #[cfg(feature = "lab")]
    let mut probe = Probe::default();

    for id in ids.into_iter().flatten() {
        #[cfg(not(feature = "lab"))]
        let boot = Bootstrap::new();
        #[cfg(feature = "lab")]
        let mut boot = Bootstrap::new();
        #[cfg(feature = "lab")]
        match profile {
            Profile::Init => {
                let (caller, context) = tasks.context(id)?;
                boot = bootstrap(
                    &mut caps,
                    caller.budget(),
                    launch.archive,
                    &mut managed,
                    &mut context.frame,
                )?;
            }
            Profile::Events => {
                boot.handles[0] = tasks.grant_workers(id, &mut caps, image.entry)?.raw();
                boot.count = 1;
                tasks.context(id)?.1.frame.rdx = 0x71;
            }
            Profile::Pairs => {
                let (caller, context) = tasks.context(id)?;
                boot = probe.bootstrap(&mut caps, caller, &mut context.frame)?;
            }
            Profile::Group if tasks.caller(id)?.owner() != 0 => {
                tasks.context(id)?.1.frame.rdx = 0x70;
            }
            Profile::Group | Profile::Workers => {
                boot.handles[0] = tasks.grant_workers(id, &mut caps, image.entry)?.raw();
                boot.count = 1;
                tasks.context(id)?.1.frame.rdx = if profile == Profile::Group {
                    0x64
                } else {
                    0x60
                };
            }
        }
        let caller = tasks.caller(id)?;
        #[cfg(not(feature = "lab"))]
        if caller.budget().used().slots != 0 {
            return Err(Error::Denied);
        }
        let vm = &mut caps.store_mut().vm;
        populate(vm, caller, image, &boot)?;
        #[cfg(feature = "lab")]
        if boot.archive_size != 0 {
            load_into(
                vm,
                caller.budget(),
                caller.space(),
                ARCHIVE,
                boot.archive_size.next_multiple_of(PAGE),
                launch.archive,
                Access::Read,
            )?;
        }
    }
    #[cfg(feature = "lab")]
    if profile == Profile::Init && handoff::stage() < 5 {
        return Ok(());
    }
    #[cfg(feature = "lab")]
    if profile == Profile::Events {
        let (caller, context) = tasks.context(ids[0].ok_or(Error::Invalid)?)?;
        let f = &mut context.frame;
        let pc = f.pc;
        f.pc = 0;
        // A call to entry would reject this PC. Expiry must win first.
        schedule::run(
            &mut caps.store_mut().vm,
            caller.space(),
            f,
            &mut context.state,
            0,
        )?;
        if f.vector != 48 || f.pc != 0 {
            return Err(Error::Invalid);
        }
        f.pc = pc;
        if !timer::probe_pending() {
            return Err(Error::Invalid);
        }
    }
    let mut live = count;
    let mut pending: Option<(
        quartz_core::mem::ObjectId,
        quartz_core::mem::ObjectId,
        quartz_abi::Rights,
    )> = None;
    while live != 0 {
        use syscall::events;
        events::drain(&mut caps, &mut tasks, timer::now, |context, result| {
            reply(
                &mut context.frame,
                result.err().map_or(0, |e| e as u64),
                result.unwrap_or([0; 4]),
            );
        })?;
        let next = events::next(&mut caps);
        let now = timer::now();
        let Some(dispatch) = tasks.pick(now)? else {
            #[cfg(feature = "lab")]
            if profile == Profile::Events && next.is_some() {
                probe.idled = true;
            }
            timer::idle(quartz_core::sched::next_interrupt(
                tasks.next_ready(now)?,
                next,
            ));
            continue;
        };
        let id = dispatch.thread;
        let (caller, context) = tasks.context(id)?;
        let f = &mut context.frame;
        let result = schedule::run(
            &mut caps.store_mut().vm,
            caller.space(),
            f,
            &mut context.state,
            quartz_core::sched::deadline(now, dispatch.ns, next),
        );
        let irq = result.is_ok() && f.vector == 48;
        let syscall = result.is_ok() && f.vector == ring::SYSCALL;
        let exit = syscall && f.rax == Syscall::ThreadExit as u64 && f.args()[1..] == [0; 5];
        let dead = exit || (!syscall && !irq);
        let why = if dead {
            Switch::Exit
        } else if irq {
            Switch::Expired
        } else {
            Switch::Yield
        };
        tasks.finish(timer::now(), why)?;

        if irq {
            #[cfg(feature = "lab")]
            if pending.is_some_and(|(_, child, _)| child == id)
                && probe.started == 2
                && probe.traps == 8
            {
                probe.spinner_preempted = true;
            }
            #[cfg(feature = "lab")]
            if matches!(profile, Profile::Workers | Profile::Group)
                && tasks.caller(id)?.owner() == 0
            {
                probe.irq[usize::from(tasks.layout(id)?.is_some())] += 1;
            }
            tasks.service(id, timer::now())?;
            continue;
        }
        if let Some((parent, child, rights)) = pending {
            if child == id {
                let (_, context) = tasks.context(id)?;
                let frame = &mut context.frame;
                #[cfg(feature = "lab")]
                if result.is_err() {
                    probe.rejected += 1;
                } else if syscall && frame.rax == Syscall::ThreadYield as u64 {
                    probe.child_yields += 1;
                } else {
                    probe.traps += 1;
                }
                if dead {
                    let outcome = if !syscall {
                        result.and_then(|(address, _)| {
                            if frame.cs & 3 != 3 {
                                return Err(Error::Denied);
                            }
                            Ok(quartz_core::task::Death::Fault {
                                vector: frame.vector.try_into().map_err(|_| Error::Invalid)?,
                                address,
                                error: frame.error,
                            })
                        })
                    } else {
                        managed.syscall(&caps, frame.rax, frame.args())
                    };
                    let (caller, _) = tasks.context(parent)?;
                    caps.store_mut().vm.platform().switch(caller.space())?;
                    // ThreadStart has returned. Publish only the wait record.
                    // Never overwrite a register in the now-runnable parent.
                    match outcome {
                        Ok(death) => {
                            managed.complete(&mut caps, caller.budget(), rights, Ok(death))?
                        }
                        Err(_) => managed.abandon(&mut caps)?,
                    }
                    tasks.service(id, timer::now())?;
                    tasks.reap(id)?;
                    pending = None;
                    #[cfg(feature = "lab")]
                    {
                        probe.completed += 1;
                    }
                    continue;
                }
            }
        }
        let manager = profile == Profile::Init && tasks.caller(id)?.owner() == 0;
        #[cfg(feature = "lab")]
        let payer = tasks.caller(id)?.budget();
        #[cfg(feature = "lab")]
        if manager && !probe.handshake {
            let (caller, context) = tasks.context(id)?;
            probe.entry(&caps.store_mut().vm, caller, context, launch.corrupt)?;
            tasks.service(id, timer::now())?;
            continue;
        }
        let mut last = false;
        if dead {
            if manager {
                managed.abandon(&mut caps)?;
                if let Some((_, child, _)) = pending.take() {
                    tasks.stop_group(child)?;
                    tasks.reap(child)?;
                }
            }
            caps.store_mut().vm.platform().switch(LAB)?;
            last = if exit {
                tasks.exiting(id, &mut caps)?
            } else {
                tasks.fault_group(id)?;
                true
            };
            #[cfg(feature = "lab")]
            let layout = tasks.layout(id)?;
            let (caller, context) = tasks.context(id)?;

            #[cfg(feature = "lab")]
            if manager {
                if !exit || context.frame.rdi != 0x33 {
                    return Err(Error::Invalid);
                }
                if handoff::stage() >= 6 {
                    context.calls.check(&caps.store_mut().vm)?;
                }
                if handoff::stage() >= 7 {
                    managed.evidence.check()?;
                }
            }
            if last {
                Calls::retire(&mut caps, caller)?;
            }
            let f = &mut context.frame;
            #[cfg(feature = "lab")]
            match profile {
                Profile::Workers | Profile::Group if caller.owner() == 0 => {
                    probe.worker_death(layout, f, exit, result?.0, last)?
                }
                Profile::Pairs => probe.death(caller.owner(), f, exit, result.is_ok())?,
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
            #[cfg(not(feature = "lab"))]
            if !exit || f.rdi != 0 {
                return Err(Error::Invalid);
            }
        } else {
            let frame = &tasks.context(id)?.1.frame;
            let op = frame.rax;
            let args = frame.args();
            if let Some(result) =
                events::request(&mut caps, tasks.caller(id)?, id, op, args, timer::now())
            {
                match result {
                    Ok(None) => tasks.park(id)?,
                    value => {
                        let f = &mut tasks.context(id)?.1.frame;
                        reply(
                            f,
                            value.err().map_or(0, |e| e as u64),
                            value.ok().flatten().unwrap_or([0; 4]),
                        );
                    }
                }
                tasks.service(id, timer::now())?;
                continue;
            }
            let handled = if manager {
                None
            } else if pending.is_some_and(|(_, child, _)| child == id)
                && matches!(
                    Syscall::try_from(op),
                    Ok(Syscall::TaskStop | Syscall::DeviceControl)
                )
            {
                Some(managed.syscall(&caps, op, args).map(|_| 0))
            } else {
                tasks.worker_call(id, &mut caps, op, args, |_, hw, pair| {
                    let mut frame = ring::Frame::new(args[1], pair.stack(), BOOT, pair.tls());
                    frame.rdx = args[2];
                    Ok(Context {
                        frame,
                        state: xstate::State::worker(hw.cpu()?, pair),
                        calls: Calls::default(),
                        subject: trace.subject(),
                    })
                })
            };
            let (caller, context) = tasks.context(id)?;
            let r = match handled {
                Some(value) => syscall::Reply {
                    status: value.err().map_or(0, |e| e as u64),
                    words: [value.unwrap_or(0), 0, 0, 0],
                },
                None if op == Syscall::ThreadExit as u64 => syscall::Reply {
                    status: Error::Invalid as u64,
                    words: [0; 4],
                },
                None if manager => {
                    context
                        .calls
                        .handle(&mut caps, caller.budget(), op, args, &mut managed)
                }
                None => context.calls.local(&mut caps, caller, op, args),
            };
            if let Ok(error) = Error::try_from(r.status) {
                trace.failure(context.subject, op, error, timer::trace_tick());
            }

            #[cfg(feature = "lab")]
            let owner = caller.owner();
            reply(&mut context.frame, r.status, r.words);
            #[cfg(feature = "lab")]
            if profile == Profile::Pairs {
                probe.observe(owner, op, r.status)?;
            }
            #[cfg(feature = "lab")]
            if op == Syscall::ThreadYield as u64 && r.status == 0 {
                let slot = if tasks.layout(id)?.is_some() {
                    3
                } else {
                    owner
                };
                probe.yields[slot] += 1;
            }
            // A stop or management-handle close cancels the child
            // before the next pick, under the same exclusive BSP borrow.
            if manager && !managed.running() {
                if let Some((_, child, _)) = pending.take() {
                    tasks.stop_group(child)?;
                    tasks.reap(child)?;
                    #[cfg(feature = "lab")]
                    {
                        probe.stopped += 1;
                    }
                }
            }
            if let Some(start) = managed.start.take() {
                let b = tasks.caller(id)?.budget();
                let admit = (|| {
                    let mut frame = ring::Frame::new(start.entry, syscall::TOP, BOOT, TLS);
                    frame.rdx = start.argument;
                    #[cfg(feature = "lab")]
                    if handoff::fault() == 35 && probe.started == 1 {
                        frame.sp = 1 << 47;
                    }
                    let state = xstate::State::packed(caps.store_mut().vm.platform().cpu()?);
                    #[cfg(feature = "lab")]
                    let state = {
                        let mut child = state;
                        child.trap_vectors();
                        child
                    };
                    tasks.admit(
                        b,
                        &quotas[1],
                        Context {
                            frame,
                            state,
                            calls: Calls::default(),
                            subject: trace.subject(),
                        },
                    )
                })();
                match admit {
                    Ok(child) => {
                        if tasks.caller(child)?.owner() != 1 {
                            return Err(Error::Busy);
                        }
                        pending = Some((id, child, start.rights));
                        #[cfg(feature = "lab")]
                        {
                            probe.started += 1;
                        }
                    }
                    Err(e) => {
                        let status = managed
                            .complete(&mut caps, b, start.rights, Err(e))
                            .err()
                            .unwrap_or(e);
                        let context = tasks.context(id)?.1;
                        trace.failure(context.subject, op, status, timer::trace_tick());
                        reply(&mut context.frame, status as u64, [0; 4]);
                    }
                }
            }
        }
        tasks.service(id, timer::now())?;
        if dead {
            tasks.reap(id)?;
            if last {
                #[cfg(feature = "lab")]
                if !manager && payer.used() != Cost::default() {
                    return Err(Error::Busy);
                }
                live -= 1;
            }
        }
    }

    #[cfg(feature = "lab")]
    probe.check(profile, &trace, build)?;
    Ok(())
}
#[cfg(feature = "lab")]
#[derive(Default)]
struct Probe {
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
    foreign: u64,
    denied: bool,
    progress: [usize; 2],
    fault: Option<usize>,
    closed: bool,
}
#[cfg(feature = "lab")]
impl Probe {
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
    fn check(&self, profile: Profile, trace: &Trace, build: u64) -> Checked<()> {
        match profile {
            Profile::Events
                if !self.idled
                    || self.retired != 2
                    || !schedule::EARLY.load(core::sync::atomic::Ordering::Relaxed) =>
            {
                return Err(Error::Invalid);
            }
            Profile::Pairs if trace.count(Some(Syscall::CapClose), Error::Denied) != 1 => {
                return Err(Error::Invalid);
            }
            Profile::Group if self.retired != 3 || self.yields.iter().any(|n| *n < 256) => {
                return Err(Error::Invalid);
            }
            Profile::Workers if self.retired != 3 => return Err(Error::Invalid),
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
    fn bootstrap<'a>(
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

#[cfg(feature = "lab")]
pub(super) fn prove(setup: &mut Setup, pool: &Pool<'static>, archive: &[u8]) -> Result<()> {
    use crate::heap::failures;
    // Sweep each fallible heap request through the last allocation. Run the
    // same boot to completion once the countdown exceeds that total.
    for nth in 1..=256 {
        failures::arm(nth);
        let result = start(setup, pool, archive);
        match (failures::disarm(), result) {
            (true, Err(Error::Quota)) => continue,
            (false, Ok(())) if nth > 2 => {
                serial::line(format_args!(
                    "[QZ:PROCESSES] concurrent=2 foreign=denied fault=6 survivor=0 reclaimed rollback"
                ));
                return Ok(());
            }
            (hit, outcome) => {
                serial::line(format_args!(
                    "[QZ:PROCESS-ERR] allocation={nth} hit={hit} outcome={outcome:?}"
                ));
                return Err("process rollback");
            }
        }
    }
    Err("process allocation bound")
}
