use quartz_abi::Error;
use quartz_core::{hal::Frame, mem::Bitmap};
const P: u64 = 4096;
fn f(n: u64) -> Frame {
    Frame::from_address(n * P).unwrap()
}
#[test]
fn mem_b1_sparse_32_gib_exact_exhaustion() {
    let top = 32u64 << 30;
    let spans = [(P, 520 * P), (top - 2 * P, 2 * P)];
    let mut bits = vec![u64::MAX; Bitmap::words_for(top).unwrap()];
    assert_eq!(bits.len() * 8, 2 << 20);
    let mut pool = Bitmap::seed(&mut bits, f(1), &spans).unwrap();
    assert_eq!(pool.remaining(), 10);
    assert_eq!(pool.free(f(1)), Err(Error::Denied));
    assert_eq!(pool.free(f(512)), Err(Error::Denied));
    assert_eq!(pool.free(f(521)), Err(Error::Denied));
    assert_eq!(pool.free(f(513)), Err(Error::Stale));
    for n in 513..=520 {
        assert_eq!(pool.allocate(), Ok(f(n)));
    }
    let high = pool.allocate().unwrap();
    assert_eq!(high.address(), top - 2 * P);
    assert_eq!(pool.allocate().unwrap().address(), top - P);
    assert_eq!(pool.allocate(), Err(Error::Quota));
    pool.free(high).unwrap();
    assert_eq!(pool.free(high), Err(Error::Stale));
    assert_eq!(pool.allocate(), Ok(high));
    assert_eq!(pool.remaining(), 0);
    assert!(pool.free(f(top / P)).is_err());
}
#[test]
fn mem_b1_seed_requires_complete_ordered_spans_and_real_storage() {
    for spans in [
        vec![(0, 1)],
        vec![(1, P)],
        vec![(P, 0)],
        vec![(P, 2 * P), (2 * P, P)],
        vec![(u64::MAX - P + 1, P)],
        vec![(P, 64 * P)],
        vec![(2 * P, P)],
    ] {
        let mut b = [9; 2];
        assert!(Bitmap::seed(&mut b, f(1), &spans).is_err());
        assert_eq!(b, [9; 2]);
    }
    assert!(Bitmap::seed(&mut [0; 3], f(1), &[(0, 5 * P)]).is_err());
    let mut b = [0; 2];
    let mut p = Bitmap::seed(&mut b, f(1), &[(0, 64 * P)]).unwrap();
    for i in (0..64).filter(|i| *i != 1) {
        assert_eq!(p.allocate(), Ok(f(i)));
    }
    assert_eq!(p.allocate(), Err(Error::Quota));
}
