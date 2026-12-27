//! Construction is private until the root has been restored and every
//! mapping and both handle reservations have succeeded.
use super::*;

pub(super) struct Segment<'m> {
    address: u64,
    bytes: u64,
    data: &'m [u8],
    access: Access,
}
type Image<'m> = [Option<Segment<'m>>; 8];

pub(super) fn plan<'m>(archive: &'m [u8], snapshot: &[u8], entry: u64) -> Checked<Image<'m>> {
    let mut image: Image<'m> = core::array::from_fn(|_| None);
    let mut executable = false;
    let (rows, rest) = snapshot.as_chunks::<40>();
    if !rest.is_empty() || rows.len() > image.len() {
        return Err(Error::Invalid);
    }
    for (i, row) in rows.iter().enumerate() {
        let [address, len, off, n, mode] = row
            .as_chunks::<8>()
            .0
            .first_chunk::<5>()
            .ok_or(Error::Invalid)?
            .map(u64::from_le_bytes);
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
        let bytes = len.next_multiple_of(PAGE);
        if image[..i]
            .iter()
            .flatten()
            .any(|r| r.address < address + bytes && address < r.address + r.bytes)
        {
            return Err(Error::Busy);
        }
        let end = usize::try_from(off.checked_add(n).ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)?;
        let data = archive.get(off as usize..end).ok_or(Error::Invalid)?;
        executable |= access == Access::ReadExecute && (address..address + n).contains(&entry);
        image[i] = Some(Segment {
            address,
            bytes,
            data,
            access,
        });
    }
    if !executable {
        return Err(Error::Denied);
    }
    Ok(image)
}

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
    caps: &'c mut Caps<'a, H>,
    parent: Option<CapId>,
    grant: Option<CapId>,
    switched: bool,
}
impl<'c, 'a, H: Platform> Construction<'c, 'a, H> {
    pub(super) fn begin(caps: &'c mut Caps<'a, H>) -> Checked<Self> {
        if !caps.empty(1) || !caps.store_mut().vm.platform().active(LAB) {
            return Err(Error::Busy);
        }
        Ok(Self {
            caps,
            parent: None,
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
    pub(super) fn commit(
        mut self,
        b: &'a Budget<'a>,
        image: &Image<'_>,
    ) -> Checked<(ObjectId, CapId, CapId)> {
        let proc = self.caps.store_mut().processes.insert(b, false)?;
        let parent = publish(self.caps, b, proc, Rights::MANAGE | Rights::WAIT)?;
        self.parent = Some(parent);
        let grant = self.self_wait(b, proc)?;
        let vm = &mut self.caps.store_mut().vm;
        // A switch may report failure on readback after changing the root.
        self.switched = true;
        vm.platform().switch(CHILD)?;
        for segment in image.iter().flatten() {
            load_into(
                vm,
                b,
                CHILD,
                segment.address,
                segment.bytes,
                segment.data,
                segment.access,
            )?;
        }
        let mut boot = Bootstrap::new();
        boot.count = 1;
        boot.handles[0] = grant.raw();
        self.runtime(b, &boot.encode()?)?;
        self.restore();
        self.parent = None;
        self.grant = None;
        Ok((proc, parent, grant))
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
                1 => (Access::Read, Rights::NONE),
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
        vm.platform().switch(CHILD)?;
        for (row, (cap, access)) in image.segments().iter().zip(maps.into_iter().flatten()) {
            let g = MapGrant::new(CHILD, Rights::MAP, cap.object, cap.rights)?;
            vm.map_with_authority(
                g,
                row.address,
                row.offset,
                row.bytes,
                access,
                Some([proc, cap]),
            )?;
        }
        load_into(vm, b, CHILD, TLS + PAGE, PAGE, &[], Access::ReadWrite)?;
        self.runtime(b, &quartz_abi::launch::startup(self.grant))?;
        #[cfg(feature = "lab")]
        {
            let mut page = [0; 4096];
            self.caps
                .store_mut()
                .vm
                .copy(b, CHILD, BOOT, Buffer::FromUser(&mut page))?;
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
            CHILD,
            TOP - STACK_BYTES,
            STACK_BYTES,
            &[],
            Access::ReadWrite,
        )?;
        load_into(vm, b, CHILD, TLS, PAGE, &[], Access::ReadWrite)?;
        load_into(vm, b, CHILD, BOOT, PAGE, startup, Access::Read)?;
        if [STACK - PAGE, ARCHIVE, TOP - STACK_BYTES - PAGE, TOP]
            .into_iter()
            .any(|a| !vm.platform().unmapped(CHILD, a))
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
                .switch(LAB)
                .expect("restore parent root");
            self.switched = false;
        }
    }
}
impl<H: Platform> Drop for Construction<'_, '_, H> {
    fn drop(&mut self) {
        if self.switched {
            self.restore();
            self.caps.store_mut().vm.retire_space(CHILD);
            self.caps.collect_lineage();
        }
        if let Some(id) = self.grant.take() {
            self.caps.close(1, id).expect("reserved child slot");
        }
        if let Some(id) = self.parent.take() {
            self.caps.close(0, id).expect("reserved parent slot");
        }
    }
}
