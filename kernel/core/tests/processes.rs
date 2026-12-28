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
    let first_owner = one.owner();
    let first_space = one.space();
    tasks.finish(1, Switch::Yield).unwrap();
    assert_eq!(tasks.pick(1).unwrap().unwrap().thread, second);
    let (two, c) = tasks.context(second).unwrap();
    assert_eq!(*c, 9);
    assert_ne!(first_space, two.space());
    assert_ne!(first_owner, two.owner());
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

#[test]
fn user_g5_service_and_idle_belong_to_selected_generation() {
    let b = bank(2, 8, 1);
    let q = CpuQuota::new(10, 100).unwrap();
    let mut tasks = Registry::<(), 1>::default();
    let old = tasks.admit(&b, &q, ()).unwrap();
    assert_eq!(tasks.pick(0).unwrap().unwrap().ns, 10);
    tasks.finish(4, Switch::Yield).unwrap();
    tasks.service(old, 10).unwrap();
    assert!(tasks.pick(11).unwrap().is_none());
    assert_eq!(tasks.next_ready(11).unwrap(), Some(100));
    assert_eq!(tasks.pick(100).unwrap().unwrap().ns, 10);
    tasks.finish(101, Switch::Exit).unwrap();
    tasks.service(old, 102).unwrap();
    tasks.reap(old).unwrap();
    tasks.admit(&b, &q, ()).unwrap();
    assert_eq!(tasks.service(old, 103), Err(Error::Stale));
    assert_eq!(tasks.pick(103).unwrap().unwrap().ns, 8);
}

