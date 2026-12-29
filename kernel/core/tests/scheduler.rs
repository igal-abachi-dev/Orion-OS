use quartz_abi::{Error, Rights as R, Syscall};
use quartz_core::{
    mem::{Budget, Cost},
    sched::*,
};

#[test]
fn ipc_b1_slow_switch_charged_before_user_quantum() {
    let bank = budget(1);
    let q = CpuQuota::new(5_000_000, 20_000_000).unwrap();
    let mut s = Scheduler::<1>::new();
    s.admit(0, &bank, &q, Band::Normal).unwrap();
    let selected = 100;
    let ready = selected + 1_200_000;
    let slice = s.pick(selected).unwrap().unwrap();
    let stop = slice.turn(None).start(ready);
    assert_eq!(stop, ready + QUANTUM_NS);
    assert_eq!(slice.turn(Some(200)).start(ready), 200);
    s.finish(stop, Switch::Yield).unwrap();
    assert_eq!(s.spent(0), Ok(2_200_000));
    let next = s.pick(stop).unwrap().unwrap();
    assert_eq!(
        next.turn(None).start(stop + 2_600_000),
        selected + 5_000_000
    );
    assert_eq!(
        next.turn(None).start(stop + 3_000_000),
        selected + 5_000_000
    );
    s.finish(selected + 5_000_000, Switch::Expired).unwrap();
    assert_eq!(s.pick(selected + 5_000_000), Ok(None));
    let tail = s.pick(39_700_000).unwrap().unwrap();
    assert_eq!(tail.turn(None).start(40_100_000), 40_000_000);
}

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

#[test]
fn user_g6_delayed_service_preserves_peer_turn_and_debit() {
    for elapsed in [4, 5, 6, 19, 20, 21, 1_000_006] {
        let bank = budget(32);
        let payer = CpuQuota::new(5, 20).unwrap();
        let peer = CpuQuota::new(5, 20).unwrap();
        let mut s = Scheduler::<32>::new();
        s.admit(0, &bank, &payer, Band::Normal).unwrap();
        s.admit(31, &bank, &peer, Band::Normal).unwrap();
        assert_eq!(s.pick(0).unwrap().unwrap().id, 0);
        s.finish(1, Switch::Yield).unwrap();
        s.service(0, 1, elapsed).unwrap();
        assert_eq!(s.overruns(), u64::from(elapsed > 5));
        assert_eq!(s.spent(0), Ok(elapsed));
        assert_eq!(s.spent(31), Ok(0));
        assert_eq!(s.pick(elapsed).unwrap().unwrap().id, 31);
        s.finish(elapsed + 1, Switch::Yield).unwrap();
        assert_eq!(s.spent(31), Ok(1));
        assert_eq!(payer.slice(elapsed), Ok(5u64.saturating_sub(elapsed % 20)));
    }
}

#[test]
fn ipc_a3_pending_irq_and_idle_boundary() {
    assert_eq!(next_interrupt(None, None), None);
    assert_eq!(next_interrupt(None, Some(9)), Some(9));
    assert_eq!(next_interrupt(Some(10), Some(9)), Some(9));
    assert_eq!(next_interrupt(Some(8), Some(9)), Some(8));
    let mut stop = deadline(10, 20, Some(28));
    assert_eq!(stop, 28);
    for now in 10..28 {
        assert_eq!(remaining(stop, now), Some(28 - now));
    }
    assert_eq!(remaining(stop, 28), None);
    assert_eq!(remaining(stop, 99), None);
    stop = deadline(u64::MAX - 1, 8, None);
    assert_eq!(stop, u64::MAX);
    assert_eq!(remaining(stop, u64::MAX - 1), Some(1));
}
