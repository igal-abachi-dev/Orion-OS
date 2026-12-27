//! BSP process admission. The scheduling index is private to this registry.
//! Only generation-checked identities may cross a scheduling boundary.
use crate::{
    hal::Space,
    mem::{Budget, ObjectId, Slab},
    sched::{Band, CpuQuota, Scheduler, Switch},
};
use quartz_abi::{Error, Kind};

#[derive(Clone, Copy)]
pub struct Caller<'a> {
    owner: usize,
    budget: &'a Budget<'a>,
}
impl<'a> Caller<'a> {
    pub fn owner(self) -> usize {
        self.owner
    }
    pub fn budget(self) -> &'a Budget<'a> {
        self.budget
    }
    pub fn space(self) -> Space {
        // Slots 1 and 2 belong to the legacy boot fixtures.
        Space(3 + self.owner as u64)
    }
}
struct Thread<T> {
    process: ObjectId,
    context: T,
}
pub struct Dispatch {
    pub thread: ObjectId,
    pub ns: u64,
}
pub struct Registry<'a, T, const N: usize> {
    processes: Slab<'a, Caller<'a>, N>,
    threads: Slab<'a, Thread<T>, N>,
    ready: Scheduler<'a, N>,
    slots: [Option<ObjectId>; N],
}
impl<T, const N: usize> Default for Registry<'_, T, N> {
    fn default() -> Self {
        Self {
            processes: Slab::new(Kind::Process),
            threads: Slab::new(Kind::Thread),
            ready: Scheduler::new(),
            slots: [None; N],
        }
    }
}
impl<'a, T, const N: usize> Registry<'a, T, N> {
    /// Publish a runnable thread only after every resource has been charged.
    pub fn admit(
        &mut self,
        budget: &'a Budget<'a>,
        quota: &'a CpuQuota<'a>,
        context: T,
    ) -> Result<ObjectId, Error> {
        let owner = self
            .slots
            .iter()
            .position(Option::is_none)
            .filter(|&index| index < 65536)
            .ok_or(Error::Quota)?;
        let process = self.processes.insert(budget, Caller { owner, budget })?;
        let thread = match self.threads.insert(budget, Thread { process, context }) {
            Ok(id) => id,
            Err(e) => {
                self.processes.close(process)?;
                return Err(e);
            }
        };
        if let Err(e) = self.ready.admit(owner, budget, quota, Band::Normal) {
            self.threads.close(thread)?;
            self.processes.close(process)?;
            return Err(e);
        }
        self.slots[owner] = Some(thread);
        Ok(thread)
    }
    pub fn context(&mut self, id: ObjectId) -> Result<(Caller<'a>, &mut T), Error> {
        let t = self.threads.get_mut(id)?;
        Ok((
            *self.processes.get(t.process, Kind::Process)?,
            &mut t.context,
        ))
    }
    pub fn pick(&mut self, now: u64) -> Result<Option<Dispatch>, Error> {
        let Some(slice) = self.ready.pick(now)? else {
            return Ok(None);
        };
        let thread = self.slots[slice.id].ok_or(Error::Stale)?;
        Ok(Some(Dispatch {
            thread,
            ns: slice.ns,
        }))
    }
    pub fn finish(&mut self, now: u64, why: Switch) -> Result<(), Error> {
        self.ready.finish(now, why)
    }
    /// The caller must detach mappings and close the CSpace before slot reuse.
    pub fn reap(&mut self, id: ObjectId) -> Result<(), Error> {
        let process = self.threads.get(id, Kind::Thread)?.process;
        let owner = self.processes.get(process, Kind::Process)?.owner;
        self.ready.reap(owner)?;
        self.threads.close(id)?;
        self.processes.close(process)?;
        self.slots[owner] = None;
        Ok(())
    }
}