#[test]
fn user_g9_thread_slots_are_independent_of_process_identity() {
    use quartz_abi::task::ThreadLayout;
    let b = bank(12, 32, 4);
    let q = CpuQuota::new(100, 100).unwrap();
    let peers = bank(12, 32, 4);
    let mut tasks = Registry::<u64, 4>::default();
    let leader = tasks.admit(&b, &q, 1).unwrap();
    let pair = ThreadLayout::worker(1).unwrap();
    assert!(ThreadLayout::decode(pair.stack(), pair.tls() + 4096).is_err());
    assert!(ThreadLayout::decode(pair.stack() + 1, pair.tls()).is_err());
    assert!(ThreadLayout::worker(0).is_err());
    let owner = tasks.context(leader).unwrap().0.owner();
    let worker = tasks.suspend_new(leader, pair, 2).unwrap();
    let used = b.used();
    assert_eq!(tasks.suspend_new(leader, pair, 3), Err(Error::Busy));
    assert_eq!(used, b.used());
    let other = tasks.admit(&peers, &q, 4).unwrap();
    assert_eq!(tasks.start(other, worker), Err(Error::Denied));
    assert_eq!(tasks.start(leader, worker), Ok(()));
    assert_eq!(tasks.start(leader, worker), Err(Error::Busy));
    assert_eq!(tasks.pick(0).unwrap().unwrap().thread, leader);
    tasks.finish(1, Switch::Exit).unwrap();
    assert!(!tasks.last(leader).unwrap());
    tasks.reap(leader).unwrap();
    let replacement = tasks.admit(&peers, &q, 5).unwrap();
    assert_ne!(tasks.context(replacement).unwrap().0.owner(), owner);
    assert_eq!(tasks.context(worker).unwrap().0.owner(), owner);
    assert_eq!(tasks.start(leader, worker), Err(Error::Stale));
    assert_eq!(tasks.pick(1).unwrap().unwrap().thread, other);
    tasks.finish(2, Switch::Yield).unwrap();
    assert_eq!(tasks.pick(2).unwrap().unwrap().thread, worker);
    assert_eq!(*tasks.context(worker).unwrap().1, 2);
    tasks.finish(3, Switch::Exit).unwrap();
    assert!(tasks.last(worker).unwrap());
    tasks.reap(worker).unwrap();
    drop(tasks);
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_g9_one_budget_cannot_consume_the_global_queue() {
    use quartz_abi::task::ThreadLayout;
    let greedy = bank(64, 128, 64);
    let independent = bank(2, 8, 1);
    let quota = CpuQuota::new(100, 100).unwrap();
    let mut tasks = Registry::<(), 8>::default();
    let leader = tasks.admit(&greedy, &quota, ()).unwrap();
    for index in 1..=3 {
        tasks
            .suspend_new(leader, ThreadLayout::worker(index).unwrap(), ())
            .unwrap();
    }
    let full = greedy.used();
    assert_eq!(
        tasks.suspend_new(leader, ThreadLayout::worker(4).unwrap(), ()),
        Err(Error::Quota)
    );
    assert_eq!(tasks.admit(&greedy, &quota, ()), Err(Error::Quota));
    assert_eq!(greedy.used(), full);
    tasks.admit(&independent, &quota, ()).unwrap();
}

#[test]
fn user_g9_fault_stops_started_and_pending_siblings_only() {
    use quartz_abi::task::ThreadLayout;
    let b = bank(16, 32, 8);
    let peer = bank(2, 8, 1);
    let q = CpuQuota::new(100, 100).unwrap();
    let mut tasks = Registry::<u64, 8>::default();
    let leader = tasks.admit(&b, &q, 1).unwrap();
    let worker = tasks
        .suspend_new(leader, ThreadLayout::worker(1).unwrap(), 2)
        .unwrap();
    tasks.start(leader, worker).unwrap();
    let pending = tasks
        .suspend_new(leader, ThreadLayout::worker(2).unwrap(), 3)
        .unwrap();
    let independent = tasks.admit(&peer, &q, 4).unwrap();
    assert_eq!(tasks.pick(0).unwrap().unwrap().thread, leader);
    tasks.finish(1, Switch::Yield).unwrap();
    assert_eq!(tasks.pick(1).unwrap().unwrap().thread, worker);
    tasks.finish(2, Switch::Exit).unwrap();
    tasks.fault_group(worker).unwrap();
    assert!(tasks.last(worker).unwrap());
    for id in [leader, pending] {
        assert!(matches!(tasks.context(id), Err(Error::Stale)))
    }
    tasks.reap(worker).unwrap();
    assert_eq!(b.used(), Cost::default());
    assert_eq!(tasks.pick(2).unwrap().unwrap().thread, independent);
}

#[test]
fn user_g10_blocked_parent_survives_refill_and_rejects_stale_wake() {
    let b = bank(12, 20, 3);
    let root = CpuQuota::new(10, 10).unwrap();
    let a = root.child(4, 10).unwrap();
    let q = root.child(3, 10).unwrap();
    let mut tasks = Registry::<u64, 8>::default();
    let parent = tasks.admit(&b, &a, 7).unwrap();
    assert_eq!(tasks.pick(0).unwrap().unwrap().thread, parent);
    tasks.finish(1, Switch::Yield).unwrap();
    tasks.park(parent).unwrap();
    let child = tasks.admit(&b, &q, 9).unwrap();
    assert_eq!(tasks.pick(1).unwrap().unwrap().thread, child);
    tasks.finish(4, Switch::Yield).unwrap();
    assert!(tasks.pick(4).unwrap().is_none());
    assert_eq!(tasks.pick(10).unwrap().unwrap().thread, child);
    tasks.finish(11, Switch::Exit).unwrap();
    tasks.reap(child).unwrap();
    tasks.wake(parent).unwrap();
    assert_eq!(tasks.wake(parent), Err(Error::Busy));
    assert_eq!(tasks.pick(11).unwrap().unwrap().thread, parent);
    tasks.finish(12, Switch::Exit).unwrap();
    tasks.reap(parent).unwrap();
    let replacement = tasks.admit(&b, &a, 8).unwrap();
    tasks.park(replacement).unwrap();
    assert_eq!(tasks.wake(parent), Err(Error::Stale));
    assert!(tasks.pick(13).unwrap().is_none());
    drop(tasks);
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_g10_block_stop_fault_in_one_registry() {
    let banks = [bank(8, 16, 3), bank(8, 16, 3), bank(8, 16, 3)];
    let root = CpuQuota::new(90, 100).unwrap();
    let quotas = banks.each_ref().map(|_| root.child(30, 100).unwrap());
    let mut tasks = Registry::<[u64; 4], 8>::default();
    let [survivor, stop, fault] = [0, 1, 2].map(|i| {
        tasks
            .admit(&banks[i], &quotas[i], [i as u64 + 1; 4])
            .unwrap()
    });
    let worker = tasks
        .suspend_new(
            fault,
            quartz_abi::task::ThreadLayout::worker(1).unwrap(),
            [4; 4],
        )
        .unwrap();
    tasks.start(fault, worker).unwrap();
    assert_eq!(tasks.pick(0).unwrap().unwrap().thread, survivor);
    tasks.context(survivor).unwrap().1[2] = 77;
    tasks.finish(2, Switch::Block).unwrap();
    tasks.stop_group(stop).unwrap();
    tasks.reap(stop).unwrap();
    tasks.service(survivor, 3).unwrap();
    assert_eq!(tasks.pick(3).unwrap().unwrap().thread, fault);
    tasks.finish(5, Switch::Exit).unwrap();
    tasks.fault_group(fault).unwrap();
    tasks.service(fault, 7).unwrap();
    tasks.reap(fault).unwrap();
    assert!(tasks.pick(7).unwrap().is_none());
    for stale in [stop, fault, worker] {
        assert_eq!(tasks.wake(stale), Err(Error::Stale));
        assert!(matches!(tasks.context(stale), Err(Error::Stale)));
    }
    assert_eq!(banks[1].used(), Cost::default());
    assert_eq!(banks[2].used(), Cost::default());
    assert_eq!(quotas[2].slice(7).unwrap(), 26);
    assert_eq!(root.slice(7).unwrap(), 83);
    tasks.wake(survivor).unwrap();
    assert_eq!(tasks.pick(7).unwrap().unwrap().thread, survivor);
    assert_eq!(*tasks.context(survivor).unwrap().1, [1, 1, 77, 1]);
    tasks.finish(8, Switch::Exit).unwrap();
    tasks.reap(survivor).unwrap();
    assert_eq!(banks[0].used(), Cost::default());
}

#[test]
fn user_g6_capacity_separate_service_payers_and_recovery() {
    let banks: [_; 18] = std::array::from_fn(|_| bank(48, 80, 32));
    let quota = CpuQuota::new(100, 100).unwrap();
    let mut tasks = Registry::<u32, 32>::with_recovery(&banks[16]);
    let noisy = tasks.admit(&banks[0], &quota, 1).unwrap();
    for _ in 1..16 {
        tasks.admit(&banks[0], &quota, 1).unwrap();
    }
    assert_eq!(tasks.admit(&banks[0], &quota, 1), Err(Error::Quota));
    for b in &banks[1..16] {
        tasks.admit(b, &quota, 2).unwrap();
    }
    // The last slot stays dedicated even with several unrelated payers.
    assert_eq!(tasks.admit(&banks[17], &quota, 4), Err(Error::Quota));
    assert_eq!(banks[17].used(), Cost::default());
    let recovery = tasks.admit(&banks[16], &quota, 3).unwrap();
    assert_eq!(tasks.admit(&banks[17], &quota, 4), Err(Error::Quota));
    assert_eq!(banks[17].used(), Cost::default());
    tasks.stop_group(noisy).unwrap();
    tasks.reap(noisy).unwrap();
    assert_eq!(*tasks.context(recovery).unwrap().1, 3);
    drop(tasks);
    assert!(banks.iter().all(|b| b.used() == Cost::default()));
}

#[test]
fn user_g6_each_admitted_owner_retains_directory_capacity() {
    use quartz_abi::{Kind, Rights};
    use quartz_core::{cap::CSpaces, mem::Slab};
    let banks: [_; 32] = std::array::from_fn(|_| {
        Budget::new(
            Cost {
                objects: 4,
                threads: 1,
                slots: 129,
                tables: 64,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap()
    });
    let supervisor = bank(1, 128, 0);
    let quota = CpuQuota::new(1, 1).unwrap();
    {
        let mut registry = Registry::<(), 32>::with_recovery(&banks[31]);
        let mut objects = Slab::<_, 1>::new(Kind::Event);
        let obj = objects.insert(&supervisor, ()).unwrap();
        let mut caps =
            CSpaces::<_, 65536, 65536>::for_owners(objects, &supervisor, 32, 128).unwrap();
        let mut grants = Vec::new();
        for b in &banks {
            let id = registry.admit(b, &quota, ()).unwrap();
            let owner = registry.caller(id).unwrap().owner();
            for _ in 0..128 {
                let h = caps.grant(owner, b, obj, Rights::WAIT).unwrap();
                grants.push((owner, h));
            }
            assert_eq!(caps.grant(owner, b, obj, Rights::WAIT), Err(Error::Quota));
            assert_eq!(b.used().slots, 128);
        }
        for (owner, h) in grants {
            assert_eq!(caps.inspect(owner, h).unwrap().object, obj);
            caps.close(owner, h).unwrap();
        }
    }
    assert!(banks.iter().all(|b| b.used() == Cost::default()));
    assert_eq!(supervisor.used(), Cost::default());
}
