use super::Aliases;
mod copy;
use crate::{
    hal::{Access, Frames, Mapping, PAGE_BYTES as PAGE, Page, Space, Translation},
    mem::{
        Allocation, Backing, Budget, Charge, Cost, Indexed, Keys, Label, ObjectId, Pin, Pool, Slab,
    },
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
    serial: u64,
    space: Space,
    id: ObjectId,
    base: u64,
    bytes: u64,
    offset: u64,
    access: Access,
    ceiling: Access,
    pin: Option<Pin>,
    next: Option<u32>,
    _charge: Charge<'a>,
    _storage: Label<'a>,
    authority: Option<[crate::cap::Resolved; 2]>,
}
impl Keys for Region<'_> {
    fn key(&self, t: usize) -> (u64, u64) {
        if t == 0 {
            (self.space.0, self.base)
        } else {
            self.authority
                .map_or((0, 0), |pair| (1, pair[t - 1].issuer().ticket()))
        }
    }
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
    regions: Indexed<'a, Region<'a>, 6, 3>,
    last_serial: u64,
    retired: Option<u32>,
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
            regions: Indexed::new(),
            last_serial: 0,
            retired: None,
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
    pub(crate) fn query(&self, id: ObjectId) -> Result<(u64, bool), Error> {
        let o = self.objects.get(id, Kind::Vmo)?;
        Ok((o.bytes, o.sealed.get()))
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
    /// The time page is loader-owned and outside the mapping window.
    pub fn publish_clock(&mut self, space: Space, now: u64) -> Result<(), Error>
    where
        H: crate::syscall::Platform,
    {
        let page = Page::from_address(quartz_abi::time::PAGE)?;
        let m = self.lookup(space, page).ok_or(Error::Stale)?;
        if !m.user
            || m.access != Access::Read
            || self.aliases.counts(m.frame) != (0, 0, 0)
            || self
                .aliases
                .cpu
                .count(1, (m.frame.address(), Access::Read as u64))
                != 1
        {
            return Err(Error::Denied);
        }
        self.hal.verify(space, page, m)?;
        self.hal.publish_clock(space, m, now)
    }
    pub fn platform(&self) -> &H {
        &self.hal
    }
    /// Physical metadata pages currently owned by the region and CPU alias ledgers.
    pub fn metadata_pages(&self) -> u64 {
        (self.regions.pages() + self.aliases.cpu.pages()) as u64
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
        let payer = self.objects.get(g.id, Kind::Vmo)?.budget;
        self.map_billed(g, [base, offset, bytes], access, authority, payer)
    }
    pub(crate) fn map_billed(
        &mut self,
        g: MapGrant,
        [base, offset, bytes]: [u64; 3],
        access: Access,
        authority: Option<[crate::cap::Resolved; 2]>,
        payer: &'a Budget<'a>,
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
        let storage = payer.label(Allocation::Mapping, storage_bytes, 0)?;
        // Bound page-table pressure even for sparsely scattered single-page maps.
        let charge = payer.charge(Cost {
            tables: self.hal.table_reservation(payer, base, bytes)?,
            ..Cost::default()
        })?;
        self.last_serial = self.last_serial.checked_add(1).ok_or(Error::Quota)?;
        let slot = self.regions.insert(
            payer,
            M,
            Region {
                serial: self.last_serial,
                authority,
                space: g.space,
                id: g.id,
                base,
                bytes,
                offset,
                access,
                ceiling: access,
                pin: None,
                next: None,
                _charge: charge,
                _storage: storage,
            },
        )?;
        let pin = match self.objects.pin(g.id) {
            Ok(pin) => pin,
            Err(e) => {
                self.regions.remove(slot);
                return Err(e);
            }
        };
        let r = self.regions.at_mut(slot);
        r.pin = Some(pin);
        let o = self
            .objects
            .pinned(r.pin.as_ref().expect("pinned region"))?;
        for i in 0..bytes / PAGE {
            let frame = o.backing.frames[(r.offset / PAGE + i) as usize];
            if let Err(e) = self.aliases.map_with_ceiling(
                &mut self.hal,
                r.space,
                r.page(i),
                Mapping {
                    frame,
                    access: r.access,
                    user: true,
                },
                r.ceiling,
                payer,
            ) {
                for j in (0..i).rev() {
                    self.aliases
                        .detach(&mut self.hal, g.space, r.page(j))
                        .expect("installed leaf");
                }
                let r = self.regions.remove(slot);
                self.objects
                    .unpin(r.pin.expect("pinned region"))
                    .map_err(|e| e.0)?;
                return Err(e);
            }
        }
        r._storage.publish();
        Ok(())
    }
    /// A word wait is a weak subscription to this exact mapping. The live
    /// region pins its object and both issuers. No token can keep access
    /// alive after unmap, even if the same VMO is mapped at the same base.
    pub(crate) fn word(
        &self,
        s: Space,
        addr: u64,
        wake: bool,
    ) -> Result<(ObjectId, u64, u64), Error> {
        if !addr.is_multiple_of(4)
            || !(quartz_abi::task::MAP_START..quartz_abi::task::MAP_END).contains(&addr)
        {
            return Err(Error::Invalid);
        }
        let slot = self.regions.floor(0, (s.0, addr)).ok_or(Error::Invalid)?;
        let r = self.regions.at(slot);
        if r.space != s || addr - r.base >= r.bytes {
            return Err(Error::Invalid);
        }
        if r.access == Access::ReadExecute || (wake && r.access != Access::ReadWrite) {
            return Err(Error::Denied);
        }
        Ok((r.id, r.offset + (addr - r.base), r.serial))
    }
    // v0 accepts exact mapping extents. Partial ranges must be mapped separately.
    fn region(&self, g: MapGrant, base: u64, bytes: u64) -> Result<u32, Error> {
        let k = self
            .regions
            .find(0, (g.space.0, base))
            .ok_or(Error::Stale)?;
        let r = self.regions.at(k);
        if r.id != g.id || r.bytes != bytes {
            return Err(Error::Stale);
        }
        Ok(k)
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
        let r = self.regions.at_mut(k);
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
        let authority = self.regions.at(k).authority;
        self.remove(k)?;
        Ok(authority)
    }
    // Store the authorizing handles alongside the exact address-space extent.
    pub(crate) fn user_region(&self, g: MapGrant, base: u64, bytes: u64) -> Result<(), Error> {
        let k = self.region(g, base, bytes)?;
        if self.regions.at(k).authority.is_some() {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }
    #[cfg(feature = "lab")]
    pub fn has_user_regions(&self) -> bool {
        self.regions.lower(1, (1, 0)).is_some()
    }
    pub(crate) fn retains_issuer(&self, issuer: crate::cap::Issuer) -> bool {
        (1..=2).any(|t| self.regions.count(t, (1, issuer.ticket())) != 0)
    }
    pub(crate) fn retired_mapping(&mut self) -> Option<[crate::cap::Resolved; 2]> {
        let row = self.regions.release(self.retired?);
        self.retired = row.next;
        row.authority
    }
    pub(crate) fn revoke_branch(&mut self, branch: crate::cap::Branch<'_>) -> bool
    where
        H: crate::hal::RevokeTranslation,
    {
        self.hal.fence_dma(branch);
        let mut removed = false;
        for issuer in branch.issuers() {
            for index in 1..=2 {
                while let Some(k) = self.regions.find(index, (1, issuer.ticket())) {
                    self.retire(k);
                    removed = true;
                }
            }
        }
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
        while let Some(k) = self.first(space) {
            self.retire(k);
        }
    }
    fn first(&self, s: Space) -> Option<u32> {
        self.regions
            .lower(0, (s.0, 0))
            .filter(|&k| self.regions.at(k).space == s)
    }
    /// Only the loader may tear down a fixed private runtime extent.
    /// Partial construction may have published neither or only one region.
    pub(crate) fn retire_runtime(&mut self, space: Space, base: u64, bytes: u64)
    where
        H: crate::hal::RevokeTranslation,
    {
        if let Some(k) = self.regions.find(0, (space.0, base)) {
            let r = self.regions.at(k);
            if r.bytes == bytes && r.authority.is_none() {
                self.retire(k);
            }
        }
    }
    fn retire(&mut self, k: u32)
    where
        H: crate::hal::RevokeTranslation,
    {
        self.regions.unlink(k);
        let r = self.regions.at_mut(k);
        for i in 0..r.bytes / PAGE {
            self.aliases.revoke_leaf(&mut self.hal, r.space, r.page(i));
        }
        self.objects
            .unpin(r.pin.take().expect("pinned region"))
            .map_err(|e| e.0)
            .expect("live region owns pin");
        if r.authority.is_some() {
            r.next = self.retired.replace(k);
        } else {
            self.regions.release(k);
        }
    }
    /// Called only after stopping all threads in this address space.
    pub fn clear_space(&mut self, space: Space) -> Result<(), Error> {
        while let Some(k) = self.first(space) {
            self.remove(k)?;
        }
        Ok(())
    }
    fn remove(&mut self, k: u32) -> Result<(), Error> {
        let r = self.regions.at(k);
        // Retain both indexes until all hardware removals commit.
        // Rollback must never need another heap allocation.
        for i in 0..r.bytes / PAGE {
            let page = r.page(i);
            let old = self.aliases.lookup(r.space, page).expect("live mapping");
            if let Err(e) = self.hal.replace(r.space, page, Some(old), None) {
                for j in (0..i).rev() {
                    let page = r.page(j);
                    let old = self.aliases.lookup(r.space, page).expect("live mapping");
                    self.hal
                        .replace(r.space, page, None, Some(old))
                        .expect("restore mapping");
                }
                return Err(e);
            }
        }
        for i in 0..r.bytes / PAGE {
            let slot = self
                .aliases
                .index(r.space, r.page(i))
                .expect("live mapping");
            self.aliases.cpu.remove(slot);
        }
        let r = self.regions.remove(k);
        self.objects
            .unpin(r.pin.expect("pinned region"))
            .map_err(|e| e.0)
    }
}
impl<H: Translation, const O: usize, const P: usize, const M: usize> Drop
    for Vm<'_, '_, H, O, P, M>
{
    fn drop(&mut self) {
        while let Some(k) = self.regions.lower(0, (0, 0)) {
            self.remove(k).expect("invalidate before releasing frames");
        }
    }
}

#[cfg(test)]
mod audit {
    use super::*;
    use crate::{
        cap::{Branch, CSpaces, Invalidate, References},
        hal::{Frame, RevokeTranslation},
        mem::Bitmap,
    };
    struct TestHal(usize);
    impl Translation for TestHal {
        fn replace(
            &mut self,
            _: Space,
            _: Page,
            _: Option<Mapping>,
            _: Option<Mapping>,
        ) -> Result<(), Error> {
            Ok(())
        }
    }
    impl Frames for TestHal {
        fn zero(&mut self, _: Frame) -> Result<(), Error> {
            Ok(())
        }
    }
    impl RevokeTranslation for TestHal {
        fn invalidate_live(&mut self, _: Space, _: Page, _: Mapping) {
            self.0 += 1;
        }
    }
    type Model<'a> = Vm<'a, 'a, TestHal, 9000, 2, 9000>;
    struct Ledger<'a>(Model<'a>);
    impl References for Ledger<'_> {
        fn acquire(&mut self, id: ObjectId) -> Result<(), Error> {
            self.0.retain(id)
        }
        fn release(&mut self, id: ObjectId) {
            self.0.close(id).unwrap();
        }
        fn retains_issuer(&self, i: crate::cap::Issuer) -> bool {
            self.0.retains_issuer(i)
        }
        fn retired_mapping(&mut self) -> Option<[crate::cap::Resolved; 2]> {
            self.0.retired_mapping()
        }
    }
    struct Cancel;
    impl Invalidate<Ledger<'_>> for Cancel {
        fn transfers(&mut self, _: Branch<'_>) {}
        fn waits(&mut self, _: Branch<'_>) {}
        fn mappings(&mut self, b: Branch<'_>, store: &mut Ledger<'_>) -> bool {
            assert_eq!(b.descendants(), 1);
            store.0.revoke_branch(b)
        }
    }
    #[test]
    fn user_g6_one_revoke_beside_eight_thousand_pins() {
        let mut words = [0; 256];
        let pool = Pool::new(
            Bitmap::seed(
                &mut words,
                Frame::from_address(0).unwrap(),
                &[(0, 8192 * PAGE)],
            )
            .unwrap(),
        );
        let b = Budget::new(
            Cost {
                pages: 8100,
                tables: 50000,
                objects: 8100,
                slots: 8100,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap();
        {
            let mut vm = Model::new(&pool, TestHal(0));
            let id = vm.create(&b, Rights::MANAGE, PAGE).unwrap();
            let mut caps = CSpaces::<_, 2, 8100>::with_directory(Ledger(vm), &b, 128).unwrap();
            let r = Rights::READ | Rights::MAP;
            let all = r | Rights::REVOKE | Rights::DERIVE;
            let root = caps.grant(0, &b, id, all).unwrap();
            let target = caps.derive(0, &b, root, r, None).unwrap();
            let other = caps.grant(0, &b, id, all).unwrap();
            let peer = caps.derive(0, &b, other, r, None).unwrap();

            let unrelated = caps.inspect(0, peer).unwrap();
            let single = caps.inspect(0, target).unwrap();
            for n in 1..=8001 {
                let backing = if n == 4000 {
                    single
                } else {
                    let object = caps.store_mut().0.create(&b, Rights::MANAGE, PAGE).unwrap();
                    let grant = caps.grant(0, &b, object, r).unwrap();
                    caps.store_mut().0.close(object).unwrap();
                    caps.inspect(0, grant).unwrap()
                };
                let g = MapGrant::new(Space(1), Rights::MAP, backing.object, r).unwrap();
                let pair = [unrelated, backing];
                caps.store_mut()
                    .0
                    .map_with_authority(g, n * PAGE, 0, PAGE, Access::Read, Some(pair))
                    .unwrap();
            }
            let walks = caps.store_mut().0.regions.walks();
            let before = caps.store_mut().0.regions.visits();
            assert_eq!(caps.revoke(0, root, &mut Cancel), Ok(1));
            let vm = &caps.store_mut().0;
            let visits = vm.regions.visits() - before;
            assert!(vm.regions.walks() - walks < 4096);
            assert!(visits < 256, "{visits} region comparisons");
            assert_eq!(vm.regions.len(), 8000);
            assert!(vm.retired.is_none());
            assert_eq!(vm.hal.0, 1);
            assert_eq!(caps.revoke(0, other, &mut Cancel), Ok(1));
            assert_eq!(caps.store_mut().0.hal.0, 8001);
            assert_eq!(caps.store_mut().0.metadata_pages(), 0);
        }
        assert_eq!(b.used(), Cost::default());
    }
}
