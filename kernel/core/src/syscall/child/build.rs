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
        let [address, len, off, n, mode] = core::array::from_fn(|j| {
            u64::from_le_bytes(row[j * 8..j * 8 + 8].try_into().expect("word"))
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
        if !caps.store_mut().vm.platform().active(LAB) {
            return Err(Error::Busy);
        }
        Ok(Self {
            caps,
            parent: None,
            grant: None,
            switched: false,
        })
    }
    pub(super) fn commit(
        mut self,
        b: &'a Budget<'a>,
        image: &Image<'_>,
    ) -> Checked<(ObjectId, CapId, CapId)> {
        let proc = self.caps.store_mut().processes.insert(b, false)?;
        let parent = publish(self.caps, b, proc, Rights::MANAGE | Rights::WAIT)?;
        self.parent = Some(parent);
        let grant = self.caps.grant(1, b, proc, Rights::WAIT)?;
        self.grant = Some(grant);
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
        if [STACK - PAGE, ARCHIVE, TOP - STACK_BYTES - PAGE, TOP]
            .into_iter()
            .any(|a| !vm.platform().unmapped(CHILD, a))
        {
            return Err(Error::Denied);
        }
        self.restore();
        self.parent = None;
        self.grant = None;
        Ok((proc, parent, grant))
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
        }
        if let Some(id) = self.grant.take() {
            self.caps.close(1, id).expect("reserved child slot");
        }
        if let Some(id) = self.parent.take() {
            self.caps.close(0, id).expect("reserved parent slot");
        }
    }
}
