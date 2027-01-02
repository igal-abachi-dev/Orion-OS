//! BSP process admission. The scheduling index is private to this registry.
//! Only generation-checked identities may cross a scheduling boundary.
use crate::{
    hal::Space,
    mem::{Budget, ObjectId, Slab},
    sched::{Band, CpuQuota, Scheduler, Switch},
};
use quartz_abi::{Error, Kind, task::ThreadLayout};

/// Borrowed only while the registry cannot reap or reuse the slot.
pub struct Caller<'a> {
    owner: usize,
    quota: &'a CpuQuota<'a>,
    authority: Option<(ObjectId, u64)>,
    budget: &'a Budget<'a>,
}
impl<'a> Caller<'a> {
    pub fn owner(&self) -> usize {
        self.owner
    }
    pub fn budget(&self) -> &'a Budget<'a> {
        self.budget
    }
    pub fn space(&self) -> Space {
        // Roots 1 and 2 are reserved by the boot adapter.
        Space(3 + self.owner as u64)
    }
}
struct Thread<T> {
    process: ObjectId,
    layout: Option<ThreadLayout>,
    slot: usize,
    started: bool,
    packet: [u8; quartz_abi::ipc::MAX],
    context: T,
}
pub struct Dispatch {
    pub direct: bool,
    pub thread: ObjectId,
    pub ns: u64,
    pub(super) slice: crate::sched::Slice,
}
mod workers;
pub struct Registry<'a, T, const N: usize> {
    hint: Option<(ObjectId, Option<u64>)>,
    processes: Slab<'a, Caller<'a>, N>,
    threads: Slab<'a, Thread<T>, N, 2>,
    ready: Scheduler<'a, N>,
    owners: [bool; N],
    recovery: Option<&'a Budget<'a>>,
    slots: [Option<ObjectId>; N],
}
impl<T, const N: usize> Default for Registry<'_, T, N> {
    fn default() -> Self {
        Self {
            processes: Slab::new(Kind::Process),
            threads: Slab::new(Kind::Thread),
            ready: Scheduler::new(),
            hint: None,
            owners: [false; N],
            recovery: None,
            slots: [None; N],
        }
    }
}
impl<'a, T, const N: usize> Registry<'a, T, N> {
    /// Reserve one slot for a trusted payer independent of other limits.
    /// The unused part of its own charge budget must also be provisioned.
    pub fn with_recovery(payer: &'a Budget<'a>) -> Self {
        Self {
            recovery: Some(payer),
            ..Self::default()
        }
    }
    /// Publish a runnable thread only after every resource has been charged.
    pub fn admit(
        &mut self,
        budget: &'a Budget<'a>,
        quota: &'a CpuQuota<'a>,
        context: T,
    ) -> Result<ObjectId, Error> {
        self.admit_at(budget, quota, context, Band::Normal)
    }
    /// Trusted admission only. Users cannot select a scheduling band.
    pub fn admit_at(
        &mut self,
        budget: &'a Budget<'a>,
        quota: &'a CpuQuota<'a>,
        context: T,
        band: Band,
    ) -> Result<ObjectId, Error> {
        let owner = self
            .owners
            .iter()
            .position(|&live| !live)
            .filter(|&i| i < 65536)
            .ok_or(Error::Quota)?;
        self.admit_owner(owner, budget, quota, context, band)
    }
    /// An empty foreground slot must not redirect a prebuilt child root.
    pub(super) fn admit_owner(
        &mut self,
        owner: usize,
        budget: &'a Budget<'a>,
        quota: &'a CpuQuota<'a>,
        context: T,
        band: Band,
    ) -> Result<ObjectId, Error> {
        if owner >= 65536 || self.owners.get(owner) != Some(&false) {
            return Err(Error::Quota);
        }
        let process = self.processes.insert(
            budget,
            Caller {
                owner,
                budget,
                quota,
                authority: None,
            },
        )?;
        match self.insert(process, None, context, band) {
            Ok(id) => {
                self.owners[owner] = true;
                Ok(id)
            }
            Err(e) => {
                self.processes.close(process)?;
                Err(e)
            }
        }
    }
    fn insert(
        &mut self,
        process: ObjectId,
        layout: Option<ThreadLayout>,
        context: T,
        band: Band,
    ) -> Result<ObjectId, Error> {
        let caller = self.processes.get(process, Kind::Process)?;
        let reserved = self
            .recovery
            .is_some_and(|b| core::ptr::eq(b, caller.budget));
        let ordinary = N.saturating_sub(usize::from(self.recovery.is_some()));
        let slot = if reserved && ordinary < N && self.slots[ordinary].is_none() {
            ordinary
        } else {
            self.slots[..ordinary]
                .iter()
                .position(Option::is_none)
                .ok_or(Error::Quota)?
        };
        // A payer cannot occupy the whole shared run queue, even by
        // creating more processes or leaving workers suspended.
        let mut used = 0;
        for &id in self.slots.iter().flatten() {
            if core::ptr::eq(self.caller(id)?.budget, caller.budget) {
                used += 1;
            }
        }
        if used >= N.div_ceil(2) {
            return Err(Error::Quota);
        }
        let thread = self.threads.insert(
            caller.budget,
            Thread {
                process,
                context,
                slot,
                layout,
                packet: [0; quartz_abi::ipc::MAX],
                started: layout.is_none(),
            },
        )?;
        if let Err(e) = self.ready.admit(slot, caller.budget, caller.quota, band) {
            self.threads.close(thread)?;
            return Err(e);
        }
        if layout.is_some() {
            self.ready.park(slot)?;
        }
        self.slots[slot] = Some(thread);
        Ok(thread)
    }
    fn thread(&self, id: ObjectId) -> Result<&Thread<T>, Error> {
        self.threads.get(id, Kind::Thread)
    }
    // One independently charged snapshot per admitted thread. No allocation on IPC.
    pub(crate) fn stash(
        &mut self,
        id: ObjectId,
        packet: &[u8; quartz_abi::ipc::MAX],
    ) -> Result<(), Error> {
        self.threads.get_mut(id)?.packet.copy_from_slice(packet);
        Ok(())
    }
    pub(crate) fn packet(&self, id: ObjectId) -> Result<&[u8; quartz_abi::ipc::MAX], Error> {
        Ok(&self.thread(id)?.packet)
    }
    pub fn caller(&self, id: ObjectId) -> Result<&Caller<'a>, Error> {
        self.processes.get(self.thread(id)?.process, Kind::Process)
    }
    pub fn layout(&self, id: ObjectId) -> Result<Option<ThreadLayout>, Error> {
        Ok(self.thread(id)?.layout)
    }
    pub fn suspend_new(
        &mut self,
        parent: ObjectId,
        layout: ThreadLayout,
        context: T,
    ) -> Result<ObjectId, Error> {
        let process = self.thread(parent)?.process;
        for &id in self.slots.iter().flatten() {
            let t = self.thread(id)?;
            if t.process == process && t.layout == Some(layout) {
                return Err(Error::Busy);
            }
        }
        self.processes.retain(process)?;
        let result = self.insert(process, Some(layout), context, Band::Normal);
        if result.is_err() {
            self.processes.close(process)?
        }
        result
    }
    pub fn start(&mut self, caller: ObjectId, target: ObjectId) -> Result<(), Error> {
        if self.thread(caller)?.process != self.thread(target)?.process {
            return Err(Error::Denied);
        }
        let t = self.threads.get_mut(target)?;
        if t.started {
            return Err(Error::Busy);
        }
        self.ready.wake(t.slot)?;
        t.started = true;
        Ok(())
    }
    pub fn last(&self, id: ObjectId) -> Result<bool, Error> {
        let process = self.thread(id)?.process;
        for &other in self.slots.iter().flatten() {
            if other != id && self.thread(other)?.process == process {
                return Ok(false);
            }
        }
        Ok(true)
    }
    pub fn context(&mut self, id: ObjectId) -> Result<(&Caller<'a>, &mut T), Error> {
        let t = self.threads.get_mut(id)?;
        Ok((
            self.processes.get(t.process, Kind::Process)?,
            &mut t.context,
        ))
    }
    #[cfg(feature = "lab")]
    pub(crate) fn boosted(&self, id: ObjectId) -> Result<bool, Error> {
        self.ready.boosted(self.thread(id)?.slot)
    }
    pub fn pick(&mut self, now: u64) -> Result<Option<Dispatch>, Error> {
        self.select(now, false)
    }
    pub(crate) fn suggest(&mut self, id: ObjectId, key: Option<u64>) {
        self.hint = Some((id, key));
    }
    pub fn select(&mut self, now: u64, allow: bool) -> Result<Option<Dispatch>, Error> {
        let hint = self
            .hint
            .take()
            .filter(|_| allow)
            .and_then(|(id, key)| self.thread(id).ok().map(|t| (t.slot, key)));
        let (slice, direct) = self.ready.select(now, hint)?;
        let Some(slice) = slice else {
            return Ok(None);
        };
        let thread = self.slots[slice.id].ok_or(Error::Stale)?;
        Ok(Some(Dispatch {
            direct,
            thread,
            ns: slice.ns,
            slice,
        }))
    }
    pub fn finish(&mut self, now: u64, why: Switch) -> Result<(), Error> {
        self.ready.finish(now, why)
    }
    pub fn park(&mut self, id: ObjectId) -> Result<(), Error> {
        self.ready.park(self.thread(id)?.slot)
    }
    pub fn wake(&mut self, id: ObjectId) -> Result<(), Error> {
        let thread = self.thread(id)?;
        if !thread.started {
            return Err(Error::Denied);
        }
        self.ready.wake(thread.slot)
    }
    pub fn next_ready(&self, now: u64) -> Result<Option<u64>, Error> {
        self.ready.next_ready(now)
    }
    /// Wait completion begins after idle, independent of the previous trap.
    pub fn deferred(&mut self, id: ObjectId, begin: u64, end: u64) -> Result<(), Error> {
        self.ready.service(self.thread(id)?.slot, begin, end)
    }
    pub fn service(&mut self, id: ObjectId, now: u64) -> Result<(), Error> {
        let slot = self.thread(id)?.slot;
        self.ready.served(slot, now)?;
        self.ready.funding(slot, None)
    }
    pub(crate) fn partial_service(&mut self, id: ObjectId, now: u64) -> Result<(), Error> {
        self.ready.served(self.thread(id)?.slot, now)
    }
    pub(crate) fn base(&self, thread: ObjectId) -> Result<(Band, &'a CpuQuota<'a>), Error> {
        self.ready.base(self.thread(thread)?.slot)
    }
    /// Deferred wake debits may be newer than the fixed matching cutoff.
    pub(crate) fn accounting_time(&self, cutoff: u64) -> u64 {
        cutoff.max(self.ready.boundary())
    }
    pub(crate) fn completion_token(
        &self,
        thread: ObjectId,
        now: u64,
    ) -> Result<Option<u64>, Error> {
        self.ready.completion_token(self.thread(thread)?.slot, now)
    }
    pub(crate) fn clear_funding(&mut self) -> Result<(), Error> {
        for (i, t) in self.slots.iter().enumerate() {
            if t.is_some() {
                self.ready.funding(i, None)?;
            }
        }
        Ok(())
    }
    pub(crate) fn fund(
        &mut self,
        thread: ObjectId,
        loan: crate::sched::Loan<'a>,
    ) -> Result<(), Error> {
        self.ready.funding(self.thread(thread)?.slot, Some(loan))
    }
    pub(crate) fn sole(&self, owner: usize) -> Option<ObjectId> {
        let mut live = self.slots.iter().flatten().copied().filter(|&id| {
            self.caller(id).is_ok_and(|c| c.owner() == owner)
                && self.thread(id).is_ok_and(|t| t.started)
        });
        let first = live.next()?;
        live.next().is_none().then_some(first)
    }
    /// The caller must detach mappings and close the CSpace before slot reuse.
    pub fn reap(&mut self, id: ObjectId) -> Result<(), Error> {
        let process = self.threads.get(id, Kind::Thread)?.process;
        let owner = self.processes.get(process, Kind::Process)?.owner;
        let slot = self.thread(id)?.slot;
        let last = self.last(id)?;
        self.ready.reap(slot)?;
        self.threads.close(id)?;
        self.processes.close(process)?;
        self.slots[slot] = None;
        if last {
            self.owners[owner] = false;
        }
        Ok(())
    }
}

