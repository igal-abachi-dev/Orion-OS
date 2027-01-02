//! One BSP, one active user root. Runnable state is entirely in the registry.
use super::*;
use crate::timer;
use quartz_core::task::dispatch::{self, Machine, Notice, Trap};
#[cfg(feature = "lab")]
mod lab;
#[cfg(feature = "lab")]
use lab::Probe;
#[cfg(feature = "lab")]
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
    Rendezvous,
    #[cfg(feature = "lab")]
    Group,
}
pub(super) fn start(setup: &mut Setup, pool: &Pool<'static>, archive: &[u8]) -> Checked<()> {
    #[cfg(feature = "lab")]
    let profile = match handoff::fault() {
        40..=53 => Profile::Rendezvous,
        37..=39 => Profile::Events,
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
    // The benchmark, grant, cancellation and ordering fixtures isolate
    // scheduling from cold TCG translation cost. Variant 47 exercises
    // depletion and cancellation with the normal 20 ms period.
    #[cfg(feature = "lab")]
    let period = match (profile, handoff::fault()) {
        (Profile::Init, 54 | 56) => 200_000_000,
        // Keep the full stress run in one accounting window. Completion
        // reserves permit only replies, while this fixture kills mid-call.
        (Profile::Init, 55) => 240_000_000_000,
        (Profile::Rendezvous, 40 | 41) => 2_000_000_000,
        (Profile::Rendezvous, 48 | 49) => 8_000_000_000,
        (Profile::Rendezvous, 42..=46 | 53) => 200_000_000,
        _ => 20_000_000,
    };
    #[cfg(not(feature = "lab"))]
    let period = 20_000_000;
    let parent = CpuQuota::new(period, period)?;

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
        parent
            .child(period / 2, period)?
            .with_completion(1_000_000)?,
        parent.child(period / 4, period)?.with_completion(500_000)?,
        parent.child(period / 4, period)?.with_completion(500_000)?,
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
    supervisor: &'a Budget<'a>,
    banks: &'a [Budget<'a>],
    quotas: &'a [CpuQuota<'a>],

    launch: &Launch<'_>,
) -> Checked<()> {
    let image = &launch.image;
    let profile = launch.profile;
    let count = match profile {
        #[cfg(feature = "lab")]
        Profile::Rendezvous if handoff::fault() == 46 => 3,
        #[cfg(feature = "lab")]
        Profile::Pairs | Profile::Rendezvous => 2,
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
        #[cfg(feature = "lab")]
        let id = if profile == Profile::Rendezvous && handoff::fault() == 46 {
            use quartz_core::sched::Band;
            let band = if core::ptr::eq(b, &banks[1]) {
                Band::Input
            } else if core::ptr::eq(b, &banks[2]) {
                Band::Display
            } else {
                Band::Normal
            };
            tasks.admit_at(b, q, context, band)?
        } else {
            tasks.admit(b, q, context)?
        };
        #[cfg(not(feature = "lab"))]
        let id = tasks.admit(b, q, context)?;
        let caller = tasks.context(id)?.0;
        user.attach(caller.space(), b)?;
        *slot = Some(id);
    }

    if profile == Profile::Init {
        #[cfg(feature = "lab")]
        if matches!(handoff::fault(), 54..=56) {
            user.attach(quartz_core::hal::Space(4), &banks[1])?;
            user.attach(quartz_core::hal::Space(5), &banks[2])?;
        } else {
            user.attach(quartz_core::hal::Space(4), &banks[0])?;
        }
        #[cfg(not(feature = "lab"))]
        user.attach(quartz_core::hal::Space(4), &banks[0])?;
    }
    let managed = Managed::in_registry(Default::default());
    #[cfg(feature = "lab")]
    let mut managed = managed;
    let mut caps = Caps::for_owners(
        Inventory::new(Memory::new(pool, user)),
        supervisor,
        BSP_SLOTS,
        INIT_SLOTS,
    )?;
    #[cfg(feature = "lab")]
    let mut probe = Probe::default();

    #[cfg(feature = "lab")]
    let pair = if profile == Profile::Rendezvous {
        // The survivor owns the endpoint storage, including when the
        // receiver dies before the caller can close its last reference.
        let owner = usize::from(matches!(handoff::fault(), 44 | 45));
        let payer = tasks.caller(ids[owner].ok_or(Error::Invalid)?)?;
        let root = syscall::ipc::create(&mut caps, payer)?;
        let issuer = caps.derive(
            owner,
            &banks[owner],
            root,
            Rights::CALL | Rights::DERIVE | Rights::GRANT,
            Some(0xbad6e),
        )?;
        let client = caps.derive_to(owner, 1, &banks[1], issuer, Rights::CALL)?;
        let receive = caps.derive_to(owner, 0, &banks[0], root, Rights::RECEIVE)?;
        caps.close(owner, issuer)?;
        caps.close(owner, root)?;
        [receive.raw(), client.raw()]
    } else {
        [0; 2]
    };
    #[cfg(feature = "lab")]
    let reverse = if profile == Profile::Rendezvous && matches!(handoff::fault(), 46 | 53) {
        let root = syscall::ipc::create(&mut caps, tasks.caller(ids[0].ok_or(Error::Invalid)?)?)?;
        let call = caps.derive(0, &banks[0], root, Rights::CALL, None)?;
        let recv = caps.derive_to(0, 1, &banks[1], root, Rights::RECEIVE)?;
        caps.close(0, root)?;
        [call.raw(), recv.raw()]
    } else {
        [0; 2]
    };
    #[cfg(feature = "lab")]
    let mut doors = [[0u64; 2]; 2];
    #[cfg(feature = "lab")]
    if profile == Profile::Rendezvous && matches!(handoff::fault(), 51 | 52) {
        let id = ids[0].ok_or(Error::Invalid)?;
        let creator = tasks.caller(id)?;
        for dir in [0, 1] {
            let raw = syscall::events::request(
                &mut caps,
                creator,
                id,
                Syscall::EventCreate as u64,
                [0; 6],
                0,
            )
            .ok_or(Error::Unsupported)??
            .ok_or(Error::Invalid)?[0];
            let root = CapId::try_from(raw)?;
            let event = caps.inspect(0, root)?.object;
            for owner in 0..2 {
                let rights = if dir == owner {
                    Rights::WAIT
                } else {
                    Rights::SIGNAL
                };
                doors[owner][dir] = caps.grant(owner, &banks[owner], event, rights)?.raw();
            }
            caps.close(0, root)?;
        }
    }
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
                if matches!(handoff::fault(), 54..=56) {
                    for bank in &banks[1..=2] {
                        let object = caps.store_mut().budget.insert(&banks[0], bank)?;
                        boot.handles[boot.count as usize] =
                            caps.grant(0, &banks[0], object, Rights::MANAGE)?.raw();
                        boot.count += 1;
                        caps.store_mut().release(object);
                    }
                    context.frame.rdx = 8;
                    if matches!(handoff::fault(), 55 | 56) {
                        // Fixture-only delegable data and a read-only view of
                        // the sealed code template. No factory or EXECUTE grant.
                        let b = &banks[0];
                        let root = caps.store_mut().vm.create(b, Rights::MANAGE, PAGE)?;
                        let rights = Rights::READ | Rights::MAP | Rights::DERIVE | Rights::GRANT;
                        let data = caps.grant(0, b, root, rights | Rights::REVOKE)?;
                        caps.store_mut().release(root);
                        let n = boot.count as usize;
                        boot.handles[n] = data.raw();
                        if handoff::fault() == 55 {
                            let code = caps.inspect(0, boot.handles[n - 6].try_into()?)?.object;
                            boot.handles[n + 1] = caps.grant(0, b, code, rights)?.raw();
                            context.frame.rdx = 9;
                        } else {
                            #[cfg(feature = "lab-log")]
                            {
                                let debug = caps.store_mut().debug.insert(b, None)?;
                                boot.handles[n + 1] = caps.grant(0, b, debug, Rights::WRITE)?.raw();
                                caps.store_mut().release(debug);
                                context.frame.rdx = 10;
                            }
                            #[cfg(not(feature = "lab-log"))]
                            return Err(Error::Denied);
                        }
                        boot.count += 2;
                    }
                }
            }
            Profile::Rendezvous if handoff::fault() == 53 => {
                let (caller, context) = tasks.context(id)?;
                let owner = caller.owner();
                let b = caller.budget();
                let (object, rights) = if owner == 0 {
                    (
                        caps.store_mut().space.insert(b, caller.space())?,
                        Rights::MAP,
                    )
                } else {
                    // Only this synthetic issuer may delegate the shared page.
                    (
                        caps.store_mut()
                            .vm
                            .create(&banks[0], Rights::MANAGE, PAGE)?,
                        Rights::READ
                            | Rights::MAP
                            | Rights::GRANT
                            | Rights::DERIVE
                            | Rights::REVOKE,
                    )
                };
                let grant = caps.grant(owner, b, object, rights)?;
                caps.store_mut().release(object);
                boot.count = 3;
                boot.handles[..3].copy_from_slice(&[pair[owner], reverse[owner], grant.raw()]);
                context.frame.rdx = 0x8b + owner as u64;
            }
            Profile::Rendezvous if matches!(handoff::fault(), 51 | 52) => {
                let (caller, context) = tasks.context(id)?;
                let owner = caller.owner();
                boot.count = 3;
                boot.handles[0] = pair[owner];
                boot.handles[1..3].copy_from_slice(&doors[owner]);
                context.frame.rdx = 0x87 + 2 * u64::from(handoff::fault() - 51) + owner as u64;
            }
            Profile::Rendezvous if matches!(handoff::fault(), 48..=50) => {
                let (caller, context) = tasks.context(id)?;
                boot.count = 1;
                boot.handles[0] = pair[caller.owner()];
                let base = if handoff::fault() == 50 { 0x85 } else { 0x83 };
                context.frame.rdx = base + caller.owner() as u64;
            }
            Profile::Rendezvous if handoff::fault() == 46 => {
                let (caller, context) = tasks.context(id)?;
                let owner = caller.owner();
                context.frame.rdx = 0x7f + owner as u64;
                if owner < 2 {
                    boot.count = 2;
                    boot.handles[0] = pair[owner];
                    boot.handles[1] = reverse[owner];
                }
            }
            Profile::Rendezvous => {
                let (caller, context) = tasks.context(id)?;
                boot.count = 1;
                boot.handles[0] = pair[caller.owner()];
                if handoff::fault() >= 42 {
                    context.frame.rdx =
                        0x77 + 2 * u64::from(handoff::fault() - 42) + caller.owner() as u64;
                } else if caller.owner() == 0 {
                    let event = syscall::events::request(
                        &mut caps,
                        caller,
                        id,
                        Syscall::EventCreate as u64,
                        [0; 6],
                        timer::now(),
                    )
                    .ok_or(Error::Invalid)??
                    .ok_or(Error::Invalid)?[0];
                    boot.handles[1] = event;
                    boot.count = 2;
                    probe.binding = Some((pair[0].try_into()?, event));
                }
                if handoff::fault() < 42 {
                    context.frame.rdx =
                        0x73 + caller.owner() as u64 + 2 * u64::from(handoff::fault() == 41);
                }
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
    if profile == Profile::Rendezvous && matches!(handoff::fault(), 50..=52) {
        let bytes = if handoff::fault() == 50 {
            PAGE
        } else {
            24 * PAGE
        };
        let vm = &mut caps.store_mut().vm;
        let object = vm.create(&banks[0], Rights::MANAGE, bytes)?;
        for (owner, id) in ids[..2].iter().enumerate() {
            let space = tasks.caller(id.ok_or(Error::Invalid)?)?.space();
            vm.platform().switch(space)?;
            let grant = quartz_core::vm::MapGrant::new(
                space,
                Rights::MAP,
                object,
                Rights::MAP | Rights::READ | Rights::WRITE,
            )?;
            vm.map(
                grant,
                quartz_abi::task::MAP_START + owner as u64 * PAGE,
                0,
                bytes,
                if owner == 0 && handoff::fault() == 50 {
                    Access::Read
                } else {
                    Access::ReadWrite
                },
            )?;
        }
        vm.close(object)?;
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
        let (_, _, fired) = schedule::resume(
            &mut caps.store_mut().vm,
            caller.space(),
            f,
            &mut context.state,
            0,
        )?;
        if fired || f.vector != 48 || f.pc != 0 {
            serial::line(format_args!("[QZ:EVENT-CHECK] pre-entry expiry"));
            return Err(Error::Invalid);
        }
        f.pc = pc;
        if !timer::probe_pending() {
            serial::line(format_args!("[QZ:EVENT-CHECK] pending timer"));
            return Err(Error::Invalid);
        }
    }
    let mut cpu = Cpu {
        trace: &mut trace,
        #[cfg(not(feature = "lab"))]
        unused: core::marker::PhantomData,
        #[cfg(feature = "lab")]
        lab: lab::Checks {
            profile,
            probe: &mut probe,
            corrupt: launch.corrupt,
            supervisor,
            other: &banks[1],
            banks,
            inspection: None,
        },
    };
    let mut records = [managed, Managed::in_registry(Default::default())];
    #[cfg(feature = "lab")]
    let mut width = 1;
    #[cfg(not(feature = "lab"))]
    let width = 1;
    #[cfg(feature = "lab")]
    if profile == Profile::Init && matches!(handoff::fault(), 54..=56) {
        width = 2;
        let [first, second] = &mut records;
        second.inherit_manifest(first);
        for (i, record) in records.iter_mut().enumerate() {
            record.service_slot(i + 1, &banks[i + 1], &quotas[i + 1])?;
        }
    }
    dispatch::drive_group(
        &mut tasks,
        &mut caps,
        &mut records[..width],
        &mut cpu,
        (profile == Profile::Init).then_some(&quotas[1]),
        count,
    )?;
    #[cfg(feature = "lab")]
    probe.check(profile, &trace, build)?;
    Ok(())
}
struct Cpu<'s, 'a> {
    trace: &'s mut Trace,
    #[cfg(feature = "lab")]
    lab: lab::Checks<'s, 'a>,
    #[cfg(not(feature = "lab"))]
    unused: core::marker::PhantomData<&'a ()>,
}
impl dispatch::Context for Context<'_> {
    fn calls(&mut self) -> &mut Calls {
        &mut self.calls
    }
    fn complete(&mut self, status: u64, words: [u64; 6]) {
        reply(
            &mut self.frame,
            status,
            [words[0], words[1], words[2], words[3]],
        );
        self.frame.r8 = words[4];
        self.frame.r9 = words[5];
    }
}
impl<'a, 'p: 'a> Machine<'a, &'a mut User<'p>, Evidence, Context<'a>, BSP_SLOTS> for Cpu<'_, 'a> {
    fn now(&self) -> u64 {
        timer::now()
    }
    #[cfg(feature = "lab")]
    fn direct(&self) -> bool {
        !matches!(handoff::fault(), 48 | 49) || self.lab.probe.bench.fast()
    }
    fn idle(&mut self, at: Option<u64>) {
        timer::idle(at)
    }
    fn enter(
        &mut self,
        vm: &mut Memory<'a, 'p>,
        space: quartz_core::hal::Space,
        c: &mut Context<'a>,
        turn: quartz_core::sched::Turn,
    ) -> Trap {
        let f = &mut c.frame;
        #[cfg(feature = "lab")]
        if self.lab.profile == Profile::Rendezvous && space == quartz_core::hal::Space(4) {
            self.lab.probe.resume(f)
        }
        // The original pending timer can legitimately be consumed in
        // idle or on a turn with almost no quota left. Inject into a
        // fresh turn and still require a real early CPL3 IRQ, never
        // extending the scheduler's original absolute deadline.
        #[cfg(feature = "lab")]
        if self.lab.profile == Profile::Events
            && !schedule::EARLY.load(core::sync::atomic::Ordering::Relaxed)
            && turn.limit().saturating_sub(timer::now()) >= 500_000
            && !timer::queue_pending()
        {
            return Trap::Rejected(Error::Invalid);
        }
        #[cfg(feature = "lab")]
        let before = timer::now();
        #[cfg(feature = "lab")]
        let stop = turn.limit();
        let result = schedule::run(vm, space, f, &mut c.state, turn);
        #[cfg(feature = "lab")]
        if self.lab.profile == Profile::Init {
            let p = &mut self.lab.probe;
            let index = usize::from(space == quartz_core::hal::Space(4));
            p.dispatches[index] += 1;
            if matches!(result, Ok((_, _, false))) && f.vector == 48 {
                p.expired[index] += 1;
            }
            if index == 1 {
                p.last_child = (
                    f.vector,
                    stop.saturating_sub(before),
                    timer::now().saturating_sub(before),
                );
            }
        }
        #[cfg(feature = "lab")]
        if self.lab.profile == Profile::Rendezvous && result.is_ok() && f.vector == ring::SYSCALL {
            if matches!(handoff::fault(), 48 | 49) {
                if space == quartz_core::hal::Space(4) && f.rax == Syscall::IpcCall as u64 {
                    self.lab.probe.bench.record(f.rdx, f.r10)
                }
            } else {
                self.lab.probe.trap(space, f)
            }
        }
        match result {
            Err(e) => Trap::Rejected(e),
            Ok((_, _, true)) if f.vector == 48 => Trap::Interrupt,
            Ok(_) if f.vector == 48 => Trap::Expired,
            Ok(_) if f.vector == ring::SYSCALL => Trap::Call(f.rax, f.args()),
            Ok((address, _, _)) if f.cs & 3 == 3 && f.vector <= 255 => {
                Trap::Fault(quartz_core::task::Death::Fault {
                    address,
                    vector: f.vector as u8,
                    error: f.error,
                })
            }
            _ => Trap::Rejected(Error::Denied),
        }
    }
    fn make(&mut self, hw: &&'a mut User<'p>, launch: dispatch::Launch) -> Checked<Context<'a>> {
        let (frame, state) = match launch {
            dispatch::Launch::Worker {
                entry,
                argument,
                pair,
            } => {
                let mut f = ring::Frame::new(entry, pair.stack(), BOOT, pair.tls());
                f.rdx = argument;
                (f, xstate::State::worker(hw.cpu()?, pair))
            }
            dispatch::Launch::Child { entry, argument } => {
                let mut f = ring::Frame::new(entry, syscall::TOP, BOOT, TLS);
                f.rdx = argument;
                let state = xstate::State::packed(hw.cpu()?);
                #[cfg(feature = "lab")]
                let state = self.lab.inject(&mut f, state);
                (f, state)
            }
        };
        Ok(Context {
            frame,
            state,
            calls: Calls::default(),
            subject: self.trace.subject(),
        })
    }
    fn failure(&mut self, c: &Context<'a>, op: u64, error: Error) {
        self.trace
            .failure(c.subject, op, error, timer::trace_tick())
    }
    #[cfg(feature = "lab")]
    fn intercept(
        &mut self,
        vm: &Memory<'a, 'p>,
        caller: &Caller<'a>,
        c: &mut Context<'a>,
    ) -> Checked<bool> {
        self.lab.intercept(vm, caller, c)
    }
    fn observe(
        &mut self,
        n: Notice,
        _tasks: &mut Tasks<'a>,
        _caps: &mut Caps<'a, 'p>,
        _child: &Managed<'a, 'p>,
    ) -> Checked<()> {
        #[cfg(feature = "lab")]
        return self.lab.observe(n, _tasks, _caps, _child);
        #[cfg(not(feature = "lab"))]
        if let Notice::Exit(_, trap, _, _) = n
            && !matches!(trap,Trap::Call(_,args) if args[0]==0)
        {
            return Err(Error::Invalid);
        }
        #[cfg(not(feature = "lab"))]
        Ok(())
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
