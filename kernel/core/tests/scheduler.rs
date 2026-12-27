use quartz_abi::{Error, Rights as R, Syscall};
use quartz_core::{
    mem::{Budget, Cost},
    sched::*,
};

fn budget(n: u64) -> Budget<'static> {
    Budget::new(
        Cost {
            threads: n,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap()
}
#[test]
fn ipc_a2_fifo_expiry_block_stop_and_idle() {
    let a = CpuQuota::new(6, 10).unwrap();
    let b = CpuQuota::new(5, 10).unwrap();
    let bank = budget(2);
    {
        let mut s = Scheduler::<3>::new();
        s.admit(0, &bank, &a, Band::Normal).unwrap();
        s.admit(1, &bank, &b, Band::Normal).unwrap();
        assert_eq!(s.admit(2, &bank, &a, Band::Normal), Err(Error::Quota));
        for (id, begin, end, why) in [
            (0, 0, 2, Switch::Expired),
            (1, 2, 4, Switch::Yield),
            (0, 4, 6, Switch::Block),
            (1, 6, 9, Switch::Expired),
        ] {
            assert_eq!(s.pick(begin).unwrap().unwrap().id, id);
            assert_eq!(s.pick(begin), Err(Error::Busy));
            s.finish(end, why).unwrap();
        }
        assert_eq!(s.pick(9).unwrap(), None);
        assert_eq!(s.next_ready(9).unwrap(), Some(10));
        s.stop(1).unwrap();
        assert_eq!(s.wake(1), Err(Error::Stale));
        assert_eq!(s.pick(100).unwrap(), None);
        assert_eq!(s.spent(0), Ok(4));
        s.wake(0).unwrap();
        assert_eq!(s.pick(100).unwrap().unwrap().id, 0);
        assert_eq!(s.finish(99, Switch::Exit), Err(Error::Invalid));
        s.finish(109, Switch::Exit).unwrap();
        assert_eq!(s.overruns(), 1);
        assert_eq!(s.pick(110).unwrap(), None);
    }
    assert_eq!(bank.used(), Cost::default());
}
#[test]
fn ipc_a2_reservations_and_authority() {
    let rt = CpuQuota::new(5, 20).unwrap();
    let ordinary = CpuQuota::new(20, 20).unwrap();
    let bank = budget(2);
    let mut s = Scheduler::<2>::new();
    s.admit(0, &bank, &ordinary, Band::Normal).unwrap();
    assert_eq!(s.admit(1, &bank, &ordinary, Band::Audio), Err(Error::Quota));
    s.admit(1, &bank, &rt, Band::Audio).unwrap();
    assert_eq!(
        s.configure(0, R::MANAGE, [1, 40, 2, 1, 1]),
        Err(Error::Denied)
    );
    assert_eq!(
        s.configure(1, R::WAIT, [1, 40, 0, 1, 1]),
        Err(Error::Denied)
    );
    for invalid in [
        [1, 40, 2, 1, 2],
        [1, 40, 2, 0, 1],
        [1, 40, 2, 257, 1],
        [1, 24, 0, 1, 1],
    ] {
        assert!(s.configure(1, R::MANAGE, invalid).is_err());
    }
    s.configure(1, R::MANAGE, [1, 40, 2, 100, 1]).unwrap();
    for (t, id) in [1, 1, 1, 0, 1, 1, 0].into_iter().enumerate() {
        let slice = s.pick(t as u64).unwrap().unwrap();
        assert_eq!(slice.id, id);
        s.finish(t as u64 + 1, Switch::Yield).unwrap();
    }
    assert_eq!(s.spent(1), Ok(5));
    assert_eq!(s.spent(0), Ok(2));
    assert_eq!(Syscall::try_from(87), Ok(Syscall::ThreadYield));
    assert_eq!(yield_request([0; 6]), Ok(()));
    assert_eq!(yield_request([1; 6]), Err(Error::Invalid));
    assert!(!irq_overrun(0, 100));
    assert!(irq_overrun(100, 1_000_000));
}

#[test]
fn ipc_a2_deferred_service_consumes_parent_and_child_once() {
    let root = CpuQuota::new(8, 10).unwrap();
    let q = root.child(5, 10).unwrap();
    let bank = budget(1);
    let mut s = Scheduler::<1>::new();
    s.admit(0, &bank, &q, Band::Normal).unwrap();
    assert_eq!(s.pick(0).unwrap().unwrap().id, 0);
    assert_eq!(s.service(0, 0, 2), Err(Error::Busy));
    s.finish(2, Switch::Yield).unwrap();
    s.service(0, 2, 5).unwrap();
    assert_eq!(s.service(0, 2, 5), Err(Error::Invalid));
    assert_eq!(s.spent(0), Ok(5));
    assert_eq!(root.slice(5), Ok(3));
    assert_eq!(s.pick(5), Ok(None));
    assert_eq!(s.pick(10).unwrap().unwrap().id, 0);
    s.finish(11, Switch::Block).unwrap();
    s.service(0, 11, 16).unwrap();
    assert_eq!(s.overruns(), 1);
    assert_eq!(s.spent(0), Ok(11));
    assert_eq!(s.pick(100), Ok(None));
}
