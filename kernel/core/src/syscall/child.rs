#![forbid(unsafe_code)]
use super::*;
use crate::{
    mem::Charge,
    task::{Death, Lifecycle},
};
use quartz_abi::{
    Syscall as Op,
    task::{SUPERVISE, TERMINATE},
};
pub enum Event {
    Consumed(CapId),
    Denied,
    Repeat,
    Stale(CapId),
    Refused(Kind),
}
pub trait Observer<H: Platform> {
    fn event(&mut self, _: Event) {}
    fn begin(&mut self, _: &mut Caps<'_, H>, _: &Budget<'_>) {}
    fn wait(&mut self, _: &mut Caps<'_, H>, _: &Budget<'_>, _: [u64; 4], _: bool) {}
    fn reaped(&mut self, _: &mut Caps<'_, H>, _: &Budget<'_>, _: &Lifecycle) {}
}
impl<H: Platform> Observer<H> for () {}
pub struct Start {
    pub entry: u64,
    pub argument: u64,
    pub rights: Rights,
}

pub const TOP: u64 = 0x6000_0000;

pub struct Child<'a, 'm, H: Platform, E> {
    archive: &'m [u8],
    process: Option<ObjectId>,
    thread: Option<ObjectId>,
    grant: Option<CapId>,
    entry: u64,
    argument: u64,
    pub start: Option<Start>,
    supervised: bool,
    charge: Option<Charge<'a>>,
    life: Lifecycle,
    pub evidence: E,
    _platform: core::marker::PhantomData<fn(H)>,
}
impl<'a, 'm, H: Platform, E: Observer<H>> Child<'a, 'm, H, E> {
    pub fn new(archive: &'m [u8], evidence: E) -> Self {
        Self {
            archive,
            process: None,
            thread: None,
            grant: None,
            entry: 0,
            argument: 0,
            start: None,
            supervised: false,
            charge: None,
            life: Lifecycle::default(),
            evidence,
            _platform: core::marker::PhantomData,
        }
    }
    // The process and thread each have exactly one management handle. The
    // child receives only a separate WAIT reference to its process.
    fn authority(&self, caps: &Caps<'_, H>, id: CapId, required: Rights) -> Checked<Rights> {
        let cap = caps.inspect(0, id)?;
        if Some(cap.object) != self.process && Some(cap.object) != self.thread {
            return Err(Error::Denied);
        }
        cap.rights.require(required)?;
        Ok(cap.rights)
    }
    pub fn wait(&mut self, caps: &mut Caps<'_, H>, b: &Budget<'_>, raw: u64) -> Checked<[u64; 4]> {
        let rights = self.authority(caps, raw.try_into()?, Rights::WAIT)?;
        let report = self.life.wait(rights)?;
        self.evidence.wait(caps, b, report, self.life.terminal());
        Ok(report)
    }
    fn stop(&mut self, caps: &mut Caps<'a, H>, rights: Rights) -> Checked<()> {
        let reply = self.life.pending();
        self.life.stop(rights)?;
        if let Some(id) = reply {
            caps.close(0, id)?;
        }
        self.release(caps)
    }
    fn release(&mut self, caps: &mut Caps<'a, H>) -> Checked<()> {
        // Already back on the parent root. Neither the
        // exception stack nor any translation in this space can still be in use.
        let vm = &mut caps.store_mut().vm;
        if !vm.platform().active(LAB) {
            return Err(Error::Busy);
        }
        vm.clear_space(CHILD)?;
        caps.close(1, self.grant.take().ok_or(Error::Stale)?)?;
        self.charge = None;
        Ok(())
    }
    pub fn close(&mut self, caps: &mut Caps<'a, H>, b: &Budget<'_>, raw: u64) -> Checked<u64> {
        let id = CapId::try_from(raw)?;
        if self.life.pending() == Some(id) {
            // Abandoning the one-use supervisor handle defaults to termination.
            self.stop(caps, Rights::MANAGE)?;
            return Ok(0);
        }
        let object = caps.inspect(0, id)?.object;
        let process = Some(object) == self.process;
        let thread = Some(object) == self.thread;
        if (process || thread) && !self.life.terminal() {
            self.stop(caps, self.authority(caps, id, Rights::MANAGE)?)?;
        }
        caps.close(0, id)?;
        if process {
            self.process = None;
        }
        if thread {
            self.thread = None;
        }
        if (process || thread) && self.process.is_none() && self.thread.is_none() {
            let life = core::mem::take(&mut self.life);
            self.evidence.reaped(caps, b, &life);
            self.supervised = false;
            self.argument = 0;
        }
        Ok(0)
    }
    fn issue_reply(&self, caps: &mut Caps<'a, H>, b: &'a Budget<'a>) -> Checked<CapId> {
        let proc = self.process.ok_or(Error::Stale)?;
        let token = caps.store_mut().replies.insert(b, proc)?;
        let id = caps.grant(0, b, token, Rights::CALL);
        caps.store_mut().release(token);
        id
    }
    fn reply(&mut self, caps: &mut Caps<'a, H>, id: CapId, action: u64) -> Checked<u64> {
        let reply = caps.lookup(0, id, Kind::Reply, Rights::CALL)?;
        if action != TERMINATE {
            return Err(Error::Invalid);
        }
        let target = *caps.store_mut().replies.get(reply.object, Kind::Reply)?;
        if Some(target) != self.process {
            return Err(Error::Stale);
        }
        self.life.reply(id, reply.rights)?;
        caps.close(0, id)?;
        self.release(caps)?;
        self.evidence.event(Event::Consumed(id));
        Ok(0)
    }
    pub fn request(
        &mut self,
        caps: &mut Caps<'a, H>,
        b: &'a Budget<'a>,
        op: Op,
        args: [u64; 6],
    ) -> Checked<u64> {
        let id = CapId::try_from(args[0])?;
        match op {
            Op::ProcCreate => {
                let manager = caps.lookup(0, id, Kind::Process, Rights::MANAGE)?;
                if !*caps
                    .store_mut()
                    .processes
                    .get(manager.object, Kind::Process)?
                {
                    return Err(Error::Denied);
                }
                let budget = caps.lookup(0, args[1].try_into()?, Kind::Budget, Rights::MANAGE)?;
                if !core::ptr::eq(
                    *caps.store_mut().budget.get(budget.object, Kind::Budget)?,
                    b,
                ) {
                    return Err(Error::Denied);
                }
                if args[5] != Rights::WAIT.bits() {
                    self.evidence.event(Event::Denied);
                    return Err(Error::Denied);
                }
                if self.process.is_some() || self.thread.is_some() {
                    return Err(Error::Busy);
                }
                self.evidence.begin(caps, b);
                self.construct(caps, b, args)
            }
            Op::ThreadCreate => {
                let proc = caps.lookup(0, id, Kind::Process, Rights::MANAGE)?;
                if Some(proc.object) != self.process || args[1] != self.entry {
                    return Err(Error::Denied);
                }
                if self.thread.is_some() || self.life.terminal() {
                    return Err(Error::Busy);
                }
                if args[3] > SUPERVISE {
                    return Err(Error::Invalid);
                }
                let charge = b.charge(Cost {
                    threads: 1,
                    ..Cost::default()
                })?;
                let thread = caps.store_mut().threads.insert(b, proc.object)?;
                let result = caps.grant(0, b, thread, Rights::WAIT | Rights::MANAGE);
                caps.store_mut().release(thread);
                let handle = result?;
                self.charge = Some(charge);
                self.thread = Some(thread);
                self.argument = args[2];
                self.supervised = args[3] == SUPERVISE;
                Ok(handle.raw())
            }
            Op::ThreadStart => {
                let thread = caps.lookup(0, id, Kind::Thread, Rights::MANAGE)?;
                if Some(thread.object) != self.thread {
                    return Err(Error::Denied);
                }
                if let Err(e) = self.life.start(thread.rights) {
                    self.evidence.event(Event::Repeat);
                    return Err(e);
                }
                self.start = Some(Start {
                    entry: self.entry,
                    argument: self.argument,
                    rights: thread.rights,
                });
                Ok(0)
            }
            Op::TaskStop => {
                let rights = self.authority(caps, id, Rights::MANAGE)?;
                self.stop(caps, rights)?;
                Ok(0)
            }
            Op::FaultReply => {
                let result = self.reply(caps, id, args[1]);
                if result == Err(Error::Stale) {
                    self.evidence.event(Event::Stale(id));
                }
                result
            }
            _ => Err(Error::Unsupported),
        }
    }
    fn construct(
        &mut self,
        caps: &mut Caps<'a, H>,
        b: &'a Budget<'a>,
        args: [u64; 6],
    ) -> Checked<u64> {
        let [_, _, addr, count, entry, _] = args;
        if !(1..=8).contains(&count) {
            return Err(Error::Invalid);
        }
        let mut bytes = [0; 320];
        let snapshot = &mut bytes[..count as usize * 40];
        caps.store_mut()
            .vm
            .copy(b, LAB, addr, Buffer::FromUser(snapshot))?;
        let proc = caps.store_mut().processes.insert(b, false)?;
        let parent = caps.grant(0, b, proc, Rights::MANAGE | Rights::WAIT);
        caps.store_mut().release(proc);
        let parent = parent?;
        // Only the suspended process can receive this explicitly requested
        // construction grant. There is no ambient access to parent slots.
        let grant = match caps.grant(1, b, proc, Rights::WAIT) {
            Ok(id) => id,
            Err(e) => {
                caps.close(0, parent)?;
                return Err(e);
            }
        };
        let vm = &mut caps.store_mut().vm;
        let result = vm
            .platform()
            .switch(CHILD)
            .and_then(|()| self.load(vm, b, snapshot, entry, grant));
        vm.platform().switch(LAB).expect("restore parent root");
        if let Err(e) = result {
            vm.clear_space(CHILD)?;
            caps.close(1, grant)?;
            caps.close(0, parent)?;
            return Err(e);
        }
        self.process = Some(proc);
        self.grant = Some(grant);
        self.entry = entry;
        Ok(parent.raw())
    }
    fn load(
        &self,
        vm: &mut Memory<'a, H>,
        b: &'a Budget<'a>,
        snapshot: &[u8],
        entry: u64,
        grant: CapId,
    ) -> Checked<()> {
        let mut executable = false;
        for row in snapshot.as_chunks::<40>().0 {
            let [address, len, off, n, mode] = core::array::from_fn(|i| {
                u64::from_le_bytes(row[i * 8..i * 8 + 8].try_into().expect("word"))
            });
            let access = match mode {
                1 => Access::Read,
                3 => Access::ReadWrite,
                5 => Access::ReadExecute,
                _ => return Err(Error::Denied),
            };
            if address < PAGE
                || !address.is_multiple_of(PAGE)
                || n > len
                || len == 0
                || address.checked_add(len).ok_or(Error::Invalid)? > BOOT
            {
                return Err(Error::Invalid);
            }
            let data = self
                .archive
                .get(off as usize..off.checked_add(n).ok_or(Error::Invalid)? as usize)
                .ok_or(Error::Invalid)?;
            executable |= access == Access::ReadExecute && (address..address + n).contains(&entry);
            load_into(
                vm,
                b,
                CHILD,
                address,
                len.next_multiple_of(PAGE),
                data,
                access,
            )?;
        }
        if !executable {
            return Err(Error::Denied);
        }
        load_into(
            vm,
            b,
            CHILD,
            TOP - STACK_BYTES,
            STACK_BYTES,
            &[],
            Access::ReadWrite,
        )?;
        load_into(vm, b, CHILD, TLS, PAGE, &[], Access::ReadWrite)?;
        let mut boot = Bootstrap::new();
        boot.count = 1;
        boot.handles[0] = grant.raw();
        load_into(vm, b, CHILD, BOOT, PAGE, &boot.encode()?, Access::Read)?;
        if !vm.platform().unmapped(CHILD, STACK - PAGE) || !vm.platform().unmapped(CHILD, ARCHIVE) {
            return Err(Error::Denied);
        }
        Ok(())
    }
    pub fn complete(
        &mut self,
        caps: &mut Caps<'a, H>,
        b: &'a Budget<'a>,
        rights: Rights,
        result: Checked<Death>,
    ) -> Checked<()> {
        let death = match result {
            Ok(death) => death,
            Err(e) => {
                self.stop(caps, rights)?;
                return Err(e);
            }
        };
        // A full supervisor CSpace or exhausted budget must not leave a child
        // waiting forever for an undeliverable reply.
        let reply = if self.supervised && matches!(death, Death::Fault { .. }) {
            match self.issue_reply(caps, b) {
                Ok(id) => Some(id),
                Err(Error::Quota) => None,
                Err(e) => {
                    self.stop(caps, rights)?;
                    return Err(e);
                }
            }
        } else {
            None
        };
        self.life.finish(death, reply)?;
        if self.life.terminal() {
            self.release(caps)?;
        }
        Ok(())
    }

    pub fn syscall(&mut self, caps: &Caps<'a, H>, op: u64, arg: u64) -> Result<Death, Error> {
        match Op::try_from(op) {
            Ok(Op::ThreadExit) => Ok(Death::Exit(arg as u32)),
            Ok(Op::TaskStop) => Err(self.deny_child(caps, arg, Kind::Process)),
            Ok(Op::DeviceControl) => Err(self.deny_child(caps, arg, Kind::Device)),
            _ => Err(Error::Unsupported),
        }
    }
    fn deny_child(&mut self, caps: &Caps<'_, H>, raw: u64, kind: Kind) -> Error {
        let Ok(id) = CapId::try_from(raw) else {
            return Error::Invalid;
        };
        match caps.lookup(1, id, kind, Rights::MANAGE) {
            Err(e) => {
                if e == Error::Denied
                    && self.grant == Some(id)
                    && caps
                        .lookup(1, id, Kind::Process, Rights::WAIT)
                        .is_ok_and(|cap| {
                            Some(cap.object) == self.process && cap.rights == Rights::WAIT
                        })
                {
                    self.evidence.event(Event::Refused(kind));
                }
                e
            }
            Ok(_) => Error::Unsupported,
        }
    }
}
