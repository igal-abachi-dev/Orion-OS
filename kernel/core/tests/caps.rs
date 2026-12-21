use quartz_abi::{CapId, Error, Kind, Rights as R};
use quartz_core::{cap::*, mem::*};
fn budget(slots: u64) -> Budget<'static> {
    Budget::new(
        Cost {
            objects: 4,
            tables: 32,
            slots,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap()
}
#[test]
fn user_a1_caller_type_rights_and_reuse() {
    let b = budget(2);
    let mut objects = Slab::<_, 1>::new(Kind::Event);
    let o = objects.insert(&b, 1).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 2, 1>::with_directory(objects, &directory, 1).unwrap();
    let a = c.grant(0, &b, o, R::WAIT).unwrap();
    assert_ne!(a.raw(), 0);
    assert!(c.lookup(1, a, Kind::Event, R::WAIT).is_err());
    let other = c.grant(1, &b, o, R::SIGNAL).unwrap();
    assert_ne!(a, other);
    assert!(c.lookup(1, a, Kind::Event, R::NONE).is_err());
    assert!(c.lookup(0, a, Kind::Vmo, R::NONE).is_err());
    assert!(c.lookup(0, a, Kind::Event, R::SIGNAL).is_err());
    assert!(c.lookup(9, other, Kind::Event, R::SIGNAL).is_err());
    assert!(c.close(1, a).is_err());
    c.close(0, a).unwrap();
    assert!(c.close(0, a).is_err());
    assert_eq!(b.used().slots, 1);
    let replacement = c.grant(0, &b, o, R::WAIT).unwrap();
    assert_eq!(a.slot(), replacement.slot());
    assert_ne!(a.generation(), replacement.generation());
    assert!(c.lookup(0, a, Kind::Event, R::WAIT).is_err());
    assert_eq!(
        c.lookup(0, replacement, Kind::Event, R::WAIT)
            .unwrap()
            .object,
        o
    );
    c.store_mut().close(o).unwrap();
    c.close(0, replacement).unwrap();
    assert_eq!(b.used().objects, 1);
    c.close(1, other).unwrap();
    assert_eq!(b.used(), Cost::default());
}
#[test]
fn user_a1_generation_exhaustion_is_permanent() {
    let b = budget(1);
    let mut objects = Slab::<_, 1>::new(Kind::Event);
    let o = objects.insert(&b, 1).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 1, 2, 2>::with_directory(objects, &directory, 1).unwrap();
    for slot in 0..2 {
        for generation in 1..=2 {
            let id = c.grant(0, &b, o, R::WAIT).unwrap();
            assert_eq!(id, CapId::new(slot, generation).unwrap());
            assert_eq!(c.grant(0, &b, o, R::WAIT), Err(Error::Quota));
            c.close(0, id).unwrap();
        }
    }
    assert_eq!(c.grant(0, &b, o, R::WAIT), Err(Error::Quota));
    assert_eq!(b.used().slots, 0);
}
#[test]
fn user_a1_failed_insert_and_teardown_do_not_leak() {
    let b = budget(1);
    let mut objects = Slab::<_, 1>::new(Kind::Event);
    let stale = objects.insert(&b, 1).unwrap();
    objects.close(stale).unwrap();
    let o = objects.insert(&b, 1).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 1, 1>::with_directory(objects, &directory, 1).unwrap();
    assert!(c.grant(0, &b, stale, R::WAIT).is_err());
    assert!(c.grant(0, &b, o, R::EXECUTE).is_err());
    assert_eq!(b.used().slots, 0);
    let id = c.grant(0, &b, o, R::WAIT).unwrap();
    assert_eq!(id.generation(), 1);
    c.store_mut().close(o).unwrap();
    drop(c);
    assert_eq!(b.used(), Cost::default());
}