#[cfg(feature = "lab")]
pub struct Snapshot {
    pub task: u64,
    pub state: &'static str,
    pub wait: &'static str,
    pub peer: u64,
    pub cost: crate::mem::Cost,
}
#[cfg(feature = "lab")]
impl<'a, T, const N: usize> Registry<'a, T, N> {
    /// Aggregate billed time for the current live threads.
    pub fn cpu_ns(&self) -> Result<u64, Error> {
        self.slots.iter().flatten().try_fold(0u64, |n, &id| {
            Ok(n.saturating_add(self.ready.spent(self.thread(id)?.slot)?))
        })
    }
    /// Lab watchdog. Only aggregate scheduling facts, no addresses or handles.
    pub fn watchdog(&self, now: u64) -> [(usize, usize, u64); 2] {
        let mut result = [(0, 0, 0); 2];
        for id in self.slots.iter().flatten() {
            if let Ok(c) = self.caller(*id)
                && let Some(row) = result.get_mut(c.owner())
                && let Ok(t) = self.thread(*id)
            {
                row.0 += 1;
                row.1 += usize::from(self.ready.state(t.slot) == Ok("ready"));
                row.2 = c.quota.slice(now).unwrap_or_default();
            }
        }
        result
    }
    pub fn inspect<H: crate::syscall::Platform>(
        &self,
        caps: &mut crate::syscall::Caps<'a, H>,
        owner: usize,
        grant: quartz_abi::CapId,
        thread: ObjectId,
    ) -> Result<Snapshot, Error> {
        let payer = self.caller(thread)?.budget();
        let (wait, peer) = crate::syscall::inspect_wait(caps, owner, grant, payer, thread)?;
        Ok(Snapshot {
            task: thread.label(),
            state: self.ready.state(self.thread(thread)?.slot)?,
            wait,
            peer,
            cost: payer.used(),
        })
    }
}
