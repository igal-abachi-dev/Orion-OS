use quartz_abi::{Error, Rights as R};
use quartz_core::{hal::*, mem::*, vm::*};

#[derive(Default)]
struct Model {
    trace: Vec<(Page, Option<Mapping>)>,
    fail: Option<usize>,
}
impl Frames for Model {
    fn zero(&mut self, _: Frame) -> Result<(), Error> {
        Ok(())
    }
}
impl Translation for Model {
    fn replace(
        &mut self,
        _: Space,
        p: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Result<(), Error> {
        if Some(self.trace.len()) == self.fail {
            self.fail = None;
            return Err(Error::Busy);
        }
        assert_eq!(
            self.trace.iter().rev().find(|t| t.0 == p).and_then(|t| t.1),
            old
        );
        self.trace.push((p, new));
        Ok(())
    }
}
const BASE: u64 = 0x400000;

#[test]
fn user_e2_growth_refusal_and_last_leaf_return_metadata() {
    let mut words = [0; 4];
    let pool = Pool::new(
        Bitmap::seed(
            &mut words,
            Frame::from_address(0).unwrap(),
            &[(0, 128 * 4096)],
        )
        .unwrap(),
    );
    let b = Budget::new(
        Cost {
            objects: 1,
            pages: 96,
            tables: 16,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut vm = Vm::<_, 1, 96, 128>::new(&pool, Model::default());
    let id = vm.create(&b, R::MANAGE, 96 * 4096).unwrap();
    let before = b.used();
    let full = b.charge(b.available()).unwrap();
    assert_eq!(
        vm.map(grant(id), BASE, 0, 4096, Access::Read),
        Err(Error::Quota)
    );
    assert_eq!(b.usage(Allocation::Mapping).peak_live, 0);
    drop(full);
    assert_eq!(vm.metadata_pages(), 0);
    vm.map(grant(id), BASE, 0, 4096, Access::Read).unwrap();
    let one = b.used();
    let first = vm.metadata_pages();
    assert_eq!(one.tables - before.tables, first + 3);
    let other = BASE + 4096;
    vm.map(grant(id), other, 4096, 95 * 4096, Access::Read)
        .unwrap();
    assert!(vm.metadata_pages() > first);
    vm.unmap(grant(id), other, 95 * 4096).unwrap();
    assert_eq!(vm.metadata_pages(), first);
    assert_eq!(b.used(), one);
    vm.unmap(grant(id), BASE, 4096).unwrap();
    assert_eq!(vm.metadata_pages(), 0);
    assert_eq!(b.used(), before);
}
fn grant(id: ObjectId) -> MapGrant {
    MapGrant::new(Space(1), R::MAP, id, R::MAP | R::READ | R::WRITE).unwrap()
}
#[test]
fn mem_c3_bounds_ceiling_and_lifetime() {
    let mut words = [0; 2];
    let pool = Pool::new(
        Bitmap::seed(
            &mut words,
            Frame::from_address(0).unwrap(),
            &[(0, 64 * 4096)],
        )
        .unwrap(),
    );
    let b = Budget::new(
        Cost {
            pages: 2,
            objects: 1,
            tables: 16,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut m = Vm::<_, 2, 2, 4>::new(&pool, Model::default());
    assert!(m.create(&b, R::NONE, 8192).is_err());
    let id = m.create(&b, R::MANAGE, 8192).unwrap();
    let g = grant(id);
    assert!(MapGrant::new(Space(1), R::NONE, id, R::MAP).is_err());
    assert!(MapGrant::new(Space(1), R::MAP, id, R::READ).is_err());
    for (base, off, len) in [
        (0, 0, 4096),
        (1, 0, 4096),
        (BASE, 1, 4096),
        (BASE, 0, 0),
        (BASE, 0, 1),
        (BASE, 4096, 8192),
        (BASE, u64::MAX - 4095, 4096),
        (1 << 47, 0, 4096),
        (u64::MAX - 4095, 0, 4096),
    ] {
        assert!(m.map(g, base, off, len, Access::Read).is_err());
    }
    assert!(m.map(g, BASE, 0, 4096, Access::ReadExecute).is_err());
    m.map(g, BASE, 0, 8192, Access::Read).unwrap();
    assert!(m.map(g, BASE + 4096, 0, 4096, Access::Read).is_err());
    assert!(m.protect(g, BASE, 8192, Access::ReadWrite).is_err());
    m.close(id).unwrap();
    assert_eq!(m.close(id), Err(Error::Stale));
    assert_eq!(
        m.map(g, BASE + 8192, 0, 4096, Access::Read),
        Err(Error::Stale)
    );
    assert_eq!(b.used().pages, 2);
    m.unmap(g, BASE, 8192).unwrap();
    assert_eq!(b.used(), Cost::default());
    assert_eq!(pool.remaining(), 63);
}
#[test]
fn mem_c3_second_leaf_failure_rolls_back_all_operations() {
    for fail in [1, 3, 5] {
        let mut words = [0; 2];
        let pool = Pool::new(
            Bitmap::seed(
                &mut words,
                Frame::from_address(0).unwrap(),
                &[(0, 64 * 4096)],
            )
            .unwrap(),
        );
        let b = Budget::new(
            Cost {
                pages: 2,
                objects: 1,
                tables: 16,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap();
        let mut m = Vm::<_, 2, 2, 4>::new(
            &pool,
            Model {
                fail: Some(fail),
                ..Default::default()
            },
        );
        let id = m.create(&b, R::MANAGE, 8192).unwrap();
        let g = grant(id);
        let result = m.map(g, BASE, 0, 8192, Access::ReadWrite);
        if fail == 1 {
            assert_eq!(result, Err(Error::Busy));
            m.map(g, BASE, 0, 8192, Access::ReadWrite).unwrap()
        } else {
            result.unwrap()
        }
        let result = m.protect(g, BASE, 8192, Access::Read);
        if fail == 3 {
            assert_eq!(result, Err(Error::Busy));
            m.protect(g, BASE, 8192, Access::Read).unwrap()
        } else {
            result.unwrap()
        }
        let result = m.unmap(g, BASE, 8192);
        if fail == 5 {
            assert_eq!(result, Err(Error::Busy));
            m.unmap(g, BASE, 8192).unwrap()
        } else {
            result.unwrap()
        }
        m.close(id).unwrap();
        assert_eq!(pool.remaining(), 63);
    }
}
