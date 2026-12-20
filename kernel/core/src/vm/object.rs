use super::Aliases;
mod copy;
use crate::{
    hal::{Access, Frames, Mapping, PAGE_BYTES as PAGE, Page, Space, Translation},
    mem::{Backing, Budget, Charge, Cost, MappingCharge, ObjectId, Pin, Pool, Slab},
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
    pub(crate) fn space(self) -> Space {
        self.space
    }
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
    _storage: MappingCharge<'a>,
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
    regions: alloc::vec::Vec<Option<Region<'a>>>,
    aliases: Aliases<M>,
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
            regions: alloc::vec::Vec::new(),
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
    pub fn map(
        &mut self,
        g: MapGrant,
        base: u64,
        offset: u64,
        bytes: u64,
        access: Access,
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
        let storage = obj.budget.mapping(storage_bytes)?;
        let slot = crate::mem::vacant(&mut self.regions, M)?;
        // Bound page-table pressure even for sparsely scattered single-page maps.
        let charge = obj.budget.charge(Cost {
            tables: self.hal.table_reservation(obj.budget, base, bytes)?,
            ..Cost::default()
        })?;
        let r = Region {
            space: g.space,
            id: g.id,
            base,
            bytes,
            offset,
            access,
            ceiling: access,
            pin: self.objects.pin(g.id)?,
            _charge: charge,
            _storage: storage,
        };
        for i in 0..bytes / PAGE {
            if let Err(e) = self.restore(&r, i) {
                for j in (0..i).rev() {
                    self.aliases
                        .unmap(&mut self.hal, g.space, r.page(j))
                        .expect("installed leaf");
                }
                self.objects.unpin(r.pin).map_err(|e| e.0)?;
                return Err(e);
            }
        }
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
        let k = self.region(g, base, bytes)?;
        self.remove(k)
    }
    /// The syscall lease and region have identical extents. Retain the pin
    /// until every leaf in this lease is inaccessible.
    pub(crate) fn revoke_mapping(&mut self, g: MapGrant, base: u64, bytes: u64)
    where
        H: crate::hal::RevokeTranslation,
    {
        let k = self
            .region(g, base, bytes)
            .expect("lease owns a live region");
        self.retire(k);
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
                self.remove(i)?;
            }
        }
        Ok(())
    }
    fn remove(&mut self, k: usize) -> Result<(), Error> {
        let r = self.regions[k].take().ok_or(Error::Stale)?;
        for i in 0..r.bytes / PAGE {
            if let Err(e) = self.aliases.unmap(&mut self.hal, r.space, r.page(i)) {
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
