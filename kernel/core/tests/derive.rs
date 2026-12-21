use quartz_abi::{Error, Kind, Rights as R};
use quartz_core::{cap::*, mem::*};
fn budget() -> Budget<'static> {
    Budget::new(
        Cost {
            objects: 1,
            tables: 2,
            slots: 32,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap()
}
#[test]
fn user_a2_random_subsets_and_badges() {
    let b = budget();
    let mut store = Slab::<_, 1>::new(Kind::Endpoint);
    let o = store.insert(&b, ()).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 1, 4>::with_directory(store, &directory, 1).unwrap();
    let rights = R::DERIVE | R::CALL | R::REVOKE;
    let root = c.grant(0, &b, o, rights).unwrap();
    let marked = c.derive(0, &b, root, rights, Some(7)).unwrap();
    let mut seed = 0x19ac_0731u32;
    for _ in 0..4096 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let requested = R::decode(
            Kind::Endpoint,
            (seed as u64) & (rights | R::RECEIVE | R::GRANT).bits(),
        )
        .unwrap();
        let r = c.derive(0, &b, marked, requested, None);
        if requested.bits() & !rights.bits() != 0 {
            assert_eq!(r, Err(Error::Denied))
        } else {
            let id = r.unwrap();
            let cap = c.lookup(0, id, Kind::Endpoint, R::NONE).unwrap();
            assert_eq!(cap.badge, Some(7));
            assert_eq!(cap.rights, requested);
            c.close(0, id).unwrap();
        }
        assert_eq!(b.used().slots, 2);
    }
    assert_eq!(
        c.derive(0, &b, marked, R::CALL, Some(9)),
        Err(Error::Denied)
    );
    assert_eq!(c.derive(0, &b, root, R::WRITE, None), Err(Error::Denied));
    assert_eq!(b.used().slots, 2)
}
#[test]
fn user_a2_depth_and_missing_derive_are_side_effect_free() {
    let b = budget();
    let mut store = Slab::<_, 1>::new(Kind::Event);
    let o = store.insert(&b, ()).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 1, 16>::with_directory(store, &directory, 1).unwrap();
    let mut id = c.grant(0, &b, o, R::DERIVE | R::WAIT).unwrap();
    let weak = c.derive(0, &b, id, R::WAIT, None).unwrap();
    assert_eq!(c.derive(0, &b, weak, R::WAIT, None), Err(Error::Denied));
    assert!(c.derive(0, &b, id, R::WAIT, Some(1)).is_err());
    // Fill all remaining slots, including levels beyond the old limit.
    for _ in 0..14 {
        id = c.derive(0, &b, id, R::DERIVE, None).unwrap()
    }
    let before = b.used();
    assert_eq!(c.derive(0, &b, id, R::NONE, None), Err(Error::Quota));
    assert_eq!(b.used(), before);
}
#[test]
fn user_a2_full_space_cannot_leak_a_child() {
    let b = budget();
    let mut store = Slab::<_, 1>::new(Kind::Event);
    let o = store.insert(&b, ()).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 1, 1>::with_directory(store, &directory, 1).unwrap();
    let root = c.grant(0, &b, o, R::DERIVE).unwrap();
    let before = b.used();
    assert_eq!(c.derive(0, &b, root, R::NONE, None), Err(Error::Quota));
    assert_eq!(b.used(), before);
    c.close(0, root).unwrap();
    c.store_mut().close(o).unwrap();
    assert_eq!(b.used(), Cost::default())
}
