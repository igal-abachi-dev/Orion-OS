//! Portable ABI v0 policy. The dispatcher supplies the caller and active machine.
#![forbid(unsafe_code)]
use crate::{
    cap::{CSpaces, References},
    hal::{Access, Buffer, Frames, PAGE_BYTES as PAGE, Page, Space, UserAccess},
    mem::{Budget, Cost, ObjectId, Slab},
    vm::{MapGrant, Vm},
};
use quartz_abi::{CapId, Error, Kind, Rights};
mod calls;
mod child;
pub mod events;
pub mod ipc;
pub use calls::{Calls, Reply};
pub use child::{Child, Event, Observer, Start, TOP};
type Checked<T> = Result<T, Error>;
pub const LAB: Space = Space(1);
pub const CHILD: Space = Space(2);
pub trait Platform: Frames + UserAccess + crate::hal::RevokeTranslation {
    fn active(&self, space: Space) -> bool;
    fn switch(&self, space: Space) -> Checked<()>;
    fn unmapped(&self, space: Space, address: u64) -> bool;
    fn debug(&self, text: &str);
    fn publish_clock(&mut self, _space: Space, _m: crate::hal::Mapping, _now: u64) -> Checked<()> {
        Err(Error::Unsupported)
    }
}
pub const SCRATCH: u64 = 0x200_0000;
pub const ARCHIVE: u64 = 0x100_0000;
pub const BOOT: u64 = 0x800000;
pub const TLS: u64 = BOOT + PAGE;
pub const STACK: u64 = 0x7000_0000;
pub const STACK_BYTES: u64 = 16 * PAGE;
// Small const limits remain available for exhaustion fixtures.
const GROW: usize = usize::MAX;
pub type Memory<'a, H> = Vm<'a, 'static, H, GROW, GROW, GROW>;

pub struct Inventory<'a, H: Platform> {
    queue: ipc::Queue<'a>,
    signals: events::Signals<'a>,
    pub budget: Slab<'a, &'a Budget<'a>, GROW>,
    pub space: Slab<'a, Space, GROW>,
    pub processes: Slab<'a, bool, GROW>,
    pub threads: Slab<'a, ObjectId, GROW>,
    pub replies: Slab<'a, ObjectId, GROW>,
    pub factory: Slab<'a, (), 1>,
    pub debug: Slab<'a, Option<&'a Budget<'a>>, GROW>,
    pub vm: Memory<'a, H>,
}
impl<H: Platform> References for Inventory<'_, H> {
    fn handle(&mut self, owner: usize, cap: crate::cap::Resolved, opening: bool) {
        if !opening && matches!(cap.object.kind(), Kind::Endpoint | Kind::Vmo | Kind::Event) {
            self.queue.closed(cap)
        }
        self.signals.handle(owner, cap, opening)
    }
    fn revoke_waits(&mut self, branch: crate::cap::Branch<'_>) {
        self.queue.revoke(branch);
        self.signals.revoke(branch)
    }
    fn retired_wait(&mut self) -> Option<crate::cap::LineageHold> {
        self.signals.retired().or_else(|| {
            let hold = self.queue.retired()?;
            self.release(hold.snapshot().object);
            Some(hold)
        })
    }
    fn acquire(&mut self, id: ObjectId) -> Checked<()> {
        match id.kind() {
            Kind::Event | Kind::WaitSet => self.signals.retain(id),
            Kind::Endpoint => self.signals.endpoints.retain(id),
            Kind::Budget => self.budget.retain(id),
            Kind::AddressSpace => self.space.retain(id),
            Kind::CodeFactory => self.factory.retain(id),
            Kind::Debug => self.debug.retain(id),
            Kind::Process => self.processes.retain(id),
            Kind::Thread => self.threads.retain(id),
            Kind::Reply => self.replies.retain(id),
            Kind::Vmo => self.vm.retain(id),
            _ => Err(Error::Denied),
        }
    }
    fn retired_mapping(&mut self) -> Option<[crate::cap::Resolved; 2]> {
        self.vm.retired_mapping()
    }
    fn retains_issuer(&self, issuer: crate::cap::Issuer) -> bool {
        self.vm.retains_issuer(issuer)
    }
    fn release(&mut self, id: ObjectId) {
        match id.kind() {
            Kind::Event | Kind::WaitSet => self.signals.release(id),
            Kind::Endpoint => self.signals.endpoints.release(id),
            Kind::Budget => self.budget.release(id),
            Kind::AddressSpace => self.space.release(id),
            Kind::CodeFactory => self.factory.release(id),
            Kind::Debug => self.debug.release(id),
            Kind::Process => self.processes.release(id),
            Kind::Thread => self.threads.release(id),
            Kind::Reply => self.replies.release(id),
            Kind::Vmo => self.vm.close(id).expect("live VMO"),
            _ => unreachable!(),
        }
    }
}
// Partition the v0 slot word until revocation has independent lineage.
pub type Caps<'a, H> = CSpaces<'a, Inventory<'a, H>, 65536, 65536>;

