use quartz_abi::Error;
use quartz_core::{hal::*, mem::*, vm::*};
struct Fake(bool);
impl Translation for Fake {
    fn replace(
        &mut self,
        _: Space,
        _: Page,
        _: Option<Mapping>,
        _: Option<Mapping>,
    ) -> Result<(), Error> {
        if self.0 { Err(Error::Quota) } else { Ok(()) }
    }
}
fn one(a: Access) -> Mapping {
    Mapping {
        frame: Frame::from_address(0x1000).unwrap(),
        access: a,
        user: true,
    }
}
#[test]
fn mem_c1_exclusion_ceiling_and_dma() {
    let payer = Budget::new(
        Cost {
            tables: 8,
            pinned: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut l = Aliases::<8>::new();
    let mut h = Fake(false);
    let rw = one(Access::ReadWrite);
    let rx = one(Access::ReadExecute);
    let a = Space(0);
    let b = Space(1);
    let p = Page::from_address(0x2000).unwrap();
    l.map(&payer, &mut h, a, p, rw).unwrap();
    assert_eq!(l.map(&payer, &mut h, b, p, rx), Err(Error::Denied));
    l.protect(&mut h, a, p, Access::Read).unwrap();
    assert_eq!(
        l.protect(&mut h, a, p, Access::ReadExecute),
        Err(Error::Denied)
    );
    l.map(&payer, &mut h, b, p, rx).unwrap();
    assert_eq!(l.dma_write(&payer, rx.frame), Err(Error::Denied));
    assert_eq!(
        l.protect(&mut h, a, p, Access::ReadWrite),
        Err(Error::Denied)
    );
    assert_eq!(l.counts(rx.frame), (0, 1, 0));
    l.unmap(&mut h, b, p).unwrap();
    l.dma_write(&payer, rx.frame).unwrap();
    assert_eq!(l.map(&payer, &mut h, b, p, rx), Err(Error::Denied));
    l.dma_end(&payer, rx.frame).unwrap();
    assert_eq!(l.dma_end(&payer, rx.frame), Err(Error::Stale));
    l.protect(&mut h, a, p, Access::ReadWrite).unwrap();
    assert_eq!(l.counts(rx.frame), (1, 0, 0));
}
#[test]
fn mem_c1_mapping_failure_never_changes_ledger() {
    let payer = Budget::new(
        Cost {
            tables: 8,
            pinned: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut l = Aliases::<1>::new();
    let mut h = Fake(true);
    let rw = one(Access::ReadWrite);
    let a = Space(1);
    let p = Page::from_address(0x2000).unwrap();
    assert_eq!(l.map(&payer, &mut h, a, p, rw), Err(Error::Quota));
    assert_eq!(payer.used(), Cost::default());
    assert_eq!(l.counts(rw.frame), (0, 0, 0));
    h.0 = false;
    l.map(&payer, &mut h, a, p, rw).unwrap();
    assert_eq!(payer.used().tables, 1);
    assert_eq!(l.map(&payer, &mut h, a, p, rw), Err(Error::Busy));
    h.0 = true;
    assert_eq!(l.unmap(&mut h, a, p), Err(Error::Quota));
    assert_eq!(payer.used().tables, 1);
    assert_eq!(l.protect(&mut h, a, p, Access::Read), Err(Error::Quota));
    assert_eq!(l.counts(rw.frame), (1, 0, 0));
    assert_eq!(l.lookup(a, p), Some(rw));
}
