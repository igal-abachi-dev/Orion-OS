use core::cell::Cell;
use quartz_abi::{Error, Kind};
use quartz_core::mem::*;
struct Object<'a>(&'a Cell<u32>);
impl Drop for Object<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}
#[test]
fn mem_b3_last_pin_reclaims_exactly_once() {
    let dropped = Cell::new(0);
    let budget = Budget::new(
        Cost {
            objects: 1,
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut slab = Slab::<Object<'_>, 1>::new(Kind::Event);
    let id = slab.insert(&budget, Object(&dropped)).unwrap();
    assert_eq!(budget.used().objects, 1);
    assert_eq!(budget.used().tables, 1);
    assert!(matches!(slab.get(id, Kind::Vmo), Err(Error::Denied)));
    let mut other = Slab::<u8, 1>::new(Kind::Vmo);
    assert_eq!(other.insert(&budget, 12), Err(Error::Quota));
    slab.retain(id).unwrap();
    let pin = slab.pin(id).unwrap();
    slab.close(id).unwrap();
    assert!(slab.get(id, Kind::Event).is_ok());
    slab.close(id).unwrap();
    assert_eq!(slab.close(id), Err(Error::Stale));
    assert!(slab.get(id, Kind::Event).is_err());
    assert!(slab.pin(id).is_err());
    assert_eq!(dropped.get(), 0);
    assert_eq!(slab.pinned(&pin).unwrap().0.get(), 0);
    assert_eq!(budget.used().objects, 1);
    slab.unpin(pin).unwrap();
    assert_eq!(dropped.get(), 1);
    assert_eq!(budget.used(), Cost::default());
    let next = slab.insert(&budget, Object(&dropped)).unwrap();
    assert_ne!(id, next);
    assert_eq!(slab.retain(id), Err(Error::Stale));
    assert_eq!(slab.close(id), Err(Error::Stale));
    slab.close(next).unwrap();
    assert_eq!(dropped.get(), 2);
}
#[test]
fn mem_b3_quota_failure_does_not_consume_slot() {
    let poor = Budget::new(
        Cost {
            objects: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let rich = Budget::new(
        Cost {
            objects: 2,
            tables: 2,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut s = Slab::<u8, 1>::new(Kind::Event);
    assert_eq!(s.insert(&poor, 1), Err(Error::Quota));
    assert_eq!(poor.used(), Cost::default());
    let id = s.insert(&rich, 2).unwrap();
    assert_eq!(s.insert(&rich, 3), Err(Error::Quota));
    assert_eq!(rich.used().objects, 1);
    assert_eq!(s.get(id, Kind::Event), Ok(&2));
    drop(s);
    assert_eq!(rich.used(), Cost::default());
}
#[test]
fn mem_b3_foreign_pin_returns_to_owner() {
    let b = Budget::new(
        Cost {
            objects: 2,
            tables: 2,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut a = Slab::<u8, 1>::new(Kind::Vmo);
    let mut other = Slab::<u8, 1>::new(Kind::Vmo);
    let id = a.insert(&b, 1).unwrap();
    let foreign = other.insert(&b, 2).unwrap();
    assert_eq!(other.close(id), Err(Error::Stale));
    let pin = a.pin(id).unwrap();
    a.close(id).unwrap();
    assert_eq!(other.pinned(&pin), Err(Error::Stale));
    let (err, pin) = other.unpin(pin).unwrap_err();
    assert_eq!(err, Error::Stale);
    a.unpin(pin).unwrap();
    other.close(foreign).unwrap();
    assert_eq!(b.used(), Cost::default());
}
