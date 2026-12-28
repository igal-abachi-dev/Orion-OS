//! Synthetic single-leaf revoke with unrelated live mappings.
use super::*;
use quartz_abi::Syscall;
use quartz_core::hal::Page;

pub(super) fn prove(setup: &mut Setup, pool: &Pool<'static>) -> Checked<()> {
    let baseline = crate::heap::occupancy();
    let initial = pool.remaining();
    let b = Budget::new(
        Cost {
            pages: 2,
            objects: 8,
            slots: 8,
            tables: 8192,
            ..Cost::default()
        },
        Cost::default(),
    )?;
    let probe = quartz_core::mem::verify_arena(&b)?;
    if crate::heap::occupancy() != baseline || b.used() != Cost::default() {
        return Err(Error::Busy);
    }
    let ((used, largest), charged, ns, warm) = {
        let mut user = setup.bind(pool, &b)?;
        let vm = Memory::new(pool, &mut user);
        // The precharged directory spans more than two bitmap words.
        let mut caps = Caps::with_directory(Inventory::new(vm), &b, 129)?;
        if crate::heap::occupancy().0 - baseline.0 != 129 {
            return Err(Error::Invalid);
        }
        let space = caps.store_mut().space.insert(&b, LAB)?;
        let root = caps.grant(0, &b, space, Rights::MAP | Rights::DERIVE | Rights::REVOKE)?;
        let leaf = caps.derive(0, &b, root, Rights::MAP, None)?;
        caps.store_mut().release(space);
        let id = caps.store_mut().vm.create(&b, Rights::MANAGE, PAGE)?;
        let vmo = caps.grant(0, &b, id, Rights::READ | Rights::MAP)?;
        caps.store_mut().release(id);
        let mut calls = syscall::Calls::default();
        let mut task = syscall::Child::new(());
        let base = quartz_abi::task::MAP_START;
        for i in 0..=8000 {
            let handle = if i == 4000 { leaf } else { root };
            let args = [handle.raw(), vmo.raw(), base + i * PAGE, 0, PAGE, 1];
            let r = calls.handle(&mut caps, &b, Syscall::VmMap as u64, args, &mut task);
            if r.status != 0 {
                return Err(Error::try_from(r.status)?);
            }
        }
        let usage = crate::heap::occupancy();
        let tables = b.used().tables;
        let pressure = b.charge(b.available())?;
        let start = crate::timer::now();
        let count = caps.revoke(0, root, &mut calls)?;
        let elapsed = crate::timer::now()
            .checked_sub(start)
            .ok_or(Error::Invalid)?;
        drop(pressure);
        if count != 1 || elapsed == 0 {
            return Err(Error::Invalid);
        }
        let mut worst = 0;
        for _ in 0..8 {
            let leaf = caps.derive(0, &b, root, Rights::MAP, None)?;
            let args = [leaf.raw(), vmo.raw(), base + 4000 * PAGE, 0, PAGE, 1];
            let r = calls.handle(&mut caps, &b, Syscall::VmMap as u64, args, &mut task);
            if r.status != 0 {
                return Err(Error::try_from(r.status)?);
            }
            let pressure = b.charge(b.available())?;
            let begin = crate::timer::now();
            let count = caps.revoke(0, root, &mut calls)?;
            let sample = crate::timer::now()
                .checked_sub(begin)
                .ok_or(Error::Invalid)?;
            drop(pressure);
            if count != 1 || sample == 0 {
                return Err(Error::Invalid);
            }
            worst = worst.max(sample);
        }
        let vm = &caps.store_mut().vm;
        for i in 0..=8000 {
            let address = base + i * PAGE;
            if vm.lookup(LAB, Page::from_address(address)?).is_none() != (i == 4000)
                || vm.platform().unmapped(LAB, address) != (i == 4000)
            {
                return Err(Error::Invalid);
            }
        }
        (usage, tables, elapsed, worst)
    };
    if initial != pool.remaining()
        || b.used() != Cost::default()
        || crate::heap::occupancy() != baseline
    {
        return Err(Error::Busy);
    }
    serial::line(format_args!(
        "[QZ:SCALE] unrelated=8000 reclaimed used={used} charged={charged} largest={largest} revoke_ns={ns} warm_max_ns={warm} probe_pages={probe}"
    ));
    Ok(())
}
