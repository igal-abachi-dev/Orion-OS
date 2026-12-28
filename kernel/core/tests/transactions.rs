//! The fake has its own live PTEs and physical bytes. Fail each fallible
//! step in a clean child construction, then repeat against the same tables.
use quartz_abi::{
    Error, Kind, Rights as R, Syscall as Op,
    task::{FAULT, SUPERVISE, TERMINATE},
};
use quartz_core::{
    cap::References,
    hal::*,
    mem::*,
    syscall::*,
    task::{Death, Lifecycle},
    vm::Vm,
};
use std::{cell::Cell, collections::BTreeMap};

struct Machine {
    current: Cell<Space>,
    leaves: BTreeMap<(Space, Page), Mapping>,
    bytes: BTreeMap<Frame, [u8; 4096]>,
    next: Cell<usize>,
    fail: Cell<usize>,
}
impl Machine {
    fn step(&self) -> Result<(), Error> {
        let n = self.next.get() + 1;
        self.next.set(n);
        if n == self.fail.get() {
            Err(Error::Quota)
        } else {
            Ok(())
        }
    }
}
impl Frames for Machine {
    fn zero(&mut self, f: Frame) -> Result<(), Error> {
        self.step()?;
        self.bytes.insert(f, [0; 4096]);
        Ok(())
    }
}
impl Translation for Machine {
    fn replace(
        &mut self,
        s: Space,
        p: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Result<(), Error> {
        assert_eq!(self.leaves.get(&(s, p)).copied(), old);
        if new.is_some() || self.current.get() == CHILD {
            self.step()?;
        }
        if let Some(m) = new {
            self.leaves.insert((s, p), m);
        } else {
            self.leaves.remove(&(s, p));
        }
        Ok(())
    }
}
impl RevokeTranslation for Machine {
    fn invalidate_live(&mut self, s: Space, p: Page, m: Mapping) {
        if s == Space(3) {
            assert_eq!(self.current.get(), s)
        } else {
            assert_eq!(self.current.get(), LAB)
        }
        assert_eq!(self.leaves.remove(&(s, p)), Some(m));
    }
}
impl UserAccess for Machine {
    fn verify(&self, s: Space, p: Page, m: Mapping) -> Result<(), Error> {
        assert_eq!(self.current.get(), s);
        assert_eq!(self.leaves.get(&(s, p)), Some(&m));
        self.step()
    }
    fn transfer(&mut self, s: Space, a: u64, b: Buffer<'_>) -> Result<(), Error> {
        self.step()?;
        let p = Page::from_address(a)?;
        let m = self.leaves[&(s, p)];
        let data = self.bytes.get_mut(&m.frame).unwrap();
        match b {
            Buffer::FromUser(out) => out.copy_from_slice(&data[..out.len()]),
            Buffer::ToUser(input) => {
                assert_eq!(m.access, Access::ReadWrite);
                data[..input.len()].copy_from_slice(input);
            }
        }
        Ok(())
    }
}
impl Platform for Machine {
    fn active(&self, s: Space) -> bool {
        self.current.get() == s
    }
    fn switch(&self, s: Space) -> Result<(), Error> {
        self.current.set(s);
        if s == CHILD {
            self.step()?;
        }
        Ok(())
    }
    fn unmapped(&self, s: Space, a: u64) -> bool {
        !self
            .leaves
            .contains_key(&(s, Page::from_address(a).unwrap()))
    }
    fn debug(&self, _: &str) {
        panic!("no debug grant")
    }
}

const ENTRY: u64 = 0x400000;
const DESC: u64 = 0x900000;
enum Finish {
    ParentExit,
    Fault,
    Exit,
    Stop,
    DispatchError,
}
fn exercise(slots: u64, objects: u64, threads: u64, malformed: bool, failures: bool) {
    exercise_finish(slots, objects, threads, malformed, failures, Finish::Fault);
}
fn exercise_finish(
    slots: u64,
    objects: u64,
    threads: u64,
    malformed: bool,
    failures: bool,
    finish: Finish,
) {
    let pool = Pool::new(
        Bitmap::seed(
            Box::leak(Box::new([0; 8])),
            Frame::from_address(0).unwrap(),
            &[(0, 256 * 4096)],
        )
        .unwrap(),
    );
    let initial = pool.remaining();
    let outsider = Budget::new(Cost::default(), Cost::default()).unwrap();
    let b = Budget::new(
        Cost {
            // Preserve phase headroom for one sealed template and the
            // child's private clock VMO. Only the template needs a handle.
            slots: slots + 1,
            pages: 64,
            objects: objects + 2,
            tables: 128,
            pinned: 4,
            threads,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    {
        let h = Machine {
            current: Cell::new(LAB),
            leaves: BTreeMap::new(),
            bytes: BTreeMap::new(),
            next: Cell::new(0),
            fail: Cell::new(0),
        };
        let vm = Vm::new(&pool, h);
        let directory = Budget::new(
            Cost {
                tables: 1,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap();
        let mut caps = Caps::with_directory(Inventory::new(vm), &directory, 1).unwrap();
        let mut task = Child::new(());
        let factory = caps.store_mut().factory.insert(&b, ()).unwrap();
        let f = caps.grant(0, &b, factory, R::MANAGE).unwrap();
        caps.store_mut().release(factory);
        let template = caps.store_mut().vm.create(&b, R::MANAGE, 4096).unwrap();
        let source = caps
            .grant(0, &b, template, R::MANAGE | R::READ | R::MAP | R::DERIVE)
            .unwrap();
        caps.store_mut().release(template);
        let mut calls = Calls::default();
        let sealed = calls.handle(
            &mut caps,
            &b,
            Op::VmoSeal as u64,
            [f.raw(), source.raw(), 0, 0, 0, 0],
            &mut task,
        );
        assert_eq!(sealed.status, 0);
        caps.close(0, source).unwrap();
        caps.close(0, f).unwrap();
        let rx = sealed.words[0];
        let second = if malformed { ENTRY } else { ENTRY + 4096 };
        let data: Vec<_> = [
            1,
            128,
            1,
            ENTRY,
            TOP,
            1,
            rx,
            ENTRY,
            0,
            4096,
            5,
            rx,
            second,
            0,
            4096,
            quartz_abi::launch::PRIVATE_DATA,
        ]
        .into_iter()
        .flat_map(u64::to_le_bytes)
        .collect();
        load_into(
            &mut caps.store_mut().vm,
            &b,
            LAB,
            DESC,
            4096,
            &data,
            Access::Read,
        )
        .unwrap();
        let owner = caps.store_mut().budget.insert(&b, &b).unwrap();
        let budget = caps.grant(0, &b, owner, R::MANAGE).unwrap();
        caps.store_mut().release(owner);
        let manager = caps.store_mut().processes.insert(&b, true).unwrap();
        let authority = caps.grant(0, &b, manager, R::MANAGE).unwrap();
        caps.store_mut().release(manager);
        let request = [authority.raw(), budget.raw(), 1, 1, 0, 0];
        let baseline = (b.used(), pool.remaining());
        let mut fail = if failures { 1 } else { 0 };
        let process = loop {
            let h = caps.store_mut().vm.platform();
            h.fail.set(fail);
            h.next.set(0);
            let result = task
                .request(&mut caps, &b, Op::ProcCreateEmpty, request)
                .and_then(|p| {
                    if let Err(e) =
                        task.request(&mut caps, &b, Op::ProcLoad, [p, DESC, 128, 0, 0, 0])
                    {
                        task.close(&mut caps, &b, p).unwrap();
                        return Err(e);
                    }
                    Ok(p)
                });
            let h = caps.store_mut().vm.platform();
            h.fail.set(0);
            assert!(h.active(LAB));
            if let Ok(handle) = result {
                assert!(!malformed);
                if failures {
                    assert!(fail > 60);
                }
                break Some(handle);
            }
            assert!(task.start.is_none());
            assert_eq!(h.leaves.len(), 1, "step {fail}");
            assert_eq!((b.used(), pool.remaining()), baseline, "step {fail}");
            if malformed {
                assert_eq!(
                    h.next.get(),
                    2,
                    "malformed image reached allocation or switch"
                );
            }
            if !failures {
                break None;
            }
            assert!(fail < 256, "no successful control");
            fail += 1;
        };
        if let Some(p) = process {
            let before = b.used();
            let clock = caps
                .store_mut()
                .vm
                .lookup(CHILD, Page::from_address(quartz_abi::time::PAGE).unwrap())
                .unwrap();
            assert_eq!(clock.access, Access::Read);
            let thread = task.request(
                &mut caps,
                &b,
                Op::ThreadCreate,
                [p, ENTRY, 0, SUPERVISE, 0, 0],
            );
            assert_eq!(thread.is_ok(), slots >= 5 && objects >= 10 && threads > 0);
            if let Ok(t) = thread {
                let start = [t, 0, 0, 0, 0, 0];
                assert_eq!(
                    task.request(&mut caps, &outsider, Op::ThreadStart, start),
                    Err(Error::Denied)
                );
                task.request(&mut caps, &b, Op::ThreadStart, start).unwrap();
                assert!(task.start.take().is_some());
                // Exhaust all remaining metadata headroom after admission.
                // Delivery must need no fresh reply slab or handle page.
                let pressure = b
                    .charge(Cost {
                        tables: 128 - b.used().tables,
                        ..Cost::default()
                    })
                    .unwrap();
                let admitted = b.used();
                match finish {
                    Finish::ParentExit => {
                        assert!(task.running());
                        assert_eq!(task.wait(&mut caps, &b, p), Err(Error::Busy));
                        task.abandon(&mut caps).unwrap();
                        assert!(!task.running());
                        task.abandon(&mut caps).unwrap();
                        assert_eq!(
                            task.wait(&mut caps, &b, p),
                            Ok([quartz_abi::task::STOPPED, 0, 0, 0])
                        );
                        assert_eq!(
                            task.complete(&mut caps, &b, R::MANAGE, Ok(Death::Exit(0))),
                            Err(Error::Busy)
                        );
                    }
                    Finish::Exit => {
                        task.complete(&mut caps, &b, R::MANAGE, Ok(Death::Exit(12)))
                            .unwrap();
                        assert_eq!(task.wait(&mut caps, &b, p), Ok([12, 0, 0, 0]));
                    }
                    Finish::Stop => {
                        task.request(&mut caps, &b, Op::TaskStop, [p, 0, 0, 0, 0, 0])
                            .unwrap();
                    }
                    Finish::DispatchError => {
                        assert_eq!(
                            task.complete(&mut caps, &b, R::MANAGE, Err(Error::Cancelled)),
                            Err(Error::Cancelled)
                        );
                    }
                    Finish::Fault => {
                        let death = Death::Fault {
                            vector: 14,
                            address: 7,
                            error: 4,
                        };
                        task.complete(&mut caps, &b, R::MANAGE, Ok(death)).unwrap();
                        let report = task.wait(&mut caps, &b, p).unwrap();
                        assert_eq!(report[..3], [FAULT + 14, 7, 4]);
                        let at_death = b.used();
                        assert_eq!(
                            task.complete(&mut caps, &b, R::MANAGE, Ok(death)),
                            Err(Error::Busy)
                        );
                        assert_eq!(b.used(), at_death);
                        assert_eq!(report[3] != 0, slots >= 6 && objects >= 11);
                        if report[3] != 0 {
                            assert_eq!(b.used(), admitted);
                            let reply = [report[3], TERMINATE, 0, 0, 0, 0];
                            task.request(&mut caps, &b, Op::FaultReply, reply).unwrap();
                            assert_eq!(
                                task.request(&mut caps, &b, Op::FaultReply, reply),
                                Err(Error::Stale)
                            );
                        }
                        assert_eq!(task.wait(&mut caps, &b, t), Ok([FAULT + 14, 7, 4, 0]));
                    }
                }
                drop(pressure);
                task.close(&mut caps, &b, t).unwrap();
            } else {
                assert_eq!(b.used(), before);
                assert!(task.start.is_none());
            }
            task.close(&mut caps, &b, p).unwrap();
            assert_eq!((b.used(), pool.remaining()), baseline);
            assert_eq!(caps.store_mut().vm.platform().leaves.len(), 1);
        } else {
            assert!(malformed || slots < 4 || objects < 9);
        }
        assert!(caps.lookup(0, authority, Kind::Process, R::MANAGE).is_ok());
    }
    assert_eq!(b.used(), Cost::default());
    assert_eq!(pool.remaining(), initial);
}
#[test]
fn user_g10_parent_exit_stops_running_child_under_pressure() {
    exercise_finish(6, 11, 1, false, false, Finish::ParentExit);
}
#[test]
fn user_e9_unused_supervision_reclaimed() {
    for finish in [Finish::Exit, Finish::Stop, Finish::DispatchError] {
        exercise_finish(6, 11, 1, false, false, finish);
    }
}
#[test]
fn user_e9_fault_with_no_spare_storage() {
    exercise(6, 11, 1, false, false);
}
#[test]
fn user_f6_validate_before_reserving() {
    exercise(12, 32, 1, true, false)
}
#[test]
fn user_f6_inject_each_machine_step_and_retry() {
    exercise(12, 32, 1, false, true)
}
#[test]
fn user_f6_slot_object_thread_and_reply_exhaustion() {
    for slots in 2..=6 {
        exercise(slots, 32, 1, false, false);
    }
    for objects in 3..=11 {
        exercise(12, objects, 1, false, false);
    }
    exercise(12, 32, 0, false, false);
}
#[test]
fn user_f6_delivery_is_independent_of_reason_and_execution() {
    let mut life = Lifecycle::default();
    life.start(R::MANAGE).unwrap();
    life.finish(Death::Exit(3), None).unwrap();
    assert!(life.terminal());
    assert_eq!(life.deliver(R::NONE), Err(Error::Denied));
    assert!(!life.delivered());
    assert_eq!(life.deliver(R::WAIT), Ok([3, 0, 0, 0]));
    assert!(life.delivered());
    assert_eq!(life.wait(R::WAIT), Ok([3, 0, 0, 0]));
}

#[test]
fn user_e4_empty_process_load_rollback_and_revoke() {
    load_and_revoke(false, false)
}
#[test]
fn user_g1_only_approved_archive_descriptors_and_sealed_procload() {
    load_and_revoke(true, false)
}
#[test]
fn user_g8_private_initializer_requires_seal_and_retains_issuer() {
    load_and_revoke(false, true)
}
fn load_and_revoke(check_archive: bool, private: bool) {
    let pool = Pool::new(
        Bitmap::seed(
            Box::leak(Box::new([0; 8])),
            Frame::from_address(0).unwrap(),
            &[(0, 256 * 4096)],
        )
        .unwrap(),
    );
    let b = Budget::new(
        Cost {
            tables: 256,
            pages: 96,
            objects: 32,
            threads: 1,
            pinned: 4,
            slots: 32,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let other = Budget::new(Cost::default(), Cost::default()).unwrap();
    let h = Machine {
        current: Cell::new(LAB),
        leaves: BTreeMap::new(),
        bytes: BTreeMap::new(),
        next: Cell::new(0),
        fail: Cell::new(0),
    };
    let mut vm = Vm::new(&pool, h);
    load_into(&mut vm, &b, LAB, DESC, 4096, &[], Access::ReadWrite).unwrap();
    let mut caps = Caps::with_directory(Inventory::new(vm), &b, 1).unwrap();
    let budget = caps.store_mut().budget.insert(&b, &b).unwrap();
    let manager = caps.store_mut().processes.insert(&b, true).unwrap();
    let factory = caps.store_mut().factory.insert(&b, ()).unwrap();
    let [budget, authority, factory] = [budget, manager, factory].map(|o| {
        let id = caps.grant(0, &b, o, R::MANAGE).unwrap();
        caps.store_mut().release(o);
        id.raw()
    });
    if check_archive {
        let baseline = (b.used(), pool.remaining());
        let approved = [[ENTRY, 4096, 0, 2, 5], [ENTRY + 4096, 4096, 2, 1, 3]];
        let mut task = Child::new(());
        for (index, value, count, entry) in [
            (2, 1, 2, ENTRY),
            (3, 1, 2, ENTRY),
            (1, 4095, 2, ENTRY),
            (5, ENTRY + 8192, 2, ENTRY),
            (9, 1, 2, ENTRY),
            (9, 5, 2, ENTRY),
            (9, 3, 1, ENTRY),
            (9, 3, 3, ENTRY),
            (9, 3, 2, ENTRY + 1),
        ] {
            let mut rows = [approved[0], approved[1], [ENTRY + 8192, 4096, 0, 1, 1]];
            rows[index / 5][index % 5] = value;
            let bytes: Vec<_> = rows
                .into_iter()
                .flatten()
                .flat_map(u64::to_le_bytes)
                .collect();
            caps.store_mut()
                .vm
                .copy(&b, LAB, DESC, Buffer::ToUser(&bytes))
                .unwrap();
            let request = [authority, budget, DESC, count, entry, R::WAIT.bits()];
            assert_eq!(
                task.request(&mut caps, &b, Op::ProcCreate, request),
                Err(Error::Unsupported)
            );
            assert_eq!((b.used(), pool.remaining()), baseline);
            assert!(caps.store_mut().vm.platform().active(LAB));
        }
    }
    let mut task = Child::new(());
    let mut calls = Calls::default();
    let code = calls
        .handle(
            &mut caps,
            &b,
            Op::VmoCreate as u64,
            [budget, 4096, 0, 0, 0, 0],
            &mut task,
        )
        .words[0];
    let rx = calls
        .handle(
            &mut caps,
            &b,
            Op::VmoSeal as u64,
            [factory, code, 0, 0, 0, 0],
            &mut task,
        )
        .words[0];
    let baseline = (b.used(), pool.remaining());
    let create = [authority, budget, 1, 1, 0, 0];
    let p = task
        .request(&mut caps, &b, Op::ProcCreateEmpty, create)
        .unwrap();
    if private {
        let template = calls
            .handle(
                &mut caps,
                &b,
                Op::VmoCreate as u64,
                [budget, 4096, 0, 0, 0, 0],
                &mut task,
            )
            .words[0];
        // CapRevoke invalidates descendants. The loader receives only
        // a READ | MAP descendant, while the issuer retains the root.
        let reader = caps
            .derive(0, &b, template.try_into().unwrap(), R::READ | R::MAP, None)
            .unwrap();
        let dest = ENTRY + 4096;
        let load = [p, DESC, 128, 0, 0, 0];
        let row = [
            1,
            128,
            1,
            ENTRY,
            TOP,
            0,
            rx,
            ENTRY,
            0,
            4096,
            5,
            reader.raw(),
            dest,
            0,
            4096,
            quartz_abi::launch::PRIVATE_DATA,
        ];
        let bytes: Vec<_> = row.into_iter().flat_map(u64::to_le_bytes).collect();
        caps.store_mut()
            .vm
            .copy(&b, LAB, DESC, Buffer::ToUser(&bytes))
            .unwrap();
        let before = (b.used(), pool.remaining());
        assert_eq!(
            task.request(&mut caps, &b, Op::ProcLoad, load),
            Err(Error::Denied)
        );
        assert_eq!((b.used(), pool.remaining()), before);
        let sealed = calls.handle(
            &mut caps,
            &b,
            Op::VmoSeal as u64,
            [factory, template, 0, 0, 0, 0],
            &mut task,
        );
        assert_eq!(sealed.status, 0);
        // Reuse the exact bytes so the source seal is the only changed precondition.
        task.request(&mut caps, &b, Op::ProcLoad, load).unwrap();
        let h = caps.store_mut().vm.platform();
        assert_eq!(
            h.leaves[&(CHILD, Page::from_address(dest).unwrap())].access,
            Access::ReadWrite
        );
        assert!(h.unmapped(CHILD, SCRATCH));
        let loaded = pool.remaining();
        caps.revoke(0, template.try_into().unwrap(), &mut calls)
            .unwrap();
        let h = caps.store_mut().vm.platform();
        assert!(h.unmapped(CHILD, dest));
        assert!(!h.unmapped(CHILD, ENTRY));
        assert_eq!(pool.remaining(), loaded + 1);
        assert_eq!(caps.inspect(0, reader), Err(Error::Stale));
        task.close(&mut caps, &b, p).unwrap();
        caps.close(0, template.try_into().unwrap()).unwrap();
        assert_eq!((b.used(), pool.remaining()), baseline);
        return;
    }
    let load = [p, DESC, 88, 0, 0, 0];
    assert_eq!(
        task.request(&mut caps, &other, Op::ProcLoad, load),
        Err(Error::Denied)
    );
    let thread = [p, ENTRY, 0, 0, 0, 0];
    assert!(
        task.request(&mut caps, &b, Op::ThreadCreate, thread)
            .is_err()
    );
    let empty = (b.used(), pool.remaining());
    let image = [1, 88, 1, ENTRY, TOP, 0, rx, ENTRY, 0, 4096, 5];
    for (i, v) in [
        (1, 95),
        (2, 3),
        (3, ENTRY - 1),
        (4, TOP - 8),
        (5, 2),
        (6, code),
        (7, BOOT),
        (8, 4096),
        (9, u64::MAX),
        (10, 7),
    ] {
        let mut row = image;
        row[i] = v;
        let bytes: Vec<_> = row.into_iter().flat_map(u64::to_le_bytes).collect();
        caps.store_mut()
            .vm
            .copy(&b, LAB, DESC, Buffer::ToUser(&bytes))
            .unwrap();
        assert!(task.request(&mut caps, &b, Op::ProcLoad, load).is_err());
        assert_eq!((b.used(), pool.remaining()), empty);
    }
    let bytes: Vec<_> = image.into_iter().flat_map(u64::to_le_bytes).collect();
    caps.store_mut()
        .vm
        .copy(&b, LAB, DESC, Buffer::ToUser(&bytes))
        .unwrap();
    for i in 1..256 {
        let h = caps.store_mut().vm.platform();
        h.next.set(0);
        h.fail.set(i);
        let result = task.request(&mut caps, &b, Op::ProcLoad, load);
        let h = caps.store_mut().vm.platform();
        h.fail.set(0);
        assert!(h.active(LAB));
        if result.is_ok() {
            assert!(i > 50);
            break;
        }
        assert_eq!(h.leaves.len(), 1, "step {i}");
        assert_eq!((b.used(), pool.remaining()), empty, "step {i}");
    }
    assert_eq!(
        task.request(&mut caps, &b, Op::ProcLoad, load),
        Err(Error::Busy)
    );
    let t = task
        .request(&mut caps, &b, Op::ThreadCreate, thread)
        .unwrap();
    caps.revoke(0, code.try_into().unwrap(), &mut calls)
        .unwrap();
    assert!(caps.store_mut().vm.platform().unmapped(CHILD, ENTRY));
    assert_eq!(
        task.request(&mut caps, &b, Op::ThreadStart, [t, 0, 0, 0, 0, 0]),
        Err(Error::Denied)
    );
    task.close(&mut caps, &b, t).unwrap();
    task.close(&mut caps, &b, p).unwrap();
    assert_eq!(b.used().slots + 1, baseline.0.slots);
    assert_eq!(pool.remaining(), baseline.1);
    let p = task
        .request(&mut caps, &b, Op::ProcCreateEmpty, create)
        .unwrap();
    task.close(&mut caps, &b, p).unwrap();
    assert_eq!(b.used().slots + 1, baseline.0.slots);
}

#[test]
fn user_g9_worker_failure_rolls_back_only_private_extents() {
    use quartz_abi::task::{PRIVATE_CONTEXT, ThreadLayout};
    use quartz_core::{sched::CpuQuota, task::Registry};
    let pool = Pool::new(
        Bitmap::seed(
            Box::leak(Box::new([0; 8])),
            Frame::from_address(0).unwrap(),
            &[(0, 256 * 4096)],
        )
        .unwrap(),
    );
    let b = Budget::new(
        Cost {
            tables: 128,
            pages: 64,
            objects: 16,
            threads: 2,
            slots: 2,
            pinned: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let quota = CpuQuota::new(100, 100).unwrap();
    let mut tasks = Registry::<(), 4>::default();
    let leader = tasks.admit(&b, &quota, ()).unwrap();
    let space = tasks.caller(leader).unwrap().space();
    let h = Machine {
        current: Cell::new(space),
        leaves: BTreeMap::new(),
        bytes: BTreeMap::new(),
        next: Cell::new(0),
        fail: Cell::new(0),
    };
    let mut vm = Vm::new(&pool, h);
    load_into(&mut vm, &b, space, ENTRY, 4096, &[], Access::ReadExecute).unwrap();
    let mut caps = Caps::with_directory(Inventory::new(vm), &b, 1).unwrap();
    let manager = tasks.grant_workers(leader, &mut caps, ENTRY).unwrap();
    let layout = ThreadLayout::worker(1).unwrap();
    let args = [
        manager.raw(),
        ENTRY,
        1,
        PRIVATE_CONTEXT,
        layout.stack(),
        layout.tls(),
    ];
    let base = (b.used(), pool.remaining());
    let mut stale = args;
    stale[0] += 1 << 32;
    stale[3] = 0;
    assert_eq!(
        tasks.worker_call(
            leader,
            &mut caps,
            Op::ThreadCreate as u64,
            stale,
            |_, _, _| unreachable!()
        ),
        Some(Err(Error::Invalid))
    );
    for (index, value) in [(1, ENTRY + 1), (3, 0), (4, STACK), (5, TLS)] {
        let mut bad = args;
        bad[index] = value;
        assert!(
            tasks
                .worker_call(
                    leader,
                    &mut caps,
                    Op::ThreadCreate as u64,
                    bad,
                    |_, _, _| panic!("bad layout reached HAL")
                )
                .unwrap()
                .is_err()
        );
    }
    for step in 1..=256 {
        let h = caps.store_mut().vm.platform();
        h.next.set(0);
        h.fail.set(step);
        let result = tasks
            .worker_call(
                leader,
                &mut caps,
                Op::ThreadCreate as u64,
                args,
                |_, _, _| Ok(()),
            )
            .unwrap();
        let h = caps.store_mut().vm.platform();
        h.fail.set(0);
        if let Ok(raw) = result {
            assert!(step > 60);
            assert_eq!(h.leaves.len(), 19);
            assert_eq!(
                tasks.worker_call(
                    leader,
                    &mut caps,
                    Op::CapClose as u64,
                    [raw, 0, 0, 0, 0, 0],
                    |_, _, _| unreachable!()
                ),
                Some(Ok(0))
            );
            assert_eq!((b.used(), pool.remaining()), base);
            break;
        }
        assert_ne!(step, 256);
        assert_eq!(h.leaves.len(), 1);
        assert_eq!((b.used(), pool.remaining()), base);
        assert!(tasks.last(leader).unwrap());
    }
    let pressure = b
        .charge(Cost {
            slots: 1,
            ..Cost::default()
        })
        .unwrap();
    assert_eq!(
        tasks.worker_call(
            leader,
            &mut caps,
            Op::ThreadCreate as u64,
            args,
            |_, _, _| Ok(())
        ),
        Some(Err(Error::Quota))
    );
    drop(pressure);
    assert_eq!((b.used(), pool.remaining()), base);
    assert!(tasks.last(leader).unwrap());
}
