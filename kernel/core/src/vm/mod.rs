//! All CPU and device aliases in one bounded, BSP-serialized ledger.
//! Counts are derived from live records to avoid a second, fallible index.
use crate::hal::{Access, Frame, Mapping, Page, Space, Translation};
use quartz_abi::Error;

#[derive(Clone, Copy)]
struct Alias {
    key: (Space, Page),
    mapping: Mapping,
    ceiling: Access,
}
pub struct Aliases<const N: usize> {
    cpu: [Option<Alias>; N],
    dma: [Option<Frame>; N],
}
impl<const N: usize> Default for Aliases<N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize> Aliases<N> {
    pub const fn new() -> Self {
        Self {
            cpu: [None; N],
            dma: [None; N],
        }
    }
    /// Writable CPU, executable CPU and device-write counts.
    pub fn counts(&self, frame: Frame) -> (usize, usize, usize) {
        let (mut w, mut x) = (0, 0);
        for a in self
            .cpu
            .iter()
            .flatten()
            .filter(|a| a.mapping.frame == frame)
        {
            match a.mapping.access {
                Access::ReadWrite => w += 1,
                Access::ReadExecute => x += 1,
                Access::Read => {}
            }
        }
        (w, x, self.dma.iter().filter(|f| **f == Some(frame)).count())
    }
    fn check(&self, m: Mapping) -> Result<(), Error> {
        let (w, x, d) = self.counts(m.frame);
        match m.access {
            Access::ReadExecute if w != 0 || d != 0 => Err(Error::Denied),
            Access::ReadWrite if x != 0 => Err(Error::Denied),
            _ => Ok(()),
        }
    }
    pub fn dma_write(&mut self, f: Frame) -> Result<(), Error> {
        if self.counts(f).1 != 0 {
            return Err(Error::Denied);
        }
        *self
            .dma
            .iter_mut()
            .find(|s| s.is_none())
            .ok_or(Error::Quota)? = Some(f);
        Ok(())
    }
    /// Called by the lease owner only after the device has been fenced.
    pub fn dma_end(&mut self, f: Frame) -> Result<(), Error> {
        *self
            .dma
            .iter_mut()
            .find(|s| **s == Some(f))
            .ok_or(Error::Stale)? = None;
        Ok(())
    }
    fn index(&self, s: Space, p: Page) -> Result<usize, Error> {
        self.cpu
            .iter()
            .position(|x| x.is_some_and(|a| a.key == (s, p)))
            .ok_or(Error::Stale)
    }
    pub fn lookup(&self, s: Space, p: Page) -> Option<Mapping> {
        Some(self.cpu[self.index(s, p).ok()?]?.mapping)
    }
    pub fn map(
        &mut self,
        h: &mut impl Translation,
        s: Space,
        p: Page,
        m: Mapping,
    ) -> Result<(), Error> {
        self.map_with_ceiling(h, s, p, m, m.access)
    }
    fn map_with_ceiling(
        &mut self,
        h: &mut impl Translation,
        s: Space,
        p: Page,
        m: Mapping,
        ceiling: Access,
    ) -> Result<(), Error> {
        if m.access != Access::Read && m.access != ceiling {
            return Err(Error::Denied);
        }
        if self.index(s, p).is_ok() {
            return Err(Error::Busy);
        }
        self.check(m)?;
        let slot = self
            .cpu
            .iter_mut()
            .find(|v| v.is_none())
            .ok_or(Error::Quota)?;
        h.replace(s, p, None, Some(m))?;
        *slot = Some(Alias {
            key: (s, p),
            mapping: m,
            ceiling,
        });
        Ok(())
    }
    pub fn protect(
        &mut self,
        h: &mut impl Translation,
        s: Space,
        p: Page,
        access: Access,
    ) -> Result<(), Error> {
        let i = self.index(s, p)?;
        let mut a = self.cpu[i].ok_or(Error::Stale)?;
        if access != Access::Read && access != a.ceiling {
            return Err(Error::Denied);
        }
        let old = a.mapping;
        a.mapping.access = access;
        self.check(a.mapping)?;
        h.replace(s, p, Some(old), Some(a.mapping))?;
        self.cpu[i] = Some(a);
        Ok(())
    }
    fn revoke_leaf(&mut self, h: &mut impl crate::hal::RevokeTranslation, s: Space, p: Page) {
        let i = self.index(s, p).expect("live region owns alias");
        let leaf = self.cpu[i].expect("live alias");
        h.invalidate_live(s, p, leaf.mapping);
        self.cpu[i] = None;
    }
    pub fn unmap(&mut self, h: &mut impl Translation, s: Space, p: Page) -> Result<(), Error> {
        let i = self.index(s, p)?;
        h.replace(s, p, self.lookup(s, p), None)?;
        self.cpu[i] = None;
        Ok(())
    }
}
mod object;
#[cfg(test)]
mod usercopy_tests;
pub use object::{CopyWindow, MapGrant, Vm};
