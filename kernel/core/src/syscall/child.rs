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
mod build;
use build::{Construction, publish};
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

pub struct Child<'a, H: Platform, E> {
    pub(super) parent: Space,
    target: Space,
    pub(crate) owner: usize,
    pub(crate) service: Option<(&'a Budget<'a>, &'a crate::sched::CpuQuota<'a>)>,
    pub(super) named: bool,
    pub(crate) sealed: bool,
    manifest: Option<[u64; 21]>,
    process: Option<ObjectId>,
    bound: Option<&'a Budget<'a>>,
    thread: Option<ObjectId>,
    grant: Option<CapId>,
    entry: u64,
    argument: u64,
    pub start: Option<Start>,
    supervised: bool,
    reserved_reply: Option<CapId>,
    charge: Option<Charge<'a>>,
    life: Lifecycle,
    pub evidence: E,
    _platform: core::marker::PhantomData<fn(H)>,
}
impl<'a, H: Platform, E: Observer<H>> Child<'a, H, E> {
    pub fn new(evidence: E) -> Self {
        Self {
            parent: LAB,
            target: CHILD,
            owner: 1,
            service: None,
            named: false,
            sealed: false,
            manifest: None,
            process: None,
            bound: None,
            thread: None,
            grant: None,
            entry: 0,
            argument: 0,
            start: None,
            supervised: false,
            reserved_reply: None,
            charge: None,
            life: Lifecycle::default(),
            evidence,
            _platform: core::marker::PhantomData,
        }
    }
    /// Bind the two private registry roots before publishing any authority.
    pub fn in_registry(evidence: E) -> Self {
        Self {
            parent: Space(3),
            target: Space(4),
            ..Self::new(evidence)
        }
    }
    /// Install a private child root and independently budgeted service slot.
    /// The scheduler, never a user register, supplies the owner and budget.
    pub fn service_slot(
        &mut self,
        owner: usize,
        budget: &'a Budget<'a>,
        quota: &'a crate::sched::CpuQuota<'a>,
    ) -> Checked<()> {
        if !(1..=2).contains(&owner)
            || self.bound.is_some()
            || self.service.is_some()
            || self.parent != Space(3)
        {
            return Err(Error::Invalid);
        }
        self.target = Space(3 + owner as u64);
        self.owner = owner;
        self.service = Some((budget, quota));
        Ok(())
    }
    pub(crate) fn addresses(&self, caps: &mut Caps<'a, H>, op: u64, args: [u64; 6]) -> bool {
        let creating = op == Op::ProcCreateEmpty as u64;
        let Ok(id) = CapId::try_from(args[usize::from(creating)]) else {
            return false;
        };
        let Ok(cap) = caps.inspect(0, id) else {
            return false;
        };
        if creating {
            return self.service.is_some_and(|(b, _)| {
                caps.store_mut()
                    .budget
                    .get(cap.object, Kind::Budget)
                    .is_ok_and(|target| core::ptr::eq(*target, b))
            });
        }
        self.process == Some(cap.object)
            || self.thread == Some(cap.object)
            || self.reserved_reply == Some(id)
            || self.life.pending() == Some(id)
    }
    /// Constrain the boot manager to the exact sealed layout, including
    /// handle generations. Compare the private snapshot before any effect.
    pub fn bind_manifest(&mut self, words: [u64; 21]) {
        self.manifest = Some(words);
    }
    pub fn inherit_manifest(&mut self, primary: &Self) {
        self.manifest = primary.manifest;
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
        let report = self.life.deliver(rights)?;
        self.evidence.wait(caps, b, report, self.life.terminal());
        Ok(report)
    }
    fn stop(&mut self, caps: &mut Caps<'a, H>, rights: Rights) -> Checked<()> {
        if !caps.store_mut().vm.platform().active(self.parent) {
            return Err(Error::Busy);
        }
        let reply = self.life.pending();
        self.life.stop(rights)?;
        if let Some(id) = reply {
            caps.close(0, id)?;
        }
        self.release(caps);
        Ok(())
    }
    pub fn running(&self) -> bool {
        self.life.running()
    }
    /// The parent root must still be active. Revoke a pending start,
    /// running task or unanswered fault before releasing the parent.
    pub fn abandon(&mut self, caps: &mut Caps<'a, H>) -> Checked<()> {
        if self.bound.is_some() && !self.life.terminal() {
            self.stop(caps, Rights::MANAGE)?;
        }
        Ok(())
    }
    fn release(&mut self, caps: &mut Caps<'a, H>) {
        // All terminal transitions preflight the parent root. Discard an
        // unconsumed dispatch frame before returning its resources.
        self.start = None;
        caps.store_mut().vm.retire_space(self.target);
        // The child may already have closed SELF_WAIT. Drain only live
        // slots in its own namespace after mapping invalidation.
        self.grant = None;
        if self.entry != 0 {
            ipc::retire(caps, self.owner);
            events::retire(caps, self.owner);
            caps.close_owner(self.owner);
        } else {
            caps.collect_lineage();
        }
        if let Some(id) = self.reserved_reply.take() {
            caps.close(0, id).expect("exclusive reserved reply");
        }
        self.charge = None;
    }
    pub fn close(&mut self, caps: &mut Caps<'a, H>, b: &Budget<'_>, raw: u64) -> Checked<u64> {
        let id = CapId::try_from(raw)?;
        if self.reserved_reply == Some(id) {
            return Err(Error::Stale);
        }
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
            self.entry = 0;
            self.bound = None;
            self.argument = 0;
        }
        Ok(0)
    }
    pub(super) fn published_reply(&self) -> Option<CapId> {
        self.life.pending()
    }
    fn issue_reply(&self, caps: &mut Caps<'a, H>, b: &'a Budget<'a>) -> Checked<CapId> {
        let proc = self.process.ok_or(Error::Stale)?;
        let token = caps.store_mut().replies.insert(b, proc)?;
        publish(caps, b, token, Rights::CALL)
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
        if !caps.store_mut().vm.platform().active(self.parent) {
            return Err(Error::Busy);
        }
        self.life.reply(id, reply.rights)?;
        caps.close(0, id)?;
        self.release(caps);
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
        if op == Op::ProcCreate {
            return Err(Error::Unsupported);
        }
        let id = CapId::try_from(args[0])?;
        if self.bound.is_some_and(|owner| !core::ptr::eq(owner, b)) {
            return Err(Error::Denied);
        }
        match op {
            Op::ProcLoad => {
                if (!self.named && args[3..] != [0; 3]) || args[5] != 0 {
                    return Err(Error::Invalid);
                }
                let proc = caps.lookup(0, id, Kind::Process, Rights::MANAGE)?;
                if self.bound.is_none() || Some(proc.object) != self.process {
                    return Err(Error::Denied);
                }
                if self.entry != 0 || self.life.terminal() {
                    return Err(Error::Busy);
                }
                if !(88..=quartz_abi::launch::MAX as u64).contains(&args[2]) {
                    return Err(Error::Invalid);
                }
                let mut buf = [0; quartz_abi::launch::MAX];
                let bytes = &mut buf[..args[2] as usize];
                caps.store_mut()
                    .vm
                    .copy(b, self.parent, args[1], Buffer::FromUser(bytes))?;
                let image = quartz_abi::launch::Image::decode(bytes).inspect_err(|&e| {
                    if e == Error::Denied {
                        self.evidence.event(Event::Denied)
                    }
                })?;
                if self.manifest.as_ref().is_some_and(|expected| {
                    !bytes
                        .iter()
                        .copied()
                        .eq(expected.iter().flat_map(|v| v.to_le_bytes()))
                }) {
                    self.evidence.event(Event::Denied);
                    return Err(Error::Denied);
                }
                let offers = if self.named {
                    let n = usize::try_from(args[4]).map_err(|_| Error::Invalid)?;
                    if !(1..=4).contains(&n) {
                        return Err(Error::Invalid);
                    }
                    let mut bytes = [0; 96];
                    let rows = &mut bytes[..n * 24];
                    caps.store_mut()
                        .vm
                        .copy(b, self.parent, args[3], Buffer::FromUser(rows))?;
                    Some(quartz_abi::launch::Offers::decode(rows, n)?)
                } else {
                    None
                };
                let payer = self.service.map_or(b, |p| p.0);
                self.grant = Construction::begin(caps, self.parent, self.target, self.owner)?
                    .load(b, proc, &image, payer, offers)?;
                self.entry = image.entry;
                Ok(0)
            }
            Op::ProcCreateEmpty => {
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
                    self.service.map_or(b, |p| p.0),
                ) {
                    return Err(Error::Denied);
                }
                if self.sealed {
                    return Err(Error::Denied);
                }
                let named = self.service.is_some()
                    && args[2] == quartz_abi::launch::MAJOR
                    && args[3] == quartz_abi::launch::NAMED;
                if !named {
                    quartz_abi::launch::negotiate(args[2], args[3])?;
                }
                if args[4..] != [0, 0] {
                    return Err(Error::Invalid);
                }
                if self.process.is_some() || self.thread.is_some() {
                    return Err(Error::Busy);
                }
                self.evidence.begin(caps, b);
                let proc = caps.store_mut().processes.insert(b, false)?;
                let parent = publish(caps, b, proc, Rights::MANAGE | Rights::WAIT)?;
                self.named = named;
                self.process = Some(proc);
                self.bound = Some(b);
                Ok(parent.raw())
            }
            Op::ThreadCreate => {
                let proc = caps.lookup(0, id, Kind::Process, Rights::MANAGE)?;
                if Some(proc.object) != self.process || self.entry == 0 || args[1] != self.entry {
                    return Err(Error::Denied);
                }
                if self.thread.is_some() || self.life.terminal() {
                    return Err(Error::Busy);
                }
                let flags = args[3] & !quartz_abi::task::PRIVATE_CONTEXT;
                let explicit = args[3] != flags;
                // Only the pair privately allocated by Construction::runtime
                // belongs to this suspended thread. No caller-chosen alias.
                if (explicit && (args[4] != TOP || args[5] != TLS))
                    || (!explicit && args[4..] != [0; 2])
                    || flags > SUPERVISE
                {
                    return Err(Error::Invalid);
                }
                let charge = self.service.map_or(b, |s| s.0).charge(Cost {
                    threads: 1,
                    ..Cost::default()
                })?;
                let thread = caps.store_mut().threads.insert(b, proc.object)?;
                let handle = publish(caps, b, thread, Rights::WAIT | Rights::MANAGE)?;
                self.charge = Some(charge);
                self.thread = Some(thread);
                self.argument = args[2];
                self.supervised = flags == SUPERVISE;
                Ok(handle.raw())
            }
            Op::ThreadStart => {
                let thread = caps.lookup(0, id, Kind::Thread, Rights::MANAGE)?;
                if Some(thread.object) != self.thread {
                    return Err(Error::Denied);
                }
                if self.bound.is_some() && !self.life.terminal() && self.life.pending().is_none() {
                    let pc = Page::from_address(self.entry / PAGE * PAGE)?;
                    if !caps
                        .store_mut()
                        .vm
                        .lookup(self.target, pc)
                        .is_some_and(|m| m.user && m.access == Access::ReadExecute)
                    {
                        return Err(Error::Denied);
                    }
                }
                if let Err(e) = self.life.start(thread.rights) {
                    self.evidence.event(Event::Repeat);
                    return Err(e);
                }
                // Reserve before dispatch, while the supervisor is still
                // being admitted. Only TaskWait can deliver this token.
                if self.supervised {
                    self.reserved_reply = match self.issue_reply(caps, b) {
                        Ok(token) => Some(token),
                        // Preserve the v0 fallback to immediate teardown.
                        Err(Error::Quota) => None,
                        Err(e) => {
                            self.life = Lifecycle::default();
                            return Err(e);
                        }
                    };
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
    pub fn complete(
        &mut self,
        caps: &mut Caps<'a, H>,
        _b: &'a Budget<'a>,
        rights: Rights,
        result: Checked<Death>,
    ) -> Checked<()> {
        rights.require(Rights::MANAGE)?;
        if !self.life.running() || !caps.store_mut().vm.platform().active(self.parent) {
            return Err(Error::Busy);
        }
        self.start = None;
        let death = match result {
            Ok(death) => death,
            Err(e) => {
                self.stop(caps, rights)?;
                return Err(e);
            }
        };
        let reply = if matches!(death, Death::Fault { .. }) {
            self.reserved_reply.take()
        } else {
            None
        };
        self.life.finish(death, reply)?;
        // The fault token lives in the supervisor namespace. Release
        // dead receivers now, before the supervisor can wait on them.
        if self.life.terminal() || self.service.is_some() {
            self.release(caps);
        }
        Ok(())
    }

    pub fn syscall(&mut self, caps: &Caps<'a, H>, op: u64, args: [u64; 6]) -> Result<Death, Error> {
        let arg = args[0];
        match Op::try_from(op) {
            Ok(Op::ThreadExit | Op::TaskStop | Op::DeviceControl) if args[1..] != [0; 5] => {
                Err(Error::Invalid)
            }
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
        match caps.lookup(self.owner, id, kind, Rights::MANAGE) {
            Err(e) => {
                if e == Error::Denied
                    && self.grant == Some(id)
                    && caps
                        .lookup(self.owner, id, Kind::Process, Rights::WAIT)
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
