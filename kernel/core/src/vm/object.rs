use super::Aliases;
mod copy;
use crate::{
    hal::{Access, Frames, Mapping, PAGE_BYTES as PAGE, Page, Space, Translation},
    mem::{Allocation, Backing, Budget, Charge, Cost, Label, ObjectId, Pin, Pool, Rows, Slab},
};
pub use copy::CopyWindow;
use quartz_abi::{Error, Kind, Rights};

/// Construct only with the results of two independent kernel lookups.
#[derive(Clone, Copy)]
pub struct MapGrant {
    space: Space,
    id: ObjectId,
    rights: Rights,
}
impl MapGrant {
    pub fn new(
        space: Space,
        space_rights: Rights,
        id: ObjectId,
        rights: Rights,
    ) -> Result<Self, Error> {
        if id.kind() != Kind::Vmo {
            return Err(Error::Denied);
        }
        Rights::decode(Kind::AddressSpace, space_rights.bits())?.require(Rights::MAP)?;
        Rights::decode(Kind::Vmo, rights.bits())?.require(Rights::MAP)?;
        Ok(Self { space, id, rights })
    }
    fn allow(self, a: Access) -> Result<(), Error> {
        self.rights.require(
            Rights::READ
                | match a {
                    Access::Read => Rights::NONE,
                    Access::ReadWrite => Rights::WRITE,
                    Access::ReadExecute => Rights::EXECUTE,
                },
        )
    }
}
struct Object<'a, 'b, const P: usize> {
    budget: &'a Budget<'a>,
    sealed: core::cell::Cell<bool>,
    backing: Backing<'a, 'b>,
    bytes: u64,
}
struct Region<'a> {
    space: Space,
    id: ObjectId,
    base: u64,
    bytes: u64,
    offset: u64,
    access: Access,
    ceiling: Access,
    pin: Pin,
    _charge: Charge<'a>,
    _storage: Label<'a>,
    authority: Option<[crate::cap::Resolved; 2]>,
}
impl Region<'_> {
    fn page(&self, i: u64) -> Page {
        Page::from_address(self.base + i * PAGE).expect("validated region")
    }
}
/// One manager spans all address spaces. Each region retains the backing
/// object until its last hardware translation has been invalidated.
pub struct Vm<'a, 'b, H: Translation, const O: usize, const P: usize, const M: usize> {
    pool: &'a Pool<'b>,
    objects: Slab<'a, Object<'a, 'b, P>, O>,
    regions: Rows<'a, Region<'a>, 6>,
    aliases: Aliases<'a, M>,
    hal: H,
}
impl<'a, 'b, H: Translation + Frames, const O: usize, const P: usize, const M: usize>
    Vm<'a, 'b, H, O, P, M>
{
    pub fn new(pool: &'a Pool<'b>, hal: H) -> Self {
        Self {
            pool,
            hal,
            objects: Slab::new(Kind::Vmo),
            regions: Rows::new(),
            aliases: Aliases::new(),
        }
    }
    /// VmoCreate, using the resolved budget and its authority.
    pub fn create(
        &mut self,
        budget: &'a Budget<'a>,
        rights: Rights,
        bytes: u64,
    ) -> Result<ObjectId, Error> {
        Rights::decode(Kind::Budget, rights.bits())?.require(Rights::MANAGE)?;
        if bytes == 0 || !bytes.is_multiple_of(PAGE) {
            return Err(Error::Invalid);
        }
        if bytes / PAGE > P as u64 {
            return Err(Error::Quota);
        }
        let o = Object {
            budget,
            sealed: core::cell::Cell::new(false),
            backing: self.pool.backing(budget, bytes / PAGE, &mut self.hal)?,
            bytes,
        };
        self.objects.insert(budget, o)
    }
}
impl<'a, 'b, H: Translation, const O: usize, const P: usize, const M: usize>
    Vm<'a, 'b, H, O, P, M>
{
    pub(crate) fn billed_to(&self, id: ObjectId, b: &Budget<'_>) -> Result<(), Error> {
        if core::ptr::eq(self.objects.get(id, Kind::Vmo)?.budget, b) {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }
    #[cfg(test)]
    pub(super) fn last_frame_for_test(
        &self,
        g: MapGrant,
    ) -> Result<(ObjectId, crate::hal::Frame), Error> {
        let frames = &self.objects.get(g.id, Kind::Vmo)?.backing.frames;
        Ok((g.id, *frames.last().ok_or(Error::Invalid)?))
    }
    #[cfg(test)]
    pub(super) fn device_test(&mut self) -> &mut Aliases<'a, M> {
        &mut self.aliases
    }
    pub(crate) fn can_seal(&self, id: ObjectId) -> Result<(), Error> {
        let obj = self.objects.get(id, Kind::Vmo)?;
        if obj.sealed.get() {
            return Err(Error::Busy);
        }
        for &frame in &obj.backing.frames {
            let (writes, _, dma) = self.aliases.counts(frame);
            if writes != 0 || dma != 0 {
                return Err(Error::Busy);
            }
        }
        Ok(())
    }
    pub(crate) fn seal(&mut self, id: ObjectId) -> Result<(), Error> {
        self.can_seal(id)?;
        self.objects.get(id, Kind::Vmo)?.sealed.set(true);
        Ok(())
    }
    pub(crate) fn require_sealed(&self, id: ObjectId) -> Result<(), Error> {
        if self.objects.get(id, Kind::Vmo)?.sealed.get() {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }
    fn check_seal(&self, id: ObjectId, access: Access) -> Result<(), Error> {
        match (self.objects.get(id, Kind::Vmo)?.sealed.get(), access) {
            (true, Access::ReadWrite) | (false, Access::ReadExecute) => Err(Error::Denied),
            _ => Ok(()),
        }
    }
    pub fn close(&mut self, id: ObjectId) -> Result<(), Error> {
        self.objects.close(id)
    }
    pub fn retain(&mut self, id: ObjectId) -> Result<(), Error> {
        self.objects.retain(id)
    }
    pub fn lookup(&self, s: Space, p: Page) -> Option<Mapping> {
        self.aliases.lookup(s, p)
    }
    pub fn free_pages(&self) -> u64 {
        self.pool.remaining()
    }
    pub fn platform(&self) -> &H {
        &self.hal
    }
    /// Physical metadata pages currently owned by the region and CPU alias ledgers.
    pub fn metadata_pages(&self) -> u64 {
        (self.regions.pages() + self.aliases.cpu.pages()) as u64
    }
    fn trim(&mut self) {
        self.regions.trim();
        self.aliases.cpu.trim();
    }
    pub fn map(
        &mut self,
        g: MapGrant,
        base: u64,
        offset: u64,
        bytes: u64,
        access: Access,
    ) -> Result<(), Error> {
        self.map_with_authority(g, base, offset, bytes, access, None)
    }
    pub(crate) fn map_with_authority(
        &mut self,
        g: MapGrant,
        base: u64,
        offset: u64,
        bytes: u64,
        access: Access,
        authority: Option<[crate::cap::Resolved; 2]>,
    ) -> Result<(), Error> {
        g.allow(access)?;
        self.check_seal(g.id, access)?;
        let obj = self.objects.get(g.id, Kind::Vmo)?;
        if base == 0
            || bytes == 0
            || [base, bytes, offset]
                .iter()
                .any(|x| !x.is_multiple_of(PAGE))
            || base.checked_add(bytes).ok_or(Error::Invalid)? > 1 << 47
            || offset.checked_add(bytes).ok_or(Error::Invalid)? > obj.bytes
        {
            return Err(Error::Invalid);
        }
        let storage_bytes = size_of::<Option<Region<'_>>>() as u64
            + (bytes / PAGE) * size_of::<Option<super::Alias>>() as u64;
        let storage = obj.budget.label(Allocation::Mapping, storage_bytes, 0)?;
        // Bound page-table pressure even for sparsely scattered single-page maps.
        let charge = obj.budget.charge(Cost {
            tables: self.hal.table_reservation(obj.budget, base, bytes)?,
            ..Cost::default()
        })?;
        let slot = self.regions.vacant(obj.budget, M)?;
        let pin = match self.objects.pin(g.id) {
            Ok(pin) => pin,
            Err(e) => {
                self.trim();
                return Err(e);
            }
        };
        let r = Region {
            authority,
            space: g.space,
            id: g.id,
            base,
            bytes,
            offset,
            access,
            ceiling: access,
            pin,
            _charge: charge,
            _storage: storage,
        };
        for i in 0..bytes / PAGE {
            if let Err(e) = self.restore(&r, i) {
                for j in (0..i).rev() {
                    self.aliases
                        .detach(&mut self.hal, g.space, r.page(j))
                        .expect("installed leaf");
                }
                self.trim();
                self.objects.unpin(r.pin).map_err(|e| e.0)?;
                return Err(e);
            }
        }
        r._storage.publish();
        self.regions[slot] = Some(r);
        Ok(())
    }
    fn restore(&mut self, r: &Region<'_>, i: u64) -> Result<(), Error> {
        let o = self.objects.pinned(&r.pin)?;
        let frame = o.backing.frames[(r.offset / PAGE + i) as usize];
        self.aliases.map_with_ceiling(
            &mut self.hal,
            r.space,
            r.page(i),
            Mapping {
                frame,
                access: r.access,
                user: true,
            },
            r.ceiling,
            o.budget,
        )
    }
    // v0 accepts exact mapping extents. Partial ranges must be mapped separately.
    fn region(&self, g: MapGrant, base: u64, bytes: u64) -> Result<usize, Error> {
        self.regions
            .iter()
            .position(|x| {
                x.as_ref().is_some_and(|r| {
                    (r.space, r.id, r.base, r.bytes) == (g.space, g.id, base, bytes)
                })
            })
            .ok_or(Error::Stale)
    }
    pub fn protect(
        &mut self,
        g: MapGrant,
        base: u64,
        bytes: u64,
        access: Access,
    ) -> Result<(), Error> {
        g.allow(access)?;
        self.check_seal(g.id, access)?;
        let k = self.region(g, base, bytes)?;
        let r = self.regions[k].as_mut().ok_or(Error::Stale)?;
        for i in 0..bytes / PAGE {
            if let Err(e) = self
                .aliases
                .protect(&mut self.hal, r.space, r.page(i), access)
            {
                for j in (0..i).rev() {
                    self.aliases
                        .protect(&mut self.hal, r.space, r.page(j), r.access)
                        .expect("restore permission");
                }
                return Err(e);
            }
        }
        r.access = access;
        Ok(())
    }
    pub fn unmap(&mut self, g: MapGrant, base: u64, bytes: u64) -> Result<(), Error> {
        self.unmap_authority(g, base, bytes).map(|_| ())
    }
    pub(crate) fn unmap_authority(
        &mut self,
        g: MapGrant,
        base: u64,
        bytes: u64,
    ) -> Result<Option<[crate::cap::Resolved; 2]>, Error> {
        let k = self.region(g, base, bytes)?;
        let authority = self.regions[k].as_ref().and_then(|r| r.authority);
        self.remove(k)?;
        self.trim();
        Ok(authority)
    }
    // Store the authorizing handles alongside the exact address-space extent.
    pub(crate) fn user_region(&self, g: MapGrant, base: u64, bytes: u64) -> Result<(), Error> {
        let k = self.region(g, base, bytes)?;
        if self.regions[k]
            .as_ref()
            .is_some_and(|r| r.authority.is_some())
        {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }
    #[cfg(feature = "lab")]
    pub fn has_user_regions(&self) -> bool {
        self.regions.iter().flatten().any(|r| r.authority.is_some())
    }
    pub(crate) fn retains_issuer(&self, issuer: crate::cap::Issuer) -> bool {
        self.regions
            .iter()
            .flatten()
            .filter_map(|r| r.authority.as_ref())
            .flatten()
            .any(|cap| issuer.matches(cap))
    }
    pub(crate) fn revoke_branch(&mut self, branch: crate::cap::Branch<'_>) -> bool
    where
        H: crate::hal::RevokeTranslation,
    {
        let mut removed = false;
        for k in 0..self.regions.len() {
            if self.regions[k]
                .as_ref()
                .and_then(|r| r.authority.as_ref())
                .is_some_and(|caps| caps.iter().any(|c| branch.contains(c)))
            {
                self.retire(k);
                removed = true;
            }
        }
        self.trim();
        removed
    }
    pub(crate) fn retire_private(&mut self, space: Space) -> Result<(), Error>
    where
        H: crate::hal::RevokeTranslation,
    {
        self.retire_space(space);
        self.hal.release_root(space)
    }
    /// Called after the space is quiescent. Teardown and rollback must not
    /// leave partially detached regions on a recoverable unmap failure.
    pub(crate) fn retire_space(&mut self, space: Space)
    where
        H: crate::hal::RevokeTranslation,
    {
        for k in 0..self.regions.len() {
            if self.regions[k].as_ref().is_some_and(|r| r.space == space) {
                self.retire(k);
            }
        }
        self.trim();
    }
    /// Only the loader may tear down a fixed private runtime extent.
    /// Partial construction may have published neither or only one region.
    pub(crate) fn retire_runtime(&mut self, space: Space, base: u64, bytes: u64)
    where
        H: crate::hal::RevokeTranslation,
    {
        for k in 0..self.regions.len() {
            if self.regions[k].as_ref().is_some_and(|r| {
                r.space == space && r.base == base && r.bytes == bytes && r.authority.is_none()
            }) {
                self.retire(k);
                self.trim();
                break;
            }
        }
    }
    fn retire(&mut self, k: usize)
    where
        H: crate::hal::RevokeTranslation,
    {
        let r = self.regions[k].take().expect("live region");
        for i in 0..r.bytes / PAGE {
            self.aliases.revoke_leaf(&mut self.hal, r.space, r.page(i));
        }
        self.objects
            .unpin(r.pin)
            .map_err(|e| e.0)
            .expect("live region owns pin");
    }
    /// Called only after stopping all threads in this address space.
    pub fn clear_space(&mut self, space: Space) -> Result<(), Error> {
        for i in 0..self.regions.len() {
            if self.regions[i].as_ref().is_some_and(|r| r.space == space) {
                if let Err(e) = self.remove(i) {
                    self.trim();
                    return Err(e);
                }
            }
        }
        self.trim();
        Ok(())
    }
    fn remove(&mut self, k: usize) -> Result<(), Error> {
        let r = self.regions[k].take().ok_or(Error::Stale)?;
        for i in 0..r.bytes / PAGE {
            if let Err(e) = self.aliases.detach(&mut self.hal, r.space, r.page(i)) {
                for j in (0..i).rev() {
                    self.restore(&r, j).expect("restore mapping");
                }
                self.regions[k] = Some(r);
                return Err(e);
            }
        }
        self.objects.unpin(r.pin).map_err(|e| e.0)
    }
}
impl<H: Translation, const O: usize, const P: usize, const M: usize> Drop
    for Vm<'_, '_, H, O, P, M>
{
    fn drop(&mut self) {
        for i in 0..self.regions.len() {
            if self.regions[i].is_some() {
                self.remove(i).expect("invalidate before releasing frames");
            }
        }
    }
}
