//! Local thread operations. Hardware constructs register state only after
//! process authority, the entry and the entire private pair are validated.
use super::*;
use crate::{
    cap::References,
    hal::{Access, PAGE_BYTES as PAGE, Page},
    syscall::{Caps, Memory, Platform, STACK_BYTES, load_into},
};
use quartz_abi::{CapId, Rights, Syscall, task::PRIVATE_CONTEXT};
type Checked<T> = Result<T, Error>;

fn executable<H: Platform>(vm: &Memory<'_, H>, space: Space, entry: u64) -> Checked<()> {
    let page = Page::from_address(entry / PAGE * PAGE)?;
    if !vm.platform().active(space)
        || !vm
            .lookup(space, page)
            .is_some_and(|m| m.user && m.access == Access::ReadExecute)
    {
        return Err(Error::Denied);
    }
    Ok(())
}
fn remove<H: Platform>(vm: &mut Memory<'_, H>, space: Space, pair: ThreadLayout) {
    vm.retire_runtime(space, pair.stack() - STACK_BYTES, STACK_BYTES);
    vm.retire_runtime(space, pair.tls(), 2 * PAGE);
}

impl<'a, T, const N: usize> Registry<'a, T, N> {
    /// Trusted bootstrap only. The explicit, non-delegatable grant names
    /// exactly this process and its fixed runtime entry.
    pub fn grant_workers<H: Platform>(
        &mut self,
        id: ObjectId,
        caps: &mut Caps<'a, H>,
        entry: u64,
    ) -> Checked<CapId> {
        let process = self.thread(id)?.process;
        let c = self.processes.get_mut(process)?;
        if c.authority.is_some() {
            return Err(Error::Busy);
        }
        let object = caps.store_mut().processes.insert(c.budget, false)?;
        let handle = caps.grant(c.owner, c.budget, object, Rights::MANAGE);
        caps.store_mut().release(object);
        let handle = handle?;
        c.authority = Some((object, entry));
        Ok(handle)
    }
    fn create<H: Platform>(
        &mut self,
        caller: ObjectId,
        caps: &mut Caps<'a, H>,
        args: [u64; 6],
        make: impl FnOnce(&'a Budget<'a>, &H, ThreadLayout) -> Checked<T>,
    ) -> Checked<u64> {
        let c = self.caller(caller)?;
        let [raw, entry, _, flags, stack, tls] = args;
        if flags != PRIVATE_CONTEXT {
            return Err(Error::Invalid);
        }
        let pair = ThreadLayout::decode(stack, tls)?;
        let cap = caps.lookup(c.owner, raw.try_into()?, Kind::Process, Rights::MANAGE)?;
        if c.authority != Some((cap.object, entry)) {
            return Err(Error::Denied);
        }
        let (space, owner, b) = (c.space(), c.owner, c.budget);
        let vm = &mut caps.store_mut().vm;
        executable(vm, space, entry)?;
        for address in (stack - STACK_BYTES - PAGE..=stack)
            .step_by(PAGE as usize)
            .chain([tls - PAGE, tls, tls + PAGE, tls + 2 * PAGE])
        {
            if !vm.platform().unmapped(space, address) {
                return Err(Error::Busy);
            }
        }
        let context = make(b, vm.platform(), pair)?;
        let id = self.suspend_new(caller, pair, context)?;
        let result = (|| {
            let vm = &mut caps.store_mut().vm;
            load_into(
                vm,
                b,
                space,
                stack - STACK_BYTES,
                STACK_BYTES,
                &[],
                Access::ReadWrite,
            )?;
            load_into(vm, b, space, tls, 2 * PAGE, &[], Access::ReadWrite)?;
            let token = caps.store_mut().threads.insert(b, id)?;
            let grant = caps.grant(owner, b, token, Rights::MANAGE);
            caps.store_mut().release(token);
            grant.map(CapId::raw)
        })();
        if result.is_err() {
            self.abandon(id, caps)?;
        }
        result
    }
    fn abandon<H: Platform>(&mut self, id: ObjectId, caps: &mut Caps<'a, H>) -> Checked<()> {
        let t = self.thread(id)?;
        if t.started {
            return Err(Error::Busy);
        }
        self.ready.stop(t.slot)?;
        self.release_context(id, caps)?;
        self.reap(id)
    }
    /// Return None only when the ordinary syscall dispatcher owns the call.
    pub fn worker_call<H: Platform>(
        &mut self,
        caller: ObjectId,
        caps: &mut Caps<'a, H>,
        raw: u64,
        args: [u64; 6],
        make: impl FnOnce(&'a Budget<'a>, &H, ThreadLayout) -> Checked<T>,
    ) -> Option<Checked<u64>> {
        let op = Syscall::try_from(raw).ok()?;
        match op {
            Syscall::ThreadCreate => Some(self.create(caller, caps, args, make)),
            Syscall::ThreadStart | Syscall::CapClose => Some((|| {
                if args[1..] != [0; 5] {
                    return Err(Error::Invalid);
                }
                let c = self.caller(caller)?;
                let owner = c.owner;
                let handle = CapId::try_from(args[0])?;
                if op == Syscall::CapClose
                    && caps.inspect(owner, handle)?.object.kind() != Kind::Thread
                {
                    caps.close(owner, handle)?;
                    return Ok(0);
                }
                let token = caps.lookup(owner, handle, Kind::Thread, Rights::MANAGE)?;
                let target = *caps.store_mut().threads.get(token.object, Kind::Thread)?;
                if op == Syscall::CapClose {
                    if self.thread(target).is_ok_and(|t| !t.started) {
                        if self.thread(target)?.process != self.thread(caller)?.process {
                            return Err(Error::Denied);
                        }
                        self.abandon(target, caps)?;
                    }
                    caps.close(owner, handle)?;
                } else {
                    let (_, entry) = c.authority.ok_or(Error::Denied)?;
                    executable(&caps.store_mut().vm, c.space(), entry)?;
                    self.start(caller, target)?;
                }
                Ok(0)
            })()),
            _ => None,
        }
    }
    /// Cancel an admitted group between dispatches. The caller must
    /// retire its mappings and grants before reaping the final thread.
    pub fn stop_group(&mut self, id: ObjectId) -> Checked<()> {
        if self.ready.running() {
            return Err(Error::Busy);
        }
        self.ready.stop(self.thread(id)?.slot)?;
        self.fault_group(id)
    }
    /// A fault invalidates the whole process. The faulting thread is
    /// already stopped. Remove siblings from scheduling before dropping
    /// mappings and grants together in the caller's retirement path.
    pub fn fault_group(&mut self, id: ObjectId) -> Checked<()> {
        let process = self.thread(id)?.process;
        for sibling in self.slots.into_iter().flatten() {
            if sibling != id && self.thread(sibling)?.process == process {
                self.ready.stop(self.thread(sibling)?.slot)?;
                self.reap(sibling)?;
            }
        }
        Ok(())
    }
    /// Only after leaving the user stack. The last started thread also
    /// abandons suspended workers which no surviving caller can start.
    pub fn exiting<H: Platform>(&mut self, id: ObjectId, caps: &mut Caps<'a, H>) -> Checked<bool> {
        let process = self.thread(id)?.process;
        for &other in self.slots.iter().flatten() {
            let t = self.thread(other)?;
            if id != other && t.process == process && t.started {
                self.release_context(id, caps)?;
                return Ok(false);
            }
        }
        for other in self.slots.into_iter().flatten() {
            if id != other && self.thread(other)?.process == process {
                self.abandon(other, caps)?;
            }
        }
        Ok(true)
    }
    fn release_context<H: Platform>(&self, id: ObjectId, caps: &mut Caps<'a, H>) -> Checked<()> {
        let space = self.caller(id)?.space();
        let vm = &mut caps.store_mut().vm;
        if let Some(pair) = self.layout(id)? {
            remove(vm, space, pair)
        } else {
            use crate::syscall::{STACK, TLS};
            vm.retire_runtime(space, STACK - STACK_BYTES, STACK_BYTES);
            vm.retire_runtime(space, TLS, PAGE);
        }
        Ok(())
    }
}
