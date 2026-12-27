//! Initial address space construction while the user thread is suspended.
#![forbid(unsafe_code)]
use crate::{
    handoff::{self, State},
    mmu::user::{Setup, User},
    traps::entry,
};
use quartz_abi::{Error, Rights};
use quartz_core::{
    hal::{Access, PAGE_BYTES as PAGE},
    mem::{Budget, Cost, Pool},
    syscall::{CHILD, LAB, Platform},
};
type Checked<T> = core::result::Result<T, Error>;
type Trace = quartz_core::trace::Diagnostics<32>;
type Result<T> = core::result::Result<T, &'static str>;
#[cfg(feature = "lab")]
mod checks;
#[cfg(feature = "lab")]
use crate::serial;
#[cfg(feature = "lab")]
use checks::Evidence;
#[cfg(not(feature = "lab"))]
#[derive(Default)]
struct Evidence;
#[cfg(not(feature = "lab"))]
impl syscall::Observer<&mut User<'_>> for Evidence {}
use crate::traps::{ring, xstate};
use quartz_core::sched::{Band, CpuQuota, Scheduler, Switch};
#[cfg(feature = "lab")]
mod contexts;
mod schedule;
use quartz_abi::wire::Bootstrap;
#[cfg(feature = "lab")]
use quartz_abi::{CapId, Kind};
#[cfg(feature = "lab")]
use quartz_core::cap::References;
use quartz_core::{
    syscall::{self, ARCHIVE, BOOT, Inventory, SCRATCH, STACK, STACK_BYTES, TLS, TOP, load_into},
    task::Death,
};
pub(super) type Memory<'a, 'p> = syscall::Memory<'a, &'a mut User<'p>>;
type Caps<'a, 'p> = syscall::Caps<'a, &'a mut User<'p>>;
fn install<'a>(
    vm: &mut Memory<'a, '_>,
    b: &'a Budget<'a>,
    address: u64,
    bytes: u64,
    data: &[u8],
    access: Access,
) -> Checked<()> {
    load_into(vm, b, LAB, address, bytes, data, access)
}
fn launch<'a>(
    user: &'a mut User<'_>,
    pool: &'a Pool<'static>,
    b: &'a Budget<'a>,
    archive: &[u8],
    trace: &mut Trace,
    #[cfg(feature = "lab")] corrupt: Option<usize>,
) -> Checked<()> {
    let files = quartz_boot::archive::Archive::parse(archive).map_err(|_| Error::Invalid)?;
    let image = files.get("init").ok_or(Error::Invalid)?;
    let plan = orion_elf::plan(image, orion_elf::Machine::X86_64)?;
    #[cfg(feature = "lab")]
    let child_plan = orion_elf::plan(
        files.get("child").ok_or(Error::Invalid)?,
        orion_elf::Machine::X86_64,
    )?;
    #[cfg(feature = "lab")]
    let rows = child_plan.archive_rows(archive)?;
    let mut vm = Memory::new(pool, user);

    for s in plan.segments() {
        if s.address + s.bytes > BOOT {
            return Err(Error::Invalid);
        }
        install(
            &mut vm,
            b,
            s.address,
            s.pages() * PAGE,
            s.data,
            match s.access {
                orion_elf::Access::Read => Access::Read,
                orion_elf::Access::ReadWrite => Access::ReadWrite,
                orion_elf::Access::ReadExecute => Access::ReadExecute,
            },
        )?;
    }
    install(
        &mut vm,
        b,
        STACK - STACK_BYTES,
        STACK_BYTES,
        &[],
        Access::ReadWrite,
    )?;
    install(&mut vm, b, TLS, PAGE, &[], Access::ReadWrite)?;
    #[cfg(feature = "lab")]
    install(
        &mut vm,
        b,
        ARCHIVE,
        (archive.len() as u64).next_multiple_of(PAGE),
        archive,
        Access::Read,
    )?;
    for guard in [STACK - STACK_BYTES - PAGE, STACK, SCRATCH] {
        if !vm.platform().unmapped(LAB, guard) {
            return Err(Error::Denied);
        }
    }
    let mut parent = ring::Frame::new(plan.entry, STACK, BOOT, TLS);
    parent.rdx = u64::from(handoff::stage().saturating_sub(6));
    let mut kernel = Kernel {
        parent,
        state: Run::Parent,
        calls: syscall::Calls::default(),
        #[cfg(not(feature = "lab"))]
        child: syscall::Child::new(&[], Default::default()),
        #[cfg(feature = "lab")]
        child: syscall::Child::new(archive, Default::default())
            .with_plan(child_plan.entry, &rows[..child_plan.segments().len()]),
        caps: Caps::with_directory(Inventory::new(vm), b, 1)?,
    };
    let caps = &mut kernel.caps;
    #[cfg(feature = "lab")]
    {
        let budget = caps.store_mut().budget.insert(b, b)?;
        let space = caps.store_mut().space.insert(b, LAB)?;
        let mut boot = Bootstrap::new();
        boot.archive_base = ARCHIVE;
        boot.archive_size = archive.len() as u64;
        for (id, rights) in [(budget, Rights::MANAGE), (space, Rights::MAP)] {
            let cap = match caps.grant(0, b, id, rights) {
                Err(Error::Quota) if boot.count == 1 && b.used().slots == 1 => {
                    return Err(Error::Cancelled);
                }
                other => other?,
            };
            caps.store_mut().release(id);
            boot.handles[boot.count as usize] = cap.raw();
            boot.count += 1;
        }
        if handoff::stage() >= 6 {
            boot.ipc_page = TLS + PAGE;
            install(
                &mut caps.store_mut().vm,
                b,
                boot.ipc_page,
                PAGE,
                &[],
                Access::ReadWrite,
            )?;
            #[cfg(feature = "lab-log")]
            {
                let id = caps.store_mut().debug.insert(b, ())?;
                boot.handles[2] = caps.grant(0, b, id, Rights::WRITE)?.raw();
                caps.store_mut().release(id);
                boot.count += 1;
            }
        }
        #[cfg(feature = "lab")]
        if handoff::fault() == 18 {
            // Synthetic Ring 3 program. Read the typed SELF_WAIT handle from
            // bootstrap +32, attempt stop and device control, then exit 42.
            let sample = [
                // Clear TLS and argument before the single-word TaskStop.
                0x31, 0xf6, 0x31, 0xd2, 0x48, 0x8b, 0x5f, 0x20, 0x48, 0x89, 0xdf, 0xb8, 27, 0, 0, 0,
                0x0f, 0x05, 0x48, 0x89, 0xdf, 0xb8, 30, 0, 0, 0, 0x0f, 0x05, 0xbf, 42, 0, 0, 0,
                0xb8, 19, 0, 0, 0, 0x0f, 0x05, 0x0f, 0x0b,
            ];
            kernel.parent.rdx = 4;
            boot.handles[boot.count as usize] = syscall::sample_code(caps, b, &sample)?.raw();
            boot.count += 1;
        }
        if handoff::stage() >= 7 {
            let manager = caps.store_mut().processes.insert(b, true)?;
            boot.handles[boot.count as usize] = caps.grant(0, b, manager, Rights::MANAGE)?.raw();
            caps.store_mut().release(manager);
            boot.count += 1;
        }
        install(
            &mut caps.store_mut().vm,
            b,
            BOOT,
            PAGE,
            &boot.encode()?,
            Access::Read,
        )?;
        let expected = [
            Some((Kind::Budget, Rights::MANAGE)),
            Some((Kind::AddressSpace, Rights::MAP)),
            #[cfg(feature = "lab-log")]
            (handoff::stage() >= 6).then_some((Kind::Debug, Rights::WRITE)),
            #[cfg(feature = "lab")]
            (handoff::fault() == 18)
                .then_some((Kind::Vmo, Rights::READ | Rights::MAP | Rights::EXECUTE)),
            (handoff::stage() >= 7).then_some((Kind::Process, Rights::MANAGE)),
        ];
        let grants = expected.into_iter().flatten();
        if grants.clone().count() != boot.count as usize {
            return Err(Error::Denied);
        }
        for (raw, expected) in boot.handles.iter().zip(grants) {
            let cap = caps.inspect(0, CapId::try_from(*raw)?)?;
            if (cap.object.kind(), cap.rights) != expected || cap.badge.is_some() {
                return Err(Error::Denied);
            }
        }
        if b.used().slots != boot.count
            || caps
                .lookup(
                    0,
                    CapId::try_from(boot.handles[1])?,
                    Kind::AddressSpace,
                    Rights::MAP,
                )?
                .object
                != space
        {
            return Err(Error::Denied);
        }
    }
    #[cfg(not(feature = "lab"))]
    {
        if b.used().slots != 0 || !caps.store_mut().vm.platform().unmapped(LAB, ARCHIVE) {
            return Err(Error::Denied);
        }
        install(
            &mut caps.store_mut().vm,
            b,
            BOOT,
            PAGE,
            &Bootstrap::new().encode()?,
            Access::Read,
        )?;
    }
    if !cfg!(feature = "lab") || handoff::stage() >= 5 {
        kernel.dispatch(
            b,
            trace,
            #[cfg(feature = "lab")]
            corrupt,
        )?;
    }
    Ok(())
}
fn reply(f: &mut ring::Frame, status: u64, words: [u64; 4]) {
    f.rax = status;
    [f.rdi, f.rsi, f.rdx, f.r10] = words;
    f.r8 = 0;
    f.r9 = 0;
}
// Blocking saves data only. No syscall handler remains on the kernel stack
// when the dispatcher switches roots. The BSP runs one trap per iteration.
enum Run {
    Parent,
    BlockedOnChild {
        frame: ring::Frame,
        subject: quartz_core::trace::Subject,
        rights: Rights,
        remaining: u8,
    },
}
struct Kernel<'a, 'm, 'p> {
    caps: Caps<'a, 'p>,
    parent: ring::Frame,
    state: Run,
    calls: syscall::Calls,
    child: syscall::Child<'a, 'm, &'a mut User<'p>, Evidence>,
}
impl<'a> Kernel<'a, '_, '_> {
    fn dispatch(
        &mut self,
        b: &'a Budget<'a>,
        trace: &mut Trace,
        #[cfg(feature = "lab")] corrupt: Option<usize>,
    ) -> Checked<()> {
        let Self {
            caps,
            parent: f,
            state,
            calls,
            child: task,
        } = self;
        #[cfg(feature = "lab")]
        let (mut parked, mut resumed, mut traps) = (0, 0, 0);
        let mut pass = 0;
        let parent = trace.subject();
        let root = CpuQuota::new(20_000_000, 20_000_000)?;
        let parent_quota = root.child(10_000_000, 20_000_000)?;
        let child_quota = root.child(5_000_000, 20_000_000)?;
        let mut queue = Scheduler::<2>::new();
        queue.admit(0, b, &parent_quota, Band::Normal)?;
        queue.admit(1, b, &child_quota, Band::Normal)?;
        queue.park(1)?;
        let cpu = caps.store_mut().vm.platform().cpu()?;
        let mut parent_state = xstate::State::new(b, cpu)?;
        let mut child_state = xstate::State::new(b, cpu)?;
        #[cfg(feature = "lab")]
        if handoff::fault() < 19 {
            // M2 explicitly verifies the no-vector child policy (#NM).
            child_state.trap_vectors();
        }
        loop {
            if let Run::BlockedOnChild {
                frame,
                subject,
                rights,
                remaining,
            } = state
            {
                let outcome = if *remaining == 0 {
                    Err(Error::Quota)
                } else {
                    let vm = &caps.store_mut().vm;
                    schedule::run_single(&mut queue, 1, vm, CHILD, frame, &mut child_state)
                        .and_then(|address| {
                            *remaining -= 1;
                            #[cfg(feature = "lab")]
                            {
                                traps += 1;
                            }
                            if schedule::yielded(frame) {
                                return Ok(None);
                            }
                            if frame.vector != ring::SYSCALL {
                                if frame.cs & 3 != 3 {
                                    return Err(Error::Denied);
                                }
                                return Ok(Some(Death::Fault {
                                    vector: u8::try_from(frame.vector)
                                        .map_err(|_| Error::Invalid)?,
                                    address,
                                    error: frame.error,
                                }));
                            }
                            match task.syscall(caps, frame.rax, frame.args()) {
                                Ok(death) => Ok(Some(death)),
                                Err(status) => {
                                    trace.failure(
                                        *subject,
                                        frame.rax,
                                        status,
                                        crate::timer::trace_tick(),
                                    );
                                    reply(frame, status as u64, [0; 4]);
                                    Ok(None)
                                }
                            }
                        })
                };
                let result = match outcome {
                    Ok(None) => {
                        queue.service(1, queue.boundary(), crate::timer::now())?;
                        continue;
                    }
                    Ok(Some(death)) => Ok(death),
                    Err(e) => Err(e),
                };
                caps.store_mut()
                    .vm
                    .platform()
                    .switch(LAB)
                    .expect("restore parent root");
                if let Err(e) = task.complete(caps, b, *rights, result) {
                    trace.failure(
                        parent,
                        quartz_abi::Syscall::ThreadStart as u64,
                        e,
                        crate::timer::trace_tick(),
                    );
                    f.rax = e as u64;
                }
                queue.service(1, queue.boundary(), crate::timer::now())?;
                queue.park(1)?;
                queue.wake(0)?;
                *state = Run::Parent;
                #[cfg(feature = "lab")]
                {
                    resumed += 1;
                }
                continue;
            }
            if pass >= 192 {
                return Err(Error::Quota);
            }
            schedule::run_single(
                &mut queue,
                0,
                &caps.store_mut().vm,
                LAB,
                f,
                &mut parent_state,
            )?;
            if f.vector != ring::SYSCALL {
                return Err(Error::Invalid);
            }
            #[cfg(feature = "lab")]
            let handshake = pass == 0 || handoff::stage() < 6;
            #[cfg(not(feature = "lab"))]
            let handshake = false;
            if f.rax == quartz_abi::Syscall::ThreadExit as u64 && f.args()[1..] != [0; 5] {
                trace.failure(parent, f.rax, Error::Invalid, crate::timer::trace_tick());
                reply(f, Error::Invalid as u64, [0; 4]);
                queue.service(0, queue.boundary(), crate::timer::now())?;
                pass += 1;
                continue;
            }
            if !handshake && f.rax != quartz_abi::Syscall::ThreadExit as u64 {
                let result = calls.handle(caps, b, f.rax, f.args(), task);
                if let Ok(reason) = Error::try_from(result.status) {
                    trace.failure(parent, f.rax, reason, crate::timer::trace_tick());
                }
                reply(f, result.status, result.words);
                if let Some(start) = task.start.take() {
                    queue.park(0)?;
                    queue.wake(1)?;
                    child_state.reset();
                    let rights = start.rights;
                    let mut frame = ring::Frame::new(start.entry, TOP, BOOT, TLS);
                    frame.rdx = start.argument;
                    *state = Run::BlockedOnChild {
                        frame,
                        subject: trace.subject(),
                        rights,
                        remaining: 64,
                    };
                    #[cfg(feature = "lab")]
                    {
                        parked += 1;
                    }
                }
                queue.service(0, queue.boundary(), crate::timer::now())?;
                pass += 1;
                continue;
            }
            queue.service(0, queue.boundary(), crate::timer::now())?;
            #[cfg(not(feature = "lab"))]
            return if f.rdi == 0 {
                Ok(())
            } else {
                Err(Error::Invalid)
            };
            #[cfg(feature = "lab")]
            {
                let expected = if pass == 0 {
                    quartz_abi::Syscall::ClockRead
                } else {
                    quartz_abi::Syscall::ThreadExit
                };
                if f.vector != ring::SYSCALL || f.rdi != 0x33 || f.rax != expected as u64 {
                    return Err(Error::Invalid);
                }
                if pass > 0 {
                    if handoff::stage() >= 6 {
                        calls.check(&caps.store_mut().vm)?;
                        if handoff::stage() >= 7 {
                            task.evidence.check()?;
                            if handoff::fault() == 18 {
                                if (parked, resumed, traps) != (1, 1, 3) {
                                    return Err(Error::Invalid);
                                }
                                serial::line(format_args!(
                                    "[QZ:VMO-CHILD] typed wait denied exit=42 reclaimed"
                                ));
                            }
                            if handoff::stage() == 9 {
                                if (parked, resumed, traps) != (12, 12, 36) {
                                    return Err(Error::Invalid);
                                }
                                serial::line(format_args!(
                                    "[QZ:DISPATCH] parked={parked} resumed={resumed} child-traps={traps}"
                                ));
                            }
                        }
                    }
                    return Ok(());
                }
                reply(f, Error::Denied as u64, [0; 4]);
                if let Some(index) = corrupt {
                    let bad = f;
                    match index {
                        0 => bad.sp = 1 << 47,
                        1 => bad.pc = u64::MAX,
                        2 => bad.cs = 8,
                        3 => bad.ss = 16,
                        _ => bad.flags |= 0x3000,
                    }
                    return match entry::enter(&caps.store_mut().vm, LAB, bad, &mut parent_state) {
                        Err(Error::Invalid) => Err(Error::Cancelled),
                        _ => Err(Error::Denied),
                    };
                }
                pass += 1;
            }
        }
    }
}
const INIT_SLOTS: u64 = 128;
fn boot_budget(slots: u64) -> Result<Budget<'static>> {
    Budget::new(
        Cost {
            pages: 96,
            // Two dispatcher slots plus the child lifecycle reservation.
            threads: 3,
            objects: 32,
            tables: 384,
            slots,
            pinned: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .map_err(|_| "load budget")
}
pub(super) fn boot(setup: &mut Setup, pool: &Pool<'static>, state: &State) -> Result<()> {
    let bytes = state.archive;
    #[cfg(feature = "lab")]
    {
        let build = serial::build_id().ok_or("trace build id")?;
        let mut trace = Trace::new(build, 0);
        let baseline = pool.remaining();
        if matches!(handoff::fault(), 19..=22 | 24..=26) {
            let b = boot_budget(INIT_SLOTS)?;
            {
                let mut user = setup.bind(pool, &b).map_err(|_| "context tables")?;
                contexts::prove(&mut user, pool, &b).map_err(|_| "context isolation")?;
            }
            if b.used() != Cost::default() || pool.remaining() != baseline {
                return Err("context leak");
            }
        }
        if handoff::fault() == 23 {
            let b = boot_budget(INIT_SLOTS)?;
            {
                let mut user = setup.bind(pool, &b).map_err(|_| "scheduler tables")?;
                schedule::prove(&mut user, pool, &b)
                    .inspect_err(|e| serial::line(format_args!("[QZ:SCHED-ERR] {e:?}")))
                    .map_err(|_| "preemption")?;
            }
            if b.used() != Cost::default() || pool.remaining() != baseline {
                return Err("scheduler leak");
            }
        }
        let failures = if handoff::stage() >= 5 { 5 } else { 0 };
        for case in 0..=failures + 1 {
            let slots = if case == 0 { 1 } else { INIT_SLOTS };
            let corrupt = (1..=failures).contains(&case).then(|| case - 1);
            let b = boot_budget(slots)?;
            let mut user = setup.bind(pool, &b).map_err(|_| "table owner")?;
            let result = launch(&mut user, pool, &b, bytes, &mut trace, corrupt);
            if slots == 1 || corrupt.is_some() {
                // Fail at grant two or terminate a live task before returning from syscall one.
                if result != Err(Error::Cancelled) {
                    return Err("load fault injection");
                }
            } else {
                result.map_err(|_| "init load")?;
            }
            if pool.remaining() != baseline || b.used() != Cost::default() || user.has_init_leaf() {
                return Err("load leak");
            }
        }
        serial::line(format_args!(
            "[QZ:INIT] bss stack tls bootstrap grants rollback"
        ));
        if handoff::stage() >= 5 {
            serial::line(format_args!(
                "[QZ:RING3] cpl3 syscall resumed invalid-return stopped"
            ));
        }
        if handoff::stage() >= 6 {
            #[cfg(not(feature = "lab-log"))]
            serial::line(format_args!("[QZ:LOG] disabled"));
            serial::line(format_args!("[QZ:ABI] caps vmo invalid denied unsupported"));
        }
        if handoff::stage() >= 7 {
            serial::line(format_args!(
                "[QZ:CHILD] private-root explicit-grant started once"
            ));
        }
        if handoff::stage() >= 8 {
            serial::line(format_args!(
                "[QZ:EXIT] normal stopped guard stale-reply reclaimed"
            ));
        }
        if handoff::stage() == 9 {
            if !checks::denials(&trace, build) {
                return Err("missing denial trace");
            }
            serial::line(format_args!("[QZ:USER]"));
        }
        Ok(())
    }
    #[cfg(not(feature = "lab"))]
    {
        let b = boot_budget(INIT_SLOTS)?;
        let mut user = setup.bind(pool, &b).map_err(|_| "table owner")?;
        launch(&mut user, pool, &b, bytes, &mut Trace::new(0, 0)).map_err(|_| "init load")?;
        crate::serial::line(format_args!("[QZ:INIT] restricted exit=0"));
        Ok(())
    }
}
