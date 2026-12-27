use quartz_abi::Error;
use quartz_core::{
    mem::{Budget, Cost},
    sched::{CpuQuota, Switch},
    task::Registry,
};

fn bank(objects: u64, tables: u64, threads: u64) -> Budget<'static> {
    Budget::new(
        Cost {
            objects,
            tables,
            threads,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap()
}
#[test]
fn user_g5_admission_rollback_before_publication() {
    for (objects, tables, threads) in [(0, 8, 1), (2, 0, 1), (1, 8, 1), (2, 1, 1), (2, 8, 0)] {
        let b = bank(objects, tables, threads);
        let q = CpuQuota::new(100, 100).unwrap();
        let mut tasks = Registry::<u64, 2>::default();
        assert_eq!(tasks.admit(&b, &q, 7), Err(Error::Quota));
        assert_eq!(b.used(), Cost::default());
        assert!(tasks.pick(0).unwrap().is_none());
    }
}

#[test]
fn user_g5_context_and_caller_survive_peer_exit() {
    let a = bank(2, 8, 1);
    let b = bank(2, 8, 1);
    let qa = CpuQuota::new(100, 100).unwrap();
    let qb = CpuQuota::new(100, 100).unwrap();
    let mut tasks = Registry::<u64, 2>::default();
    let first = tasks.admit(&a, &qa, 7).unwrap();
    let second = tasks.admit(&b, &qb, 9).unwrap();
    assert_eq!(tasks.admit(&a, &qa, 8), Err(Error::Quota));
    let s = tasks.pick(0).unwrap().unwrap();
    assert_eq!(s.thread, first);
    let (one, c) = tasks.context(first).unwrap();
    *c += 1;
    tasks.finish(1, Switch::Yield).unwrap();
    assert_eq!(tasks.pick(1).unwrap().unwrap().thread, second);
    let (two, c) = tasks.context(second).unwrap();
    assert_eq!(*c, 9);
    assert_ne!(one.space(), two.space());
    assert_ne!(one.owner(), two.owner());
    assert!(std::ptr::eq(two.budget(), &b));
    assert_eq!(tasks.reap(second), Err(Error::Busy));
    tasks.finish(2, Switch::Exit).unwrap();
    tasks.reap(second).unwrap();
    assert_eq!(b.used(), Cost::default());
    let replacement = tasks.admit(&b, &qb, 22).unwrap();
    assert_ne!(replacement, second);
    assert!(matches!(tasks.context(second), Err(Error::Stale)));
    assert_eq!(tasks.reap(second), Err(Error::Stale));
    assert_eq!(tasks.pick(2).unwrap().unwrap().thread, first);
    assert_eq!(*tasks.context(first).unwrap().1, 8);
    drop(tasks);
    assert_eq!((a.used(), b.used()), Default::default());
}
