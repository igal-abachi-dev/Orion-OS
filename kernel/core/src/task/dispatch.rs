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
    live: usize,
) -> Result<()> {
    drive_group(
        tasks,
        caps,
        core::slice::from_mut(managed),
        cpu,
        child_quota,
        live,
    )
}

/// Service slots bind an independent CSpace, root and admission budget.
/// A stop closes every matching admission gate before cancelling any task.
fn stop_tree<'a, H: Platform, E: Observer<H>>(
    children: &mut [Child<'a, H, E>],
    caps: &mut Caps<'a, H>,
    raw: u64,
    supervisor: &crate::mem::Budget<'_>,
) -> Result<u64> {
    use quartz_abi::{Kind, Rights};
    let object = caps
        .lookup(0, raw.try_into()?, Kind::Budget, Rights::MANAGE)?
        .object;
    let scope = *caps.store_mut().budget.get(object, Kind::Budget)?;
    if supervisor.under(scope) {
        return Err(Error::Denied);
    }
    let mut covered = false;
    for c in children.iter_mut() {
        if c.service.is_some_and(|(b, _)| b.under(scope)) {
            c.sealed = true;
            covered = true;
        }
    }
    if !covered {
        return Err(Error::Denied);
    }
    scope.close_admission();
    for c in children.iter_mut() {
        if c.service.is_some_and(|(b, _)| b.under(scope)) {
            c.abandon(caps)?;
        }
    }
    Ok(0)
}

pub fn drive_group<'a, H: Platform, E: Observer<H>, T: Context, const N: usize>(
    tasks: &mut Registry<'a, T, N>,
    caps: &mut Caps<'a, H>,
    children: &mut [Child<'a, H, E>],
    cpu: &mut impl Machine<'a, H, E, T, N>,
    child_quota: Option<&'a CpuQuota<'a>>,
    mut live: usize,
) -> Result<()> {
    if !(1..=2).contains(&children.len())
        || children.iter().enumerate().any(|(i, c)| c.owner != i + 1)
    {
        return Err(Error::Invalid);
    }
    let mut pending: [Option<(ObjectId, ObjectId, quartz_abi::Rights)>; 2] = [None; 2];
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
        cpu.observe(Notice::Drained, tasks, caps, &children[0])?;
        let next = sched::next_interrupt(events::next(caps), ipc::next(caps));
        let now = cpu.now();
        if !ipc::prepare(caps, tasks, now)? {
            continue;
        }
        let Some(dispatch) = tasks.select(now, cpu.direct())? else {
            cpu.observe(Notice::Idle(next.is_some()), tasks, caps, &children[0])?;
            cpu.idle(sched::next_interrupt(tasks.next_ready(now)?, next));
            continue;
        };
        let id = dispatch.thread;
        #[cfg(feature = "lab")]
        cpu.observe(
            Notice::Selection(id, dispatch.direct),
            tasks,
            caps,
            &children[0],
        )?;
        #[cfg(feature = "lab")]
        if tasks.boosted(id)? {
            cpu.observe(Notice::Boosted(id), tasks, caps, &children[0])?;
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
        let slot = pending
            .iter()
            .position(|row| row.is_some_and(|(_, child, _)| child == id));
        let supervised = slot.is_some();
        if matches!(trap, Trap::Expired | Trap::Interrupt) {
            if matches!(trap, Trap::Interrupt) {
                cpu.observe(Notice::Interrupt(id, supervised), tasks, caps, &children[0])?;
            }
            tasks.service(id, cpu.now())?;
            continue;
        }
        if let Some(index) = slot
            && let Some((parent, _, rights)) = pending[index]
        {
            cpu.observe(Notice::ChildTrap(trap), tasks, caps, &children[0])?;
            if dead {
                let managed = &mut children[index];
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
                pending[index] = None;
                cpu.observe(Notice::Completed, tasks, caps, &children[0])?;
                continue;
            }
        }
        let (caller, context) = tasks.context(id)?;
        let manager =
            (child_quota.is_some() || children[0].service.is_some()) && caller.owner() == 0;
        let payer = caller.budget();
        if manager && cpu.intercept(&caps.store_mut().vm, caller, context)? {
            tasks.service(id, cpu.now())?;
            continue;
        }
        if dead {
            if manager {
                for (record, slot) in children.iter_mut().zip(&mut pending) {
                    record.abandon(caps)?;
                    if let Some((_, child, _)) = slot.take() {
                        tasks.stop_group(child)?;
                        tasks.reap(child)?;
                    }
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
            cpu.observe(
                Notice::Exit(id, trap, last, manager),
                tasks,
                caps,
                &children[0],
            )?;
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
                    &children[0],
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
                    cpu.observe(Notice::Blocked(id, args[2]), tasks, caps, &children[0])?;
                }
                value => tasks.context(id)?.1.reply(
                    value.err().map_or(0, |e| e as u64),
                    value.ok().flatten().unwrap_or([0; 4]),
                ),
            }
            tasks.service(id, cpu.now())?;
            continue;
        }
        let index = if manager {
            children
                .iter()
                .position(|c| c.addresses(caps, op, args))
                .unwrap_or(0)
        } else {
            slot.unwrap_or(0)
        };
        let handled = if manager
            && op == Syscall::TaskStop as u64
            && quartz_abi::CapId::try_from(args[0])
                .ok()
                .and_then(|h| caps.inspect(0, h).ok())
                .is_some_and(|c| c.object.kind() == quartz_abi::Kind::Budget)
        {
            Some(if args[1..] == [0; 5] {
                stop_tree(children, caps, args[0], payer)
            } else {
                Err(Error::Invalid)
            })
        } else if manager {
            None
        } else if supervised
            && matches!(
                Syscall::try_from(op),
                Ok(Syscall::TaskStop | Syscall::DeviceControl)
            )
        {
            Some(children[index].syscall(caps, op, args).map(|_| 0))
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
            None if manager => {
                context
                    .calls()
                    .handle(caps, caller.budget(), op, args, &mut children[index])
            }
            None => context.calls().local(caps, caller, op, args),
        };
        if let Ok(error) = Error::try_from(r.status) {
            cpu.failure(context, op, error)
        }
        context.reply(r.status, r.words);
        cpu.observe(
            Notice::Returned(id, op, r.status),
            tasks,
            caps,
            &children[0],
        )?;
        if manager {
            for (record, row) in children.iter().zip(&mut pending) {
                if !record.running()
                    && let Some((_, child, _)) = row.take()
                {
                    tasks.stop_group(child)?;
                    tasks.reap(child)?;
                    cpu.observe(Notice::Stopped, tasks, caps, record)?;
                }
            }
        }
        let managed = &mut children[index];
        if let Some(start) = managed.start.take() {
            let (payer, quota) = managed
                .service
                .or_else(|| child_quota.map(|q| (payer, q)))
                .ok_or(Error::Denied)?;
            let admitted = cpu
                .make(
                    caps.store_mut().vm.platform(),
                    Launch::Child {
                        entry: start.entry,
                        argument: start.argument,
                    },
                )
                .and_then(|context| {
                    tasks.admit_owner(
                        managed.owner,
                        payer,
                        quota,
                        context,
                        crate::sched::Band::Normal,
                    )
                });
            match admitted {
                Ok(child) => {
                    pending[index] = Some((id, child, start.rights));
                    cpu.observe(Notice::Started, tasks, caps, &children[0])?;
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
