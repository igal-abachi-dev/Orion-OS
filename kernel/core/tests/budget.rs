use quartz_abi::Error;
use quartz_core::{hal::*, mem::*};
#[derive(Default)]
struct Ram {
    dirty: [u8; 4],
    bad: Option<u64>,
}
impl Frames for Ram {
    fn zero(&mut self, f: Frame) -> Result<(), Error> {
        if self.bad == Some(f.index()) {
            return Err(Error::Busy);
        }
        self.dirty[f.index() as usize] = 0;
        Ok(())
    }
}
#[test]
fn mem_b2_quota_reserve_and_rollback() {
    let root = Budget::new(Cost::pages(4), Cost::pages(1)).unwrap();
    assert!(root.child(Cost::pages(4)).is_err());
    assert_eq!(root.used(), Cost::default());
    {
        let child = root.child(Cost::pages(3)).unwrap();
        let grand = child.child(Cost::pages(2)).unwrap();
        assert!(child.charge(Cost::pages(2)).is_err());
        assert_eq!(child.used(), Cost::pages(2));
        assert!(grand.charge(Cost::pages(3)).is_err());
        assert!(root.charge(Cost::pages(1)).is_err());
        assert_eq!(root.used(), Cost::pages(3));
    }
    assert_eq!(root.used(), Cost::default());
    assert!(root.charge(Cost::pages(u64::MAX)).is_err());
    assert_eq!(root.available(), Cost::pages(3));
}
#[test]
fn mem_b2_zero_before_reuse_and_rollback_partial() {
    let mut words = [0; 2];
    let bitmap = Pool::new(
        Bitmap::seed(
            &mut words,
            Frame::from_address(0).unwrap(),
            &[(0, 4 * 4096)],
        )
        .unwrap(),
    );
    let budget = Budget::new(Cost::pages(10), Cost::pages(1)).unwrap();
    let mut ram = Ram {
        dirty: [17; 4],
        bad: Some(2),
    };
    assert!(bitmap.take_zeroed::<2>(&budget, &mut ram).is_err());
    assert_eq!(bitmap.remaining(), 3);
    assert_eq!(budget.used(), Cost::default());
    ram.bad = None;
    assert!(bitmap.take_zeroed::<4>(&budget, &mut ram).is_err());
    assert_eq!(bitmap.remaining(), 3);
    assert_eq!(budget.used(), Cost::default());
    let pages = bitmap.take_zeroed::<2>(&budget, &mut ram).unwrap();
    let other = Budget::new(Cost::pages(100), Cost::default()).unwrap();
    assert!(bitmap.take_zeroed::<1>(&other, &mut ram).is_err());
    assert_eq!(other.used(), Cost::default());
    assert_eq!(bitmap.remaining(), 1);
    assert_eq!(budget.used(), Cost::pages(2));
    assert_eq!(ram.dirty, [17, 0, 0, 17]);
    let f = pages.frames()[0];
    ram.dirty[f.index() as usize] = 99;
    bitmap.release(pages).unwrap();
    let again = bitmap.take_zeroed::<1>(&budget, &mut ram).unwrap();
    assert_eq!(again.frames()[0], f);
    assert_eq!(ram.dirty[f.index() as usize], 0);
    bitmap.release(again).unwrap();
    assert_eq!(bitmap.remaining(), 3);
    assert_eq!(budget.used(), Cost::default());
}
