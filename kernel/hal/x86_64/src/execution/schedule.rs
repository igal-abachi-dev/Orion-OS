//! Common timed Ring 3 dispatch. No syscall or interrupt continuation
//! remains live when the next address space is selected.
use super::*;
use crate::timer;
use quartz_core::hal::Space;
#[cfg(feature = "lab")]
use quartz_core::sched::{Slice, yield_request};

#[cfg(feature = "lab")]
fn pick<const N: usize>(queue: &mut Scheduler<'_, N>) -> Checked<Slice> {
    loop {
        let now = timer::now();
        if let Some(slice) = queue.pick(now)? {
            return Ok(slice);
        }
        timer::idle_until(queue.next_ready(now)?.ok_or(Error::NotReady)?);
    }
}
pub(super) fn run(
    vm: &mut Memory<'_, '_>,
    space: Space,
    f: &mut ring::Frame,
    state: &mut xstate::State<'_>,
    turn: quartz_core::sched::Turn,
) -> Checked<(u64, bool, bool)> {
    vm.platform().switch(space)?;
    vm.publish_clock(space, timer::now())?;
    let stop = turn.start(timer::now());
    resume(vm, space, f, state, stop)
}
pub(super) fn resume(
    vm: &mut Memory<'_, '_>,
    space: Space,
    f: &mut ring::Frame,
    state: &mut xstate::State<'_>,
    stop: u64,
) -> Checked<(u64, bool, bool)> {
    f.flags |= 1 << 9;
    let mut spurious = false;
    loop {
        // A pending interrupt belongs to the new turn only when its
        // absolute stop time has arrived. Never mint another quantum.
        let Some(ns) = quartz_core::sched::remaining(stop, timer::now()) else {
            // No hardware IRQ was taken. In particular there is no EOI.
            f.vector = 48;
            f.error = 0;
            return Ok((0, spurious, false));
        };
        timer::arm(ns);
        let trap = entry::enter(vm, space, f, state);
        let fired = trap.is_ok() && f.vector == 48;
        timer::disarm(fired.then_some(f.error));
        let address = trap?;
        if fired {
            f.error = 0;
        }
        if f.vector == 255 {
            spurious = true;
        }
        #[cfg(feature = "lab")]
        if fired && timer::now() < stop {
            EARLY.store(true, core::sync::atomic::Ordering::Relaxed);
        }
        if !(fired || f.vector == 255)
            || quartz_core::sched::remaining(stop, timer::now()).is_none()
        {
            if f.vector == 255 {
                f.vector = 48;
                f.error = 0;
            }
            return Ok((address, spurious, fired));
        }
        vm.publish_clock(space, timer::now())?;
    }
}
#[cfg(feature = "lab")]
pub(super) fn yielded(f: &mut ring::Frame) -> bool {
    if f.vector != ring::SYSCALL || f.rax != quartz_abi::Syscall::ThreadYield as u64 {
        return false;
    }
    let status = yield_request(f.args()).err().map_or(0, |e| e as u64);
    reply(f, status, [0; 4]);
    true
}
#[cfg(feature = "lab")]
pub(super) fn prove<'a>(
    user: &'a mut User<'_>,
    pool: &'a Pool<'static>,
    b: &'a Budget<'a>,
) -> Checked<()> {
    let mut vm = Memory::new(pool, user);
    let mut frames = [ring::Frame::new(0x400000, STACK, 0, 0); 2];
    let cpu = vm.platform().cpu()?;
    let mut states = [xstate::State::new(b, cpu)?, xstate::State::new(b, cpu)?];
    let root = CpuQuota::new(20_000_000, 20_000_000)?;
    let quotas = [
        root.child(5_000_000, 20_000_000)?,
        root.child(5_000_000, 20_000_000)?,
    ];
    let mut queue = Scheduler::<2>::new();
    let spaces = [LAB, CHILD];
    for (i, space) in spaces.into_iter().enumerate() {
        queue.admit(i, b, &quotas[i], Band::Normal)?;
        vm.platform().switch(space)?;
        // First task spins without any syscall. Second yields once then spins.
        // int 255 / mov eax,87 / syscall / inc rbx / jmp -5
        let code = [
            0xcd, 0xff, 0xb8, 87, 0, 0, 0, 0x0f, 0x05, 0x48, 0xff, 0xc3, 0xeb, 0xfb,
        ];
        if i == 0 {
            frames[i].pc += 9;
        }
        load_into(
            &mut vm,
            b,
            space,
            0x400000,
            PAGE,
            &code,
            Access::ReadExecute,
        )?;
        load_into(
            &mut vm,
            b,
            space,
            quartz_abi::time::PAGE,
            PAGE,
            &[],
            Access::Read,
        )?;
        for address in [STACK - PAGE, TLS] {
            load_into(&mut vm, b, space, address, PAGE, &[], Access::ReadWrite)?;
        }
    }
    if queue.configure(0, Rights::WAIT, [1, 40, 3, 1, 1]) != Err(Error::Denied)
        || queue.configure(0, Rights::MANAGE, [1, 40, 3, 1, 1]) != Err(Error::Denied)
    {
        return Err(Error::Denied);
    }
    let mut irq = [0u32; 2];
    let mut yields = 0;
    let mut spurious = false;
    let mut blocked = 0;
    while irq[0] + irq[1] < 32 {
        let slice = pick(&mut queue)?;
        let i = slice.id;
        let f = &mut frames[i];
        let (_, stray, fired) = run(&mut vm, spaces[i], f, &mut states[i], slice.turn(None))?;
        spurious |= stray;

        let why = if f.vector == 48 {
            // A pre-entry expiry also returns vector 48. Only count an
            // actual user interrupt towards the hardware proof.
            irq[i] += u32::from(fired);
            if fired && i == 1 && blocked == 0 && irq[i] >= 3 {
                Switch::Block
            } else {
                Switch::Expired
            }
        } else if i == 1 && yielded(f) && f.rax == 0 && yields == 0 {
            yields += 1;
            Switch::Yield
        } else {
            return Err(Error::Invalid);
        };
        queue.finish(timer::now(), why)?;
        if why == Switch::Block {
            blocked = queue.spent(1)?;
        } else if blocked != 0 && blocked != u64::MAX {
            if i != 0 || queue.spent(1)? != blocked {
                return Err(Error::Invalid);
            }
            queue.wake(1)?;
            blocked = u64::MAX;
        }
    }
    if irq.iter().any(|&n| n < 4)
        || !spurious
        || yields != 1
        || blocked != u64::MAX
        || frames.iter().any(|f| f.rbx == 0)
        || !timer::check_watchdog()
    {
        return Err(Error::Invalid);
    }
    queue.stop(1)?;
    if queue.wake(1) != Err(Error::Stale) || pick(&mut queue)?.id != 0 {
        return Err(Error::Invalid);
    }
    queue.finish(timer::now(), Switch::Exit)?;
    if queue.pick(timer::now())?.is_some() {
        return Err(Error::Invalid);
    }
    let until = timer::now().saturating_add(100_000);
    while timer::now() < until {
        timer::idle_until(until);
    }
    vm.platform().switch(LAB)?;
    serial::line(format_args!(
        "[QZ:SCHED] preempt=32 workers=2 yield blocked stopped idle watchdog spurious"
    ));
    Ok(())
}

#[cfg(feature = "lab")]
pub(super) static EARLY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
