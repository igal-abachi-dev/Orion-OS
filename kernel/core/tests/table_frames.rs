use quartz_abi::Error;
use quartz_core::{
    hal::{Frame, PAGE_BYTES as P},
    mem::{Bitmap, Budget, Cost, Pool, TableFrames},
};

fn budget(tables: u64) -> Budget<'static> {
    Budget::new(
        Cost {
            tables,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap()
}

#[test]
fn user_e1_holes_reserve_and_ownership() {
    let mut words = [0; 32];
    let bitmap = Bitmap::seed(
        &mut words,
        Frame::from_address(P).unwrap(),
        &[(P, 400 * P), (600 * P, 400 * P)],
    )
    .unwrap();
    let pool = Pool::with_reserve(bitmap, 3);
    let b = budget(800);
    let mut ledger = [0; 16];
    let mut tables = TableFrames::new(&pool, &b, &mut ledger).unwrap();
    let mut pages = Vec::new();
    for _ in 0..796 {
        let frame = tables
            .take(|f| {
                assert!(!(401..600).contains(&f.index()));
                assert!(f.index() > 1);
                Ok(())
            })
            .unwrap();
        assert!(tables.contains(frame));
        assert!(!tables.is_data(frame));
        pages.push(frame);
    }
    assert_eq!(pool.remaining(), 3);
    assert_eq!(tables.take(|_| panic!()), Err(Error::Quota));
    assert_eq!(
        tables.release(Frame::from_address(P).unwrap()),
        Err(Error::Denied)
    );
    assert_eq!(b.used().tables, 796);
    for page in pages.into_iter().rev() {
        tables.release(page).unwrap();
        assert!(!tables.contains(page));
        assert!(tables.release(page).is_err());
    }
    assert_eq!(pool.remaining(), 799);
    assert_eq!(b.used(), Cost::default());
    assert_eq!(ledger, [0; 16]);
}

#[test]
fn user_e1_rollback_on_zero_and_budget_failure() {
    let mut words = [0; 4];
    let bitmap = Bitmap::seed(&mut words, Frame::from_address(P).unwrap(), &[(P, 99 * P)]).unwrap();
    let pool = Pool::new(bitmap);
    let b = budget(1);
    let mut ledger = [0; 2];
    assert!(TableFrames::new(&pool, &b, &mut [0]).is_err());
    assert!(TableFrames::new(&pool, &b, &mut [1, 0]).is_err());
    let mut tables = TableFrames::new(&pool, &b, &mut ledger).unwrap();
    assert_eq!(tables.take(|_| Err(Error::Busy)), Err(Error::Busy));
    assert_eq!(pool.remaining(), 98);
    assert_eq!(b.used(), Cost::default());
    assert!(!tables.is_data(Frame::from_address(P).unwrap()));
    assert!(!tables.is_data(Frame::from_address(2 * P).unwrap()));
    let page = tables.take(|_| Ok(())).unwrap();
    assert_eq!(tables.take(|_| panic!()), Err(Error::Quota));
    assert_eq!(pool.remaining(), 97);
    assert_eq!(tables.count(), 1);
    tables.release(page).unwrap();
    assert_eq!(pool.remaining(), 98);
    assert_eq!(b.used(), Cost::default());
}
