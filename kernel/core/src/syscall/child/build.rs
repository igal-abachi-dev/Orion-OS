//! Construction is private until the root has been restored and every
//! mapping and both handle reservations have succeeded.
use super::*;

/// Consume the creator's reference whether or not the new handle fits.
pub(super) fn publish<'a, H: Platform>(
    caps: &mut Caps<'a, H>,
    b: &'a Budget<'a>,
    object: ObjectId,
    rights: Rights,
) -> Checked<CapId> {
    let result = caps.grant(0, b, object, rights);
    caps.store_mut().release(object);
    result
}

pub(super) struct Construction<'c, 'a, H: Platform> {
    parent: Space,
    target: Space,
    caps: &'c mut Caps<'a, H>,
    grant: Option<CapId>,
    switched: bool,
}
impl<'c, 'a, H: Platform> Construction<'c, 'a, H> {
    pub(super) fn begin(caps: &'c mut Caps<'a, H>, parent: Space, target: Space) -> Checked<Self> {
        if !caps.empty(1) || !caps.store_mut().vm.platform().active(parent) {
            return Err(Error::Busy);
        }
        Ok(Self {
            parent,
            target,
            caps,
            grant: None,
            switched: false,
        })
    }
    fn self_wait(&mut self, b: &'a Budget<'a>, proc: ObjectId) -> Checked<CapId> {
        let grant = self.caps.grant(1, b, proc, Rights::WAIT)?;
        self.grant = Some(grant);
        let cap = self.caps.inspect(1, grant)?;
        if cap.object != proc || cap.rights != Rights::WAIT || cap.badge.is_some() {
            return Err(Error::Denied);
        }
        Ok(grant)
    }
    /// MANAGE is scoped to this suspended process's private root. The
    /// supervisor's active root is restored on every failure before cleanup.
    pub(super) fn load(
        mut self,
        b: &'a Budget<'a>,
        proc: crate::cap::Resolved,
        image: &quartz_abi::launch::Image,
    ) -> Checked<Option<CapId>> {
        if image.stack != TOP {
            return Err(Error::Invalid);
        }
        let mut maps = [None; 8];
        let mut executable = false;
        for (i, row) in image.segments().iter().enumerate() {
            let end = row.address.checked_add(row.bytes).ok_or(Error::Invalid)?;
            if row.address < PAGE
                || end > BOOT
                || row.bytes == 0
                || [row.address, row.bytes, row.offset]
                    .iter()
                    .any(|v| !v.is_multiple_of(PAGE))
            {
                return Err(Error::Invalid);
            }
            if image.segments()[..i]
                .iter()
                .any(|prev| prev.address < end && row.address < prev.address + prev.bytes)
            {
                return Err(Error::Busy);
            }
            let (access, extra) = match row.mode {
                1 | quartz_abi::launch::PRIVATE_DATA => (Access::Read, Rights::NONE),
                3 => (Access::ReadWrite, Rights::WRITE),
                5 => (Access::ReadExecute, Rights::EXECUTE),
                _ => return Err(Error::Denied),
            };
            let cap = self.caps.lookup(
                0,
                row.handle.try_into()?,
                Kind::Vmo,
                Rights::READ | Rights::MAP | extra,
            )?;
            self.caps.store_mut().vm.billed_to(cap.object, b)?;
            if row.mode == quartz_abi::launch::PRIVATE_DATA {
                self.caps.store_mut().vm.require_sealed(cap.object)?;
            }
            executable |= row.mode == 5 && (row.address..end).contains(&image.entry);
            maps[i] = Some((cap, access));
        }
        if !executable {
            return Err(Error::Denied);
        }
        if image.grant == quartz_abi::launch::SELF_WAIT {
            self.self_wait(b, proc.object)?;
        }
        self.switched = true;
        let vm = &mut self.caps.store_mut().vm;
        vm.platform().switch(self.target)?;
        for (row, (cap, access)) in image.segments().iter().zip(maps.into_iter().flatten()) {
            let g = MapGrant::new(self.target, Rights::MAP, cap.object, cap.rights)?;
            if row.mode == quartz_abi::launch::PRIVATE_DATA {
                // Read the immutable template through a temporary child
                // mapping. No other thread can enter this suspended root.
                vm.map(g, SCRATCH, row.offset, row.bytes, Access::Read)?;
                let fresh = vm.create(b, Rights::MANAGE, row.bytes)?;
                let writable = MapGrant::new(
                    self.target,
                    Rights::MAP,
                    fresh,
                    Rights::MAP | Rights::READ | Rights::WRITE,
                )?;
                let result = vm.map_with_authority(
                    writable,
                    row.address,
                    0,
                    row.bytes,
                    Access::ReadWrite,
                    Some([proc, cap]),
                );
                vm.close(fresh)?;
                result?;
                let mut page = [0; PAGE as usize];
                for i in 0..row.bytes / PAGE {
                    vm.copy(
                        b,
                        self.target,
                        SCRATCH + i * PAGE,
                        Buffer::FromUser(&mut page),
                    )?;
                    vm.copy(
                        b,
                        self.target,
                        row.address + i * PAGE,
                        Buffer::ToUser(&page),
                    )?;
                }
                vm.unmap(g, SCRATCH, row.bytes)?;
                continue;
            }
            vm.map_with_authority(
                g,
                row.address,
                row.offset,
                row.bytes,
                access,
                Some([proc, cap]),
            )?;
        }
        load_into(vm, b, self.target, TLS + PAGE, PAGE, &[], Access::ReadWrite)?;
        self.runtime(b, &quartz_abi::launch::startup(self.grant))?;
        #[cfg(feature = "lab")]
        {
            let mut page = [0; 4096];
            self.caps
                .store_mut()
                .vm
                .copy(b, self.target, BOOT, Buffer::FromUser(&mut page))?;
            if quartz_abi::launch::decode_startup(&page)? != self.grant {
                return Err(Error::Invalid);
            }
        }
        self.restore();
        Ok(self.grant.take())
    }

    fn runtime(&mut self, b: &'a Budget<'a>, startup: &[u8]) -> Checked<()> {
        let vm = &mut self.caps.store_mut().vm;
        load_into(
            vm,
            b,
            self.target,
            TOP - STACK_BYTES,
            STACK_BYTES,
            &[],
            Access::ReadWrite,
        )?;
        load_into(vm, b, self.target, TLS, PAGE, &[], Access::ReadWrite)?;
        load_into(vm, b, self.target, BOOT, PAGE, startup, Access::Read)?;
        load_into(
            vm,
            b,
            self.target,
            quartz_abi::time::PAGE,
            PAGE,
            &[],
            Access::Read,
        )?;
        if [STACK - PAGE, ARCHIVE, TOP - STACK_BYTES - PAGE, TOP]
            .into_iter()
            .any(|a| !vm.platform().unmapped(self.target, a))
        {
            return Err(Error::Denied);
        }
        Ok(())
    }
    fn restore(&mut self) {
        if self.switched {
            self.caps
                .store_mut()
                .vm
                .platform()
                .switch(self.parent)
                .expect("restore parent root");
            self.switched = false;
        }
    }
}
impl<H: Platform> Drop for Construction<'_, '_, H> {
    fn drop(&mut self) {
        if self.switched {
            self.restore();
            self.caps.store_mut().vm.retire_space(self.target);
            self.caps.collect_lineage();
        }
        if let Some(id) = self.grant.take() {
            self.caps.close(1, id).expect("reserved child slot");
        }
    }
}