impl<'a, H: Platform> Inventory<'a, H> {
    pub fn new(vm: Memory<'a, H>) -> Self {
        Self {
            vm,
            queue: ipc::Queue::new(),
            signals: events::Signals::new(),
            budget: Slab::new(Kind::Budget),
            space: Slab::new(Kind::AddressSpace),
            factory: Slab::new(Kind::CodeFactory),
            debug: Slab::new(Kind::Debug),
            processes: Slab::new(Kind::Process),
            threads: Slab::new(Kind::Thread),
            replies: Slab::new(Kind::Reply),
        }
    }
}
pub fn load_into<'a, H: Platform>(
    vm: &mut Memory<'a, H>,
    b: &'a Budget<'a>,
    space: Space,
    address: u64,
    bytes: u64,
    data: &[u8],
    access: Access,
) -> Checked<()> {
    if data.len() as u64 > bytes {
        return Err(Error::Invalid);
    }
    let id = vm.create(b, Rights::MANAGE, bytes)?;
    let g = MapGrant::new(
        space,
        Rights::MAP,
        id,
        Rights::MAP | Rights::READ | Rights::WRITE | Rights::EXECUTE,
    )?;
    // The loader has a temporary write lease only while the image has no
    // executable alias. The final user mapping receives its own ceiling.
    let result = (|| -> Checked<()> {
        if !data.is_empty() {
            vm.map(g, SCRATCH, 0, bytes, Access::ReadWrite)?;
            for (i, chunk) in data.chunks(4096).enumerate() {
                vm.copy(b, space, SCRATCH + i as u64 * PAGE, Buffer::ToUser(chunk))?;
            }
            vm.unmap(g, SCRATCH, bytes)?;
        }
        if access == Access::ReadExecute {
            vm.seal(id)?;
        }
        vm.map(g, address, 0, bytes, access)
    })();
    vm.close(id)?;
    result?;
    let mut page = [0u8; 4096];
    for i in 0..bytes / PAGE {
        let addr = address + i * PAGE;
        let p = Page::from_address(addr)?;
        let m = vm.lookup(space, p).ok_or(Error::Stale)?;
        if m.access != access {
            return Err(Error::Denied);
        }
        vm.platform().verify(space, p, m)?;
        vm.copy(b, space, addr, Buffer::FromUser(&mut page))?;
        let offset = (i * PAGE) as usize;
        let expected = data.get(offset..).unwrap_or_default();
        let len = expected.len().min(4096);
        if page[..len] != expected[..len] || page[len..].iter().any(|&v| v != 0) {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

/// Trusted boot provisioning. The manager gets a sealed segment with the
/// final rights only. No write, factory, derivation or delegation handle.
#[cfg(feature = "lab")]
pub fn boot_segment<'a, H: Platform>(
    caps: &mut Caps<'a, H>,
    b: &'a Budget<'a>,
    space: Space,
    data: &[u8],
    bytes: u64,
    execute: bool,
) -> Checked<CapId> {
    if data.len() as u64 > bytes || (execute && data.is_empty()) {
        return Err(Error::Invalid);
    }
    let vm = &mut caps.store_mut().vm;
    let id = vm.create(b, Rights::MANAGE, bytes)?;
    let result = (|| {
        let g = MapGrant::new(
            space,
            Rights::MAP,
            id,
            Rights::READ | Rights::WRITE | Rights::MAP,
        )?;
        vm.map(g, SCRATCH, 0, bytes, Access::ReadWrite)?;
        let copy = data
            .chunks(PAGE as usize)
            .enumerate()
            .try_for_each(|(i, chunk)| {
                vm.copy(b, space, SCRATCH + i as u64 * PAGE, Buffer::ToUser(chunk))
            });
        vm.unmap(g, SCRATCH, bytes)?;
        copy?;
        vm.seal(id)
    })();
    let rights = Rights::READ
        | Rights::MAP
        | if execute {
            Rights::EXECUTE
        } else {
            Rights::NONE
        };
    let handle = result.and_then(|_| caps.grant(0, b, id, rights));
    caps.store_mut().vm.close(id)?;
    handle
}

/// A fresh lookup authorizes each read. No cached privilege survives
/// revocation. Budget lineage is bounded by child admission.
#[cfg(feature = "lab")]
pub(crate) fn inspect_wait<H: Platform>(
    caps: &mut Caps<'_, H>,
    owner: usize,
    grant: CapId,
    target: &Budget<'_>,
    thread: ObjectId,
) -> Checked<(&'static str, u64)> {
    let id = caps
        .lookup(owner, grant, Kind::Debug, Rights::INSPECT)?
        .object;
    let store = caps.store_mut();
    let scope = store.debug.get(id, Kind::Debug)?.ok_or(Error::Denied)?;
    if !target.under(scope) {
        return Err(Error::Denied);
    }
    Ok(match store.signals.waiting(thread) {
        Some(source) if source.kind() == Kind::Event => ("event", source.label()),
        Some(source) => ("set", source.label()),
        None => ("none", 0),
    })
}
