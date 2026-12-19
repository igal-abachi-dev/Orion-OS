use super::*;
use crate::hal::{Buffer, UserAccess};

/// Exclusive borrow pins both the address space and its backing regions.
/// Even a forgotten window cannot be resumed after the borrow ends.
#[must_use]
pub struct CopyWindow<'w, 'a, 'b, H: UserAccess, const O: usize, const P: usize, const M: usize> {
    vm: &'w mut Vm<'a, 'b, H, O, P, M>,
    space: Space,
    addr: u64,
    end: u64,
    buffer: Buffer<'w>,
    _pins: Charge<'w>,
}
impl<'a, 'b, H: UserAccess, const O: usize, const P: usize, const M: usize> Vm<'a, 'b, H, O, P, M> {
    pub fn copy(
        &mut self,
        b: &Budget<'_>,
        space: Space,
        addr: u64,
        buffer: Buffer<'_>,
    ) -> Result<(), Error> {
        self.pin_copy(b, space, addr, buffer)?.finish()
    }
    pub fn pin_copy<'w>(
        &'w mut self,
        b: &'w Budget<'_>,
        space: Space,
        addr: u64,
        buffer: Buffer<'w>,
    ) -> Result<CopyWindow<'w, 'a, 'b, H, O, P, M>, Error> {
        let (len, write) = match &buffer {
            Buffer::FromUser(v) => (v.len(), false),
            Buffer::ToUser(v) => (v.len(), true),
        };
        let end = addr.checked_add(len as u64).ok_or(Error::Invalid)?;
        if len == 0 || addr < PAGE || end > 1 << 47 {
            return Err(Error::Invalid);
        }
        let first = addr / PAGE;
        let stop = end.div_ceil(PAGE);
        if stop - first > 4 {
            return Err(Error::Quota);
        }
        let pins = b.charge(Cost {
            pinned: stop - first,
            ..Cost::default()
        })?;
        for i in first..stop {
            let page = Page::from_address(i * PAGE)?;
            let m = self.lookup(space, page).ok_or(Error::Invalid)?;
            if !m.user || write && m.access != Access::ReadWrite {
                return Err(Error::Denied);
            }
            self.hal.verify(space, page, m)?;
        }
        Ok(CopyWindow {
            vm: self,
            space,
            addr,
            end,
            buffer,
            _pins: pins,
        })
    }
}
impl<H: UserAccess, const O: usize, const P: usize, const M: usize>
    CopyWindow<'_, '_, '_, H, O, P, M>
{
    // A competing request under the BSP lock may only mutate disjoint pages.
    fn disjoint(&self, g: MapGrant, base: u64, bytes: u64) -> Result<(), Error> {
        if self.space == g.space
            && base < self.end
            && base.checked_add(bytes).ok_or(Error::Invalid)? > self.addr
        {
            return Err(Error::Busy);
        }
        Ok(())
    }
    pub fn unmap(&mut self, g: MapGrant, base: u64, bytes: u64) -> Result<(), Error> {
        self.disjoint(g, base, bytes)?;
        self.vm.unmap(g, base, bytes)
    }
    pub fn protect(
        &mut self,
        g: MapGrant,
        base: u64,
        bytes: u64,
        access: Access,
    ) -> Result<(), Error> {
        self.disjoint(g, base, bytes)?;
        self.vm.protect(g, base, bytes, access)
    }
    pub fn finish(self) -> Result<(), Error> {
        self.vm.hal.transfer(self.space, self.addr, self.buffer)
    }
}
