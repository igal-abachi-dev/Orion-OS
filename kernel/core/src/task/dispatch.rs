//! Serialized dispatcher shared by the guest and host machines.
//! A trap fully unwinds before the next scheduling decision.
use super::{Death, Registry};
use crate::{
    hal::Space,
    mem::ObjectId,
    sched::{self, CpuQuota, Switch},
    syscall::{self, Calls, Caps, Child, Memory, Observer, Platform, events, ipc},
};
use quartz_abi::{Error, Syscall, task::ThreadLayout};
type Result<T> = core::result::Result<T, Error>;
#[derive(Clone, Copy)]
pub enum Trap {
    Expired,
    Interrupt,
    Call(u64, [u64; 6]),
    Fault(Death),
    Rejected(Error),
}
pub enum Launch {
    Worker {
        entry: u64,
        argument: u64,
        pair: ThreadLayout,
    },
    Child {
        entry: u64,
        argument: u64,
    },
}
pub trait Context {
    fn calls(&mut self) -> &mut Calls;
    fn complete(&mut self, status: u64, words: [u64; 6]);
    fn reply(&mut self, status: u64, words: [u64; 4]) {
        self.complete(status, [words[0], words[1], words[2], words[3], 0, 0])
    }
}
pub enum Notice {
    #[cfg(feature = "lab")]
    Selection(ObjectId, bool),
    #[cfg(feature = "lab")]
    Boosted(ObjectId),
    Drained,
    Idle(bool),
    Blocked(ObjectId, u64),
    Interrupt(ObjectId, bool),
    ChildTrap(Trap),
    Started,
    Completed,
    Stopped,
    Returned(ObjectId, u64, u64),
    Exit(ObjectId, Trap, bool, bool),
    Reaped(bool, bool),
}
pub trait Machine<'a, H: Platform, E: Observer<H>, T: Context, const N: usize> {
    fn now(&self) -> u64;
    fn direct(&self) -> bool {
        true
    }
    fn idle(&mut self, until: Option<u64>);
    fn enter(
        &mut self,
        vm: &mut Memory<'a, H>,
        space: Space,
        context: &mut T,
        turn: sched::Turn,
    ) -> Trap;
    fn make(&mut self, hardware: &H, launch: Launch) -> Result<T>;
    fn failure(&mut self, _: &T, _: u64, _: Error) {}
    fn intercept(&mut self, _: &Memory<'a, H>, _: &super::Caller<'a>, _: &mut T) -> Result<bool> {
        Ok(false)
    }
    fn observe(
        &mut self,
        _: Notice,
        _: &mut Registry<'a, T, N>,
        _: &mut Caps<'a, H>,
        _: &Child<'a, H, E>,
    ) -> Result<()> {
        Ok(())
    }
}
pub fn drive<'a, H: Platform, E: Observer<H>, T: Context, const N: usize>(
    tasks: &mut Registry<'a, T, N>,
    caps: &mut Caps<'a, H>,
    managed: &mut Child<'a, H, E>,
    cpu: &mut impl Machine<'a, H, E, T, N>,
    child_quota: Option<&'a CpuQuota<'a>>,
    mut live: usize,
) -> Result<()> {
    let mut pending = None;
    while live != 0 {
        ipc::drain(caps, tasks, || cpu.now())?;
        events::drain(
            caps,
            tasks,
            || cpu.now(),
            |context, result| {
                context.reply(
                    result.err().map_or(0, |e| e as u64),
                    result.unwrap_or([0; 4]),
                )
            },
        )?;
        cpu.observe(Notice::Drained, tasks, caps, managed)?;
        let next = sched::next_interrupt(events::next(caps), ipc::next(caps));
        let now = cpu.now();
        if !ipc::prepare(caps, tasks, now)? {
            continue;
        }
        let Some(dispatch) = tasks.select(now, cpu.direct())? else {
            cpu.observe(Notice::Idle(next.is_some()), tasks, caps, managed)?;
            cpu.idle(sched::next_interrupt(tasks.next_ready(now)?, next));
            continue;
        };
        let id = dispatch.thread;
        #[cfg(feature = "lab")]
        cpu.observe(Notice::Selection(id, dispatch.direct), tasks, caps, managed)?;
        #[cfg(feature = "lab")]
        if tasks.boosted(id)? {
            cpu.observe(Notice::Boosted(id), tasks, caps, managed)?;
        }
        let (caller, context) = tasks.context(id)?;
        let trap = cpu.enter(
            &mut caps.store_mut().vm,
            caller.space(),
            context,
            dispatch.slice.turn(next),
        );
        let exit = matches!(trap,Trap::Call(op,args) if op==Syscall::ThreadExit as u64 && args[1..]==[0;5]);
        let dead = exit || matches!(trap, Trap::Fault(_) | Trap::Rejected(_));
        let why = if dead {
            Switch::Exit
        } else if matches!(trap, Trap::Expired | Trap::Interrupt) {
            Switch::Expired
        } else {
            Switch::Yield
        };
        tasks.finish(cpu.now(), why)?;
        let supervised = pending.is_some_and(|(_, child, _)| child == id);
        if matches!(trap, Trap::Expired | Trap::Interrupt) {
            if matches!(trap, Trap::Interrupt) {
                cpu.observe(Notice::Interrupt(id, supervised), tasks, caps, managed)?;
            }
            tasks.service(id, cpu.now())?;
            continue;
        }
        if let Some((parent, child, rights)) = pending
            && child == id
        {
            cpu.observe(Notice::ChildTrap(trap), tasks, caps, managed)?;
            if dead {
                let outcome = match trap {
                    Trap::Fault(death) => Ok(death),
                    Trap::Rejected(e) => Err(e),
                    Trap::Call(op, args) => managed.syscall(caps, op, args),
                    Trap::Expired | Trap::Interrupt => return Err(Error::Invalid),
                };
                let parent = tasks.caller(parent)?;
                caps.store_mut().vm.platform().switch(parent.space())?;
                match outcome {
                    Ok(death) => managed.complete(caps, parent.budget(), rights, Ok(death))?,
                    Err(_) => managed.abandon(caps)?,
                }
                tasks.service(id, cpu.now())?;
                tasks.reap(id)?;
                pending = None;
                cpu.observe(Notice::Completed, tasks, caps, managed)?;
                continue;
            }
        }
        let (caller, context) = tasks.context(id)?;
        let manager = child_quota.is_some() && caller.owner() == 0;
        let payer = caller.budget();
        if manager && cpu.intercept(&caps.store_mut().vm, caller, context)? {
            tasks.service(id, cpu.now())?;
            continue;
        }
        if dead {
            if manager {
                managed.abandon(caps)?;
                if let Some((_, child, _)) = pending.take() {
                    tasks.stop_group(child)?;
                    tasks.reap(child)?;
                }
            }
            if !caps.store_mut().vm.platform().active(syscall::LAB) {
                caps.store_mut().vm.platform().switch(syscall::LAB)?;
            }
            let last = if exit {
                tasks.exiting(id, caps)?
            } else {
                tasks.fault_group(id)?;
                true
            };
            cpu.observe(Notice::Exit(id, trap, last, manager), tasks, caps, managed)?;
            if last {
                Calls::retire(caps, tasks.caller(id)?)?
            }
            tasks.service(id, cpu.now())?;
            tasks.reap(id)?;
            if last {
                cpu.observe(
                    Notice::Reaped(manager, payer.used() == Default::default()),
                    tasks,
                    caps,
                    managed,
                )?;
                live -= 1;
            }
            continue;
        }
        let Trap::Call(op, args) = trap else {
            return Err(Error::Invalid);
        };
        let now = cpu.now();
        // A deadline can pass between selection and syscall entry. Settle
        // expired calls before sampling endpoint readiness or matching.
        if ipc::next(caps).is_some_and(|d| d <= now) {
            tasks.partial_service(id, now)?;
            ipc::drain_at(caps, tasks, now, || cpu.now())?;
        }
        if tasks
            .completion_token(id, tasks.accounting_time(now))?
            .is_some()
            && !matches!(
                Syscall::try_from(op),
                Ok(Syscall::IpcReply | Syscall::IpcReplyRecv | Syscall::ThreadYield)
            )
        {
            tasks.context(id)?.1.complete(Error::Quota as u64, [0; 6]);
            tasks.service(id, cpu.now())?;
            continue;
        }
        if ipc::request(caps, tasks, id, op, args, now, supervised)? {
            tasks.service(id, cpu.now())?;
            continue;
        }
        if let Some(result) = events::request(caps, tasks.caller(id)?, id, op, args, now) {
            match result {
                Ok(None) => {
                    tasks.park(id)?;
                    cpu.observe(Notice::Blocked(id, args[2]), tasks, caps, managed)?;
                }
                value => tasks.context(id)?.1.reply(
                    value.err().map_or(0, |e| e as u64),
                    value.ok().flatten().unwrap_or([0; 4]),
                ),
            }
            tasks.service(id, cpu.now())?;
            continue;
        }
        let handled = if manager {
            None
        } else if supervised
            && matches!(
                Syscall::try_from(op),
                Ok(Syscall::TaskStop | Syscall::DeviceControl)
            )
        {
            Some(managed.syscall(caps, op, args).map(|_| 0))
        } else {
            tasks.worker_call(id, caps, op, args, |_, hw, pair| {
                cpu.make(
                    hw,
                    Launch::Worker {
                        entry: args[1],
                        argument: args[2],
                        pair,
                    },
                )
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
            None if manager => context
                .calls()
                .handle(caps, caller.budget(), op, args, managed),
            None => context.calls().local(caps, caller, op, args),
        };
        if let Ok(error) = Error::try_from(r.status) {
            cpu.failure(context, op, error)
        }
        context.reply(r.status, r.words);
        cpu.observe(Notice::Returned(id, op, r.status), tasks, caps, managed)?;
        if manager
            && !managed.running()
            && let Some((_, child, _)) = pending.take()
        {
            tasks.stop_group(child)?;
            tasks.reap(child)?;
            cpu.observe(Notice::Stopped, tasks, caps, managed)?;
        }
        if let Some(start) = managed.start.take() {
            let quota = child_quota.ok_or(Error::Denied)?;
            let admitted = cpu
                .make(
                    caps.store_mut().vm.platform(),
                    Launch::Child {
                        entry: start.entry,
                        argument: start.argument,
                    },
                )
                .and_then(|context| tasks.admit(payer, quota, context));
            match admitted {
                Ok(child) => {
                    if tasks.caller(child)?.owner() != 1 {
                        return Err(Error::Busy);
                    }
                    pending = Some((id, child, start.rights));
                    cpu.observe(Notice::Started, tasks, caps, managed)?;
                }
                Err(e) => {
                    let status = managed
                        .complete(caps, payer, start.rights, Err(e))
                        .err()
                        .unwrap_or(e);
                    let context = tasks.context(id)?.1;
                    cpu.failure(context, op, status);
                    context.reply(status as u64, [0; 4]);
                }
            }
        }
        tasks.service(id, cpu.now())?;
    }
    Ok(())
}
