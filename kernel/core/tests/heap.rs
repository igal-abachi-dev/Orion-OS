use quartz_core::mem::PageRuns;
#[test]
fn user_e2_page_runs_boundaries_and_reuse() {
    let pages = PageRuns::<2>::new();
    for count in [0, 65, usize::MAX] {
        assert_eq!(pages.take(count), None);
    }
    let a = pages.take(63).unwrap();
    let b = pages.take(64).unwrap();
    assert_eq!((a, b), (0, 64));
    assert_eq!(pages.take(1), Some(63));
    assert_eq!(pages.take(1), None);
    pages.release(a, 63);
    for i in 0..63 {
        assert_eq!(pages.take(1), Some(i));
    }
    for i in (0..64).step_by(2) {
        pages.release(i, 1);
    }
    assert_eq!(pages.take(2), None);
    pages.release(b, 64);
    assert_eq!(pages.take(64), Some(64));
}
