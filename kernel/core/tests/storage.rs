use quartz_abi::{Error, Kind, Rights};

#[test]
fn user_e2_retain_only_last_object_releases_spill_metadata() {
    let b = Budget::new(
        Cost {
            tables: 128,
            objects: 1024,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut s = Slab::<_, 1024>::new(Kind::Process);
    let mut ids: Vec<_> = (0..1024).map(|v| s.insert(&b, v).unwrap()).collect();
    let last = ids.pop().unwrap();
    for id in ids {
        s.close(id).unwrap();
    }
    assert_eq!(s.metadata_pages(), 1);
    assert_eq!(b.used().tables, 1);
    assert_eq!(s.get(last, Kind::Process), Ok(&1023));
    let next = s.insert(&b, 1024).unwrap();
    assert_eq!(s.get(last, Kind::Process), Ok(&1023));
    s.close(next).unwrap();
    s.close(last).unwrap();
    assert_eq!(s.metadata_pages(), 0);
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_e2_directory_retains_generations_and_is_charged_until_teardown() {
    let b = Budget::new(
        Cost {
            tables: 3,
            slots: 2,
            objects: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut s = Slab::<_, 1>::new(Kind::Event);
    let id = s.insert(&b, ()).unwrap();
    let mut caps = CSpaces::<_, 2, 128>::with_directory(s, &b, 1).unwrap();
    let old = caps.grant(1, &b, id, Rights::WAIT).unwrap();
    assert_eq!(b.used().tables, 3);
    caps.close(1, old).unwrap();
    assert_eq!(b.used().tables, 2);
    let fresh = caps.grant(1, &b, id, Rights::WAIT).unwrap();
    assert_ne!(old, fresh);
    assert!(caps.inspect(1, old).is_err());
    drop(caps);
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_e2_live_handle_page_cannot_subsidize_another_budget() {
    let a = Budget::new(
        Cost {
            objects: 1,
            tables: 2,
            slots: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let b = Budget::new(
        Cost {
            slots: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut store = Slab::<_, 1>::new(Kind::Event);
    let id = store.insert(&a, ()).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut caps = CSpaces::<_, 1, 64>::with_directory(store, &directory, 1).unwrap();
    let h = caps.grant(0, &a, id, Rights::WAIT).unwrap();
    assert_eq!(caps.grant(0, &b, id, Rights::WAIT), Err(Error::Quota));
    assert_eq!(b.usage(Allocation::Handle).peak_live, 0);
    let poor = Budget::new(
        Cost {
            objects: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    assert_eq!(
        Slab::<_, 4>::new(Kind::Vmo).insert(&poor, 1u64),
        Err(Error::Quota)
    );
    assert_eq!(poor.usage(Allocation::Object(Kind::Vmo)).peak_live, 0);
    assert_eq!(b.used(), Cost::default());
    caps.close(0, h).unwrap();
    assert_eq!(a.used().tables, 1);
}

#[test]
fn user_e2_zero_callbacks_cannot_spend_the_reserve() {
    use quartz_core::{hal::*, vm::Vm};
    struct Reenter<'a>(&'a Pool<'a>, &'a Budget<'a>, Option<Pages<'a, 'a, 1>>);
    struct Zero;
    impl Frames for Zero {
        fn zero(&mut self, _: Frame) -> Result<(), Error> {
            Ok(())
        }
    }
    impl Frames for Reenter<'_> {
        fn zero(&mut self, _: Frame) -> Result<(), Error> {
            if self.2.is_none() {
                self.2 = self.0.take_zeroed(self.1, &mut Zero).ok();
            }
            assert!(self.0.remaining() >= 1);
            Ok(())
        }
    }
    impl Translation for Reenter<'_> {
        fn replace(
            &mut self,
            _: Space,
            _: Page,
            _: Option<Mapping>,
            _: Option<Mapping>,
        ) -> Result<(), Error> {
            panic!()
        }
    }
    let mut words = [0; 2];
    let pool = Pool::new(
        Bitmap::seed(
            &mut words,
            Frame::from_address(0).unwrap(),
            &[(0, 4096 * 4)],
        )
        .unwrap(),
    );
    let b = Budget::new(
        Cost {
            pages: 3,
            tables: 8,
            objects: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut vm = Vm::<_, 1, 2, 2>::new(&pool, Reenter(&pool, &b, None));
    let id = vm.create(&b, Rights::MANAGE, 8192).unwrap();
    assert_eq!(pool.remaining(), 1);
    vm.close(id).unwrap();
    assert_eq!(pool.remaining(), 3);
}
use quartz_core::{cap::CSpaces, mem::*};

#[test]
fn user_e2_guaranteed_floor_borrowed_headroom_and_pressure() {
    let parent = Budget::new(Cost::pages(12), Cost::pages(2)).unwrap();
    assert!(
        parent
            .child_with_limits(Cost::pages(3), Cost::pages(2))
            .is_err()
    );
    let a = parent
        .child_with_limits(Cost::pages(3), Cost::pages(9))
        .unwrap();
    let b = parent
        .child_with_limits(Cost::pages(2), Cost::pages(9))
        .unwrap();
    assert_eq!(parent.used(), Cost::pages(5));
    let burst = a.charge(Cost::pages(8)).unwrap();
    assert_eq!(parent.used(), Cost::pages(10));
    let floor = b.charge(Cost::pages(2)).unwrap();
    assert!(b.charge(Cost::pages(1)).is_err());
    assert_eq!(b.used(), Cost::pages(2));
    assert_eq!(parent.take_pressure_change(), Some(true));
    assert_eq!(parent.take_pressure_change(), None);
    drop(floor);
    assert_eq!(parent.used(), Cost::pages(10));
    drop(burst);
    assert_eq!(parent.take_pressure_change(), Some(false));
    drop((a, b));
    assert_eq!(parent.used(), Cost::default());
}

#[test]
fn user_e2_mixed_cost_rollback_and_nested_reservation() {
    let limit = Cost {
        pages: 12,
        slots: 6,
        ..Cost::default()
    };
    let parent = Budget::new(limit, Cost::default()).unwrap();
    let b = parent.child_with_limits(Cost::pages(2), limit).unwrap();
    let child = b.child_with_limits(Cost::pages(4), limit).unwrap();
    let busy = parent
        .charge(Cost {
            slots: 6,
            ..Cost::default()
        })
        .unwrap();
    let before = parent.used();
    assert!(child.charge(limit).is_err());
    assert_eq!(parent.used(), before);
    assert_eq!(child.used(), Cost::default());
    drop(busy);
    let first = child.charge(Cost::pages(2)).unwrap();
    let second = child.charge(Cost::pages(9)).unwrap();
    assert_eq!(parent.used(), Cost::pages(11));
    drop(first);
    assert_eq!(parent.used(), Cost::pages(9));
    drop(second);
    assert_eq!(parent.used(), Cost::pages(4));
    drop(child);
    assert_eq!(parent.used(), Cost::pages(2));
    drop(b);
    assert_eq!(parent.used(), Cost::default());
}

#[test]
fn user_e2_object_pages_and_handles_grow_then_reclaim() {
    let b = Budget::new(
        Cost {
            tables: 32,
            objects: 128,
            slots: 128,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut s = Slab::<_, 128>::new(Kind::Process);
    let ids: Vec<_> = (0..128).map(|i| s.insert(&b, i as u64).unwrap()).collect();
    assert!(b.used().tables > 1 && b.used().tables < 32);
    let usage = b.usage(Allocation::Object(Kind::Process));
    assert_eq!((usage.live, usage.payload_bytes), (128, 1024));
    assert!(usage.overhead_bytes > 0);
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut cs = CSpaces::<_, 4, 128>::with_directory(s, &directory, 1).unwrap();
    let handles: Vec<_> = ids
        .iter()
        .map(|&id| cs.grant(3, &b, id, Rights::WAIT).unwrap())
        .collect();
    assert_eq!(cs.grant(2, &b, ids[0], Rights::WAIT), Err(Error::Quota));
    assert_eq!(b.usage(Allocation::Handle).live, 128);
    for &h in &handles {
        cs.close(3, h).unwrap();
    }
    let next = cs.grant(3, &b, ids[0], Rights::WAIT).unwrap();
    assert_ne!(next, handles[0]);
    assert!(cs.inspect(3, handles[0]).is_err());
    cs.close(3, next).unwrap();
    for id in ids {
        cs.store_mut().close(id).unwrap();
    }
    assert_eq!(b.usage(Allocation::Object(Kind::Process)).live, 0);
    assert_eq!(b.usage(Allocation::Handle).peak_live, 128);
    assert_eq!(b.used(), Cost::default());
}
