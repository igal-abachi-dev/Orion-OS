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
type Tasks<'a> = Registry<'a, Context<'a>, 8>;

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
    for guard in [STACK - STACK_BYTES - PAGE, STACK, SCRATCH, ARCHIVE] {
        if !vm.platform().unmapped(space, guard) {
            return Err(Error::Denied);
        }
    }
    Ok(())
}

pub(super) fn start(setup: &mut Setup, pool: &Pool<'static>, archive: &[u8]) -> Checked<()> {
    let baseline = pool.remaining();
    let files = quartz_boot::archive::Archive::parse(archive).map_err(|_| Error::Invalid)?;
    let image = orion_elf::plan(
        files.get("init").ok_or(Error::Invalid)?,
        orion_elf::Machine::X86_64,
    )?;
    let supervisor = boot_budget(INIT_SLOTS).map_err(|_| Error::Quota)?;
    let parent = CpuQuota::new(20_000_000, 20_000_000)?;
    let banks = [
        boot_budget(INIT_SLOTS).map_err(|_| Error::Quota)?,
        #[cfg(feature = "lab")]
        boot_budget(INIT_SLOTS).map_err(|_| Error::Quota)?,
    ];
    let quotas = [
        parent.child(10_000_000, 20_000_000)?,
        #[cfg(feature = "lab")]
        parent.child(10_000_000, 20_000_000)?,
    ];
    let result = {
        let mut user = setup.bind(pool, &supervisor)?;
        let result = launch_group(&mut user, pool, &supervisor, &banks, &quotas, &image);
        user.cleanup()?;
        result
    };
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
    image: &orion_elf::Plan<'_>,
) -> Checked<()> {
    if banks.is_empty() || banks.len() > 8 || banks.len() != quotas.len() {
        return Err(Error::Invalid);
    }
    #[cfg(feature = "lab")]
    let build = serial::build_id().ok_or(Error::Invalid)?;
    #[cfg(not(feature = "lab"))]
    let build = 0;
    let mut trace = Trace::new(build, 0);
    let mut tasks = Tasks::default();
    let mut ids = [None; 8];
    for ((b, q), slot) in banks.iter().zip(quotas).zip(&mut ids) {
        let context = Context {
            frame: ring::Frame::new(image.entry, STACK, BOOT, TLS),
            state: xstate::State::new(b, user.cpu()?)?,
            calls: Calls::default(),
            subject: trace.subject(),
        };
        let id = tasks.admit(b, q, context)?;
        let caller = tasks.context(id)?.0;
        user.attach(caller.space(), b)?;
        *slot = Some(id);
    }
    let mut caps = Caps::with_directory(Inventory::new(Memory::new(pool, user)), supervisor, 1)?;
    #[cfg(feature = "lab")]
    let mut probe = Probe::default();
    for id in ids.into_iter().flatten() {
        let (caller, _context) = tasks.context(id)?;
        #[cfg(feature = "lab")]
        let boot = probe.bootstrap(&mut caps, caller, &mut _context.frame)?;
        #[cfg(not(feature = "lab"))]
        let boot = {
            if caller.budget().used().slots != 0 {
                return Err(Error::Denied);
            }
            Bootstrap::new()
        };
        populate(&mut caps.store_mut().vm, caller, image, &boot)?;
    }
    let mut live = banks.len();
    while live != 0 {
        let now = timer::now();
        let Some(dispatch) = tasks.pick(now)? else {
            timer::idle_until(tasks.next_ready(now)?.ok_or(Error::NotReady)?);
            continue;
        };
        let id = dispatch.thread;
        let (caller, context) = tasks.context(id)?;
        let f = &mut context.frame;
        let result = schedule::run(
            &caps.store_mut().vm,
            caller.space(),
            f,
            &mut context.state,
            dispatch.ns,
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
        let (caller, context) = tasks.context(id)?;
        #[cfg(feature = "lab")]
        let payer = caller.budget();
        let f = &mut context.frame;
        if dead {
            caps.store_mut().vm.platform().switch(LAB)?;
            Calls::retire(&mut caps, caller)?;
            #[cfg(feature = "lab")]
            probe.death(caller.owner(), f, exit, result.is_ok())?;
            #[cfg(not(feature = "lab"))]
            if !exit || f.rdi != 0 {
                return Err(Error::Invalid);
            }
        } else if syscall {
            let op = f.rax;
            let r = if op == Syscall::ThreadExit as u64 {
                syscall::Reply {
                    status: Error::Invalid as u64,
                    words: [0; 4],
                }
            } else {
                context.calls.local(&mut caps, caller, op, f.args())
            };
            if let Ok(error) = Error::try_from(r.status) {
                trace.failure(context.subject, op, error, timer::trace_tick());
            }
            #[cfg(feature = "lab")]
            probe.observe(caller.owner(), op, r.status)?;
            reply(f, r.status, r.words);
        }
        tasks.service(id, timer::now())?;
        if dead {
            tasks.reap(id)?;
            #[cfg(feature = "lab")]
            if payer.used() != Cost::default() {
                return Err(Error::Busy);
            }
            live -= 1;
        }
    }
    #[cfg(feature = "lab")]
    if trace.count(Some(Syscall::CapClose), Error::Denied) != 1 {
        return Err(Error::Invalid);
    }
    Ok(())
}

#[cfg(feature = "lab")]
#[derive(Default)]
struct Probe {
    foreign: u64,
    denied: bool,
    progress: [usize; 2],
    fault: Option<usize>,
    closed: bool,
}
#[cfg(feature = "lab")]
impl Probe {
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
