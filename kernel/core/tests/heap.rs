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

#[test]
fn user_g6_frame_chunks_cross_bitmap_words_and_account_fragmentation() {
    let arena = PageRuns::<8>::new();
    for n in [0, 301, usize::MAX] {
        assert_eq!(arena.claim(n, 300), None);
    }
    let a = arena.claim(17, 300).unwrap();
    let b = arena.claim(129, 300).unwrap();
    let c = arena.claim(98, 300).unwrap();
    assert_eq!((a, b, c), (0, 17, 146));
    assert_eq!(arena.occupancy(300), (244, 56));
    arena.return_run(b, 129);
    assert_eq!(arena.occupancy(300), (115, 129));
    assert_eq!(arena.claim(130, 300), None);
    assert_eq!(arena.claim(129, 300), Some(17));
    arena.return_run(0, 17);
    arena.return_run(17, 129);
    arena.return_run(c, 98);
    assert_eq!(arena.occupancy(300), (0, 300));
    assert_eq!(arena.claim(300, 300), Some(0));
}
