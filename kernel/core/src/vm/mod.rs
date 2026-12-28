//! All CPU and device aliases in one bounded, BSP-serialized ledger.
//! Both indexes live in the same charged row. HAL failure unlinks it.
use crate::hal::{Access, Frame, Mapping, Page, Space, Translation};
use crate::mem::{Budget, Indexed, Keys};
use crate::mem::{Charge, Cost};
use quartz_abi::Error;

#[derive(Clone, Copy)]
struct Alias {
    key: (Space, Page),
    mapping: Mapping,
    ceiling: Access,
}
impl Keys for Alias {
    fn key(&self, t: usize) -> (u64, u64) {
        if t == 0 {
            (self.key.0.0, self.key.1.address())
        } else {
            (self.mapping.frame.address(), self.mapping.access as u64)
        }
    }
}
impl Keys for (Frame, Charge<'_>) {
    fn key(&self, t: usize) -> (u64, u64) {
        (
            self.0.address(),
            if t == 0 { 0 } else { self.1.payer_key() },
        )
    }
}
pub struct Aliases<'a, const N: usize> {
    cpu: Indexed<'a, Alias, 48, 2>,
    dma: Indexed<'a, (Frame, Charge<'a>), 24, 2>,
}
impl<const N: usize> Default for Aliases<'_, N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<'a, const N: usize> Aliases<'a, N> {
    pub const fn new() -> Self {
        Self {
            cpu: Indexed::new(),
            dma: Indexed::new(),
        }
    }
    /// Writable CPU, executable CPU and device-write counts.
    pub fn counts(&self, frame: Frame) -> (usize, usize, usize) {
        let f = frame.address();
        (
            self.cpu.count(1, (f, Access::ReadWrite as u64)),
            self.cpu.count(1, (f, Access::ReadExecute as u64)),
            self.dma.count(0, (f, 0)),
        )
    }
    fn check(&self, m: Mapping) -> Result<(), Error> {
        let (w, x, d) = self.counts(m.frame);
        match m.access {
            Access::ReadExecute if w != 0 || d != 0 => Err(Error::Denied),
            Access::ReadWrite if x != 0 => Err(Error::Denied),
            _ => Ok(()),
        }
    }
    pub fn dma_write(&mut self, payer: &'a Budget<'a>, f: Frame) -> Result<(), Error> {
        if self.counts(f).1 != 0 {
            return Err(Error::Denied);
        }
        let pin = payer.charge(Cost {
            pinned: 1,
            ..Cost::default()
        })?;
        self.dma.insert(payer, N, (f, pin))?;
        Ok(())
    }
    /// Called by the lease owner only after the device has been fenced.
    pub fn dma_end(&mut self, payer: &Budget<'_>, f: Frame) -> Result<(), Error> {
        let i = self
            .dma
            .find(1, (f.address(), core::ptr::from_ref(payer).addr() as u64))
            .ok_or(Error::Stale)?;
        drop(self.dma.remove(i));
        Ok(())
    }
    fn index(&self, s: Space, p: Page) -> Result<u32, Error> {
        self.cpu.find(0, (s.0, p.address())).ok_or(Error::Stale)
    }
    pub fn lookup(&self, s: Space, p: Page) -> Option<Mapping> {
        Some(self.cpu.at(self.index(s, p).ok()?).mapping)
    }
    pub fn map(
        &mut self,
        payer: &'a Budget<'a>,
        h: &mut impl Translation,
        s: Space,
        p: Page,
        m: Mapping,
    ) -> Result<(), Error> {
        self.map_with_ceiling(h, s, p, m, m.access, payer)
    }
    fn map_with_ceiling(
        &mut self,
        h: &mut impl Translation,
        s: Space,
        p: Page,
        m: Mapping,
        ceiling: Access,
        budget: &'a Budget<'a>,
    ) -> Result<(), Error> {
        if m.access != Access::Read && m.access != ceiling {
            return Err(Error::Denied);
        }
        if self.index(s, p).is_ok() {
            return Err(Error::Busy);
        }
        self.check(m)?;
        let i = self.cpu.insert(
            budget,
            N,
            Alias {
                key: (s, p),
                mapping: m,
                ceiling,
            },
        )?;
        if let Err(e) = h.replace(s, p, None, Some(m)) {
            self.cpu.remove(i);
            return Err(e);
        }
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
        let mut a = *self.cpu.at(i);
        if access != Access::Read && access != a.ceiling {
            return Err(Error::Denied);
        }
        let old = a.mapping;
        a.mapping.access = access;
        self.check(a.mapping)?;
        h.replace(s, p, Some(old), Some(a.mapping))?;
        self.cpu.change(i, 1, |old| *old = a);
        Ok(())
    }
    fn revoke_leaf(&mut self, h: &mut impl crate::hal::RevokeTranslation, s: Space, p: Page) {
        let i = self.index(s, p).expect("live region owns alias");
        let leaf = self.cpu.at(i);
        h.invalidate_live(s, p, leaf.mapping);
        self.cpu.remove(i);
    }
    pub fn unmap(&mut self, h: &mut impl Translation, s: Space, p: Page) -> Result<(), Error> {
        self.detach(h, s, p)?;
        Ok(())
    }
    fn detach(&mut self, h: &mut impl Translation, s: Space, p: Page) -> Result<(), Error> {
        let i = self.index(s, p)?;
        h.replace(s, p, self.lookup(s, p), None)?;
        self.cpu.remove(i);
        Ok(())
    }
}
mod object;
#[cfg(test)]
mod usercopy_tests;
pub use object::{CopyWindow, MapGrant, Vm};

#[cfg(test)]
mod scale {
    use super::*;
    use crate::hal::PAGE_BYTES;
    struct Fake;
    impl Translation for Fake {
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
    #[test]
    fn user_g6_alias_work_by_extent() {
        for mib in [8, 64, 256] {
            let n = mib * 256;
            let b = Budget::new(
                Cost {
                    tables: 10_000,
                    ..Cost::default()
                },
                Cost::default(),
            )
            .unwrap();
            let mut a = Aliases::<65536>::new();
            let mut h = Fake;
            let page = |i: u64| Page::from_address((i + 1) * PAGE_BYTES).unwrap();
            for i in 0..n {
                let frame = Frame::from_address(i * PAGE_BYTES).unwrap();
                a.map(
                    &b,
                    &mut h,
                    Space(3),
                    page(i),
                    Mapping {
                        frame,
                        user: true,
                        access: Access::ReadWrite,
                    },
                )
                .unwrap();
                assert_eq!(a.counts(frame), (1, 0, 0));
            }
            extern crate std;
            let steps = a.cpu.visits();
            std::println!(
                "extent_mib={mib} comparisons={steps} directory_walks={} pages={}",
                a.cpu.walks(),
                a.cpu.pages()
            );
            assert!(steps < 512 * n, "{mib} MiB {steps} comparisons");
            for i in 0..n {
                let k = (i * 4051) % n;
                a.unmap(&mut h, Space(3), page(k)).unwrap();
            }
            assert_eq!(b.used(), Cost::default());
        }
    }
}
