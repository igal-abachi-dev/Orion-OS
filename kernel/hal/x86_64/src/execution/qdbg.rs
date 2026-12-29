//! Lab supervisor adapter. The reserved observer namespace is distinct
//! from the sole guest process in this profile. No inspection syscall.
use super::*;
use quartz_core::{mem::ObjectId, syscall::Calls, task::Registry};

const OBSERVER: usize = BSP_SLOTS - 1;
#[derive(Clone, Copy)]
pub(super) struct Lease {
    root: CapId,
    read: CapId,
}

fn grant<'a>(caps: &mut Caps<'a, '_>, b: &'a Budget<'a>, scope: &'a Budget<'a>) -> Checked<CapId> {
    let obj = caps.store_mut().debug.insert(b, Some(scope))?;
    let handle = caps.grant(
        OBSERVER,
        b,
        obj,
        Rights::INSPECT | Rights::DERIVE | Rights::REVOKE,
    );
    caps.store_mut().release(obj);
    handle
}

fn record<'a, T>(
    caps: &mut Caps<'a, '_>,
    tasks: &Registry<'a, T, BSP_SLOTS>,
    thread: ObjectId,
    grant: CapId,
    state: &str,
) -> Checked<()> {
    let row = tasks.inspect(caps, OBSERVER, grant, thread)?;
    if row.state != state || (state == "blocked") != (row.wait == "event") {
        return Err(Error::Invalid);
    }
    serial::line(format_args!(
        "[QZ:QDBG] task={} state={} wait={} peer={} pages={} slots={} queued={}",
        row.task, row.state, row.wait, row.peer, row.cost.pages, row.cost.slots, row.cost.queued
    ));
    Ok(())
}
pub(super) fn blocked<'a, T>(
    caps: &mut Caps<'a, '_>,
    tasks: &Registry<'a, T, BSP_SLOTS>,
    id: ObjectId,
    b: &'a Budget<'a>,
    other: &'a Budget<'a>,
) -> Checked<Lease> {
    let wrong = grant(caps, b, other)?;
    if !matches!(tasks.inspect(caps, OBSERVER, wrong, id), Err(Error::Denied)) {
        return Err(Error::Invalid);
    }
    caps.close(OBSERVER, wrong)?;
    let root = grant(caps, b, tasks.caller(id)?.budget())?;
    let read = caps.derive(OBSERVER, b, root, Rights::INSPECT, None)?;
    if tasks.inspect(caps, 0, read, id).is_ok()
        || caps
            .lookup(OBSERVER, read, Kind::Debug, Rights::MANAGE)
            .is_ok()
    {
        return Err(Error::Invalid);
    }
    record(caps, tasks, id, read, "blocked")?;
    Ok(Lease { root, read })
}
pub(super) fn resumed<'a, T>(
    caps: &mut Caps<'a, '_>,
    tasks: &Registry<'a, T, BSP_SLOTS>,
    id: ObjectId,
    lease: Lease,
) -> Checked<()> {
    record(caps, tasks, id, lease.read, "ready")?;
    if caps.revoke(OBSERVER, lease.root, &mut Calls::default())? != 1
        || tasks.inspect(caps, OBSERVER, lease.read, id).is_ok()
    {
        return Err(Error::Invalid);
    }
    caps.close(OBSERVER, lease.root)
}
