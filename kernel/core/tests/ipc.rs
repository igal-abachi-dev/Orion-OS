//! Deterministic single-core IPC. The mock owns independent roots and bytes.
use quartz_abi::{CapId, Error, Rights as R, Syscall as Op, ipc::MODE};
use quartz_core::{
    hal::*,
    mem::*,
    sched::CpuQuota,
    syscall::*,
    task::{Registry, dispatch::Context},
    vm::{MapGrant, Vm},
};
use std::{
    cell::{Cell, RefCell, RefMut},
    collections::BTreeMap,
};
const ADDR: u64 = STACK - 4096;
const INF: u64 = u64::MAX;
const MED: u64 = u64::MAX - 1;
struct Host {
    fenced: bool,
    current: Cell<Space>,
    fail: Cell<Option<Space>>,
    fail_copy: Cell<bool>,
    leaves: BTreeMap<(Space, Page), Mapping>,
    bytes: RefCell<BTreeMap<Frame, [u8; 4096]>>,
    reads: Vec<(Space, u64, usize)>,
}
impl Host {
    fn frame(&self, s: Space) -> Frame {
        self.leaves[&(s, Page::from_address(ADDR).unwrap())].frame
    }
    fn page(&self, s: Space) -> RefMut<'_, [u8; 4096]> {
        let f = self.frame(s);
        RefMut::map(self.bytes.borrow_mut(), |b| b.get_mut(&f).unwrap())
    }
    fn message(&self, s: Space, input: &[u8], capacity: u16) {
        let mut p = self.page(s);
        p.fill(0xdd);
        p[..16].fill(0);
        p[0] = 1;
        p[2] = 16;
        p[4..6].copy_from_slice(&(input.len() as u16).to_le_bytes());
        p[6..8].copy_from_slice(&capacity.to_le_bytes());
        p[16..16 + input.len()].copy_from_slice(input);
    }
}
impl Frames for Host {
    fn zero(&mut self, f: Frame) -> Result<(), Error> {
        self.bytes.get_mut().insert(f, [0; 4096]);
        Ok(())
    }
}
impl Translation for Host {
    fn replace(
        &mut self,
        s: Space,
        p: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Result<(), Error> {
        assert_eq!(self.leaves.remove(&(s, p)), old);
        if let Some(m) = new {
            self.leaves.insert((s, p), m);
        }
        Ok(())
    }
}
impl RevokeTranslation for Host {
    fn fence_dma(&mut self, _: quartz_core::cap::Branch<'_>) {
        self.fenced = self
            .leaves
            .contains_key(&(Space(3), Page::from_address(WORD).unwrap()));
    }
    fn invalidate_live(&mut self, s: Space, p: Page, m: Mapping) {
        assert_eq!(self.leaves.remove(&(s, p)), Some(m))
    }
    fn release_root(&mut self, _: Space) -> Result<(), Error> {
        Ok(())
    }
}
impl UserAccess for Host {
    fn verify(&self, s: Space, p: Page, m: Mapping) -> Result<(), Error> {
        assert!(self.active(s));
        assert_eq!(self.leaves.get(&(s, p)), Some(&m));
        Ok(())
    }
    fn transfer(&mut self, s: Space, a: u64, b: Buffer<'_>) -> Result<(), Error> {
        assert!(self.active(s));
        if (WORD..WORD + 20480).contains(&a) {
            let base = a & !4095;
            let frame = self.leaves[&(s, Page::from_address(base).unwrap())].frame;
            let off = (a - base) as usize;
            let Buffer::FromUser(out) = b else {
                return Err(Error::Invalid);
            };
            self.reads.push((s, a, out.len()));
            out.copy_from_slice(&self.bytes.borrow()[&frame][off..off + out.len()]);
            return Ok(());
        }
        let off = (a - ADDR) as usize;
        match b {
            Buffer::FromUser(out) => {
                self.reads.push((s, a, out.len()));
                out.copy_from_slice(&self.page(s)[off..off + out.len()]);
            }
            Buffer::ToUser(data) => {
                if self.fail_copy.replace(false) {
                    return Err(Error::Invalid);
                }
                self.page(s)[off..off + data.len()].copy_from_slice(data)
            }
        }
        Ok(())
    }
}
impl Platform for Host {
    fn active(&self, s: Space) -> bool {
        self.current.get() == s
    }
    fn switch(&self, s: Space) -> Result<(), Error> {
        self.current.set(s);
        if self.fail.get() == Some(s) {
            self.fail.set(None);
            return Err(Error::Quota);
        }
        Ok(())
    }
    fn unmapped(&self, s: Space, a: u64) -> bool {
        !self
            .leaves
            .contains_key(&(s, Page::from_address(a).unwrap()))
    }
    fn debug(&self, _: &str) {
        panic!()
    }
}
#[derive(Default)]
struct State {
    calls: Calls,
    out: Option<(u64, [u64; 6])>,
}
impl Context for State {
    fn complete(&mut self, s: u64, out: [u64; 6]) {
        assert!(self.out.replace((s, out)).is_none(), "duplicate completion")
    }
    fn calls(&mut self) -> &mut Calls {
        &mut self.calls
    }
}
struct Rig<'a> {
    sponsor: &'a Budget<'a>,
    b: &'a Budget<'a>,
    quota: &'a CpuQuota<'a>,
    caps: Caps<'a, Host>,
    tasks: Registry<'a, State, 8>,
    ids: [ObjectId; 3],
    root: CapId,
    r: CapId,
    c: [CapId; 2],
    now: u64,
}
impl Rig<'_> {
    fn host(&mut self) -> &Host {
        self.caps.store_mut().vm.platform()
    }
    fn send(&mut self, i: usize, op: Op, h: u64, d: u64, data: [u64; 4]) {
        let active = self.tasks.caller(self.ids[i]).unwrap().space();
        self.host().current.set(active);
        let [a, b, c, e] = data;
        assert!(
            ipc::request(
                &mut self.caps,
                &mut self.tasks,
                self.ids[i],
                op as u64,
                [h, d, a, b, c, e],
                self.now,
                false
            )
            .unwrap()
        );
    }
    fn recv(&mut self, d: u64) {
        self.send(
            0,
            Op::IpcRecv,
            self.r.raw(),
            d,
            if d == MED { [ADDR, 0, 0, 0] } else { [0; 4] },
        )
    }
    fn call(&mut self, i: usize, d: u64) {
        self.send(
            i,
            Op::IpcCall,
            self.c[i - 1].raw(),
            d,
            if d == MED {
                [ADDR, 0, 0, 0]
            } else {
                [1, 2, 3, 4]
            },
        )
    }
    fn take(&mut self, i: usize) -> Option<(u64, [u64; 6])> {
        self.tasks.context(self.ids[i]).unwrap().1.out.take()
    }
    fn ok(&mut self, i: usize) -> [u64; 6] {
        let (s, out) = self.take(i).unwrap();
        assert_eq!(s, 0);
        out
    }
    fn err(&mut self, i: usize, e: Error) {
        assert_eq!(self.take(i), Some((e as u64, [0; 6])))
    }
    fn drain(&mut self) {
        ipc::drain(&mut self.caps, &mut self.tasks, || self.now).unwrap()
    }
    fn local(&mut self, op: Op, args: [u64; 6]) -> [u64; 4] {
        events::request(
            &mut self.caps,
            self.tasks.caller(self.ids[0]).unwrap(),
            self.ids[0],
            op as u64,
            args,
            self.now,
        )
        .unwrap()
        .unwrap()
        .unwrap()
    }
}
fn run(alias: bool, test: impl FnOnce(&mut Rig<'_>)) {
    setup(alias, false, test)
}
fn setup(alias: bool, inversion: bool, test: impl FnOnce(&mut Rig<'_>)) {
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
            pages: 16,
            objects: 64,
            slots: 64,
            tables: 256,
            pinned: 6,
            threads: 4,
            queued: 16,
        },
        Cost::default(),
    )
    .unwrap();
    let sponsor = Budget::new(b.available(), Cost::default()).unwrap();
    let q = CpuQuota::new(56, 100).unwrap().with_completion(6).unwrap();
    let client = CpuQuota::new(10, 100).unwrap();
    let middle = CpuQuota::new(20, 100).unwrap().with_completion(2).unwrap();
    {
        let mut tasks = Registry::<State, 8>::default();
        let ids = std::array::from_fn(|i| {
            use quartz_core::sched::Band;
            match (inversion, i) {
                (true, 1) => tasks.admit_at(&b, &client, State::default(), Band::Input),
                (true, 2) => tasks.admit_at(&b, &middle, State::default(), Band::Display),
                _ => tasks.admit(&b, &q, State::default()),
            }
            .unwrap()
        });
        let mut vm = Vm::new(
            &pool,
            Host {
                fenced: false,
                current: Cell::new(LAB),
                fail: Cell::new(None),
                fail_copy: Cell::new(false),
                leaves: BTreeMap::new(),
                bytes: RefCell::default(),
                reads: vec![],
            },
        );
        let shared = vm.create(&b, R::MANAGE, 4096).unwrap();
        for i in 3..=5 {
            let obj = if alias {
                shared
            } else {
                vm.create(&b, R::MANAGE, 4096).unwrap()
            };
            let g = MapGrant::new(Space(i), R::MAP, obj, R::READ | R::WRITE | R::MAP).unwrap();
            vm.map(g, ADDR, 0, 4096, Access::ReadWrite).unwrap();
            if !alias {
                vm.close(obj).unwrap()
            }
        }
        vm.close(shared).unwrap();
        let mut caps = Caps::for_owners(Inventory::new(vm), &b, 3, 64).unwrap();
        let root = ipc::create(&mut caps, tasks.caller(ids[0]).unwrap()).unwrap();
        let r = caps.derive(0, &b, root, R::RECEIVE, None).unwrap();
        let c = std::array::from_fn(|i| {
            let h = caps
                .derive(
                    0,
                    &b,
                    root,
                    R::DERIVE | R::GRANT | R::CALL,
                    Some(41 + i as u64),
                )
                .unwrap();
            let child = caps.derive_to(0, i + 1, &b, h, R::CALL).unwrap();
            caps.close(0, h).unwrap();
            child
        });
        let mut f = Rig {
            sponsor: &sponsor,
            b: &b,
            quota: &q,
            caps,
            tasks,
            ids,
            root,
            r,
            c,
            now: 1,
        };
        test(&mut f);
        f.host().current.set(LAB);
        for id in ids {
            if let Ok(caller) = f.tasks.caller(id) {
                Calls::retire(&mut f.caps, caller).unwrap();
            }
        }
        assert_eq!(b.used().queued, 0);
    }
    assert_eq!(b.used(), Cost::default());
}
#[test]
fn ipc_b1_authority_replay_and_after_reply() {
    run(false, |f| {
        assert_eq!(
            f.caps.derive(1, f.b, f.c[0], R::CALL, Some(17)),
            Err(Error::Denied)
        );
        f.call(1, INF);
        f.recv(INF);
        let msg = f.ok(0);
        assert_eq!(&msg[..5], &[1, 2, 3, 4, 41]);
        let token = msg[5];
        f.send(2, Op::IpcReply, token, 0, [1; 4]);
        f.err(2, Error::Denied);
        f.send(0, Op::IpcReplyRecv, token, 0, [11; 4]);
        assert_eq!(f.take(0), Some((MODE | Error::Timeout as u64, [0; 6])));
        assert_eq!(f.ok(1), [11, 11, 11, 11, 0, 0]);
        f.send(0, Op::IpcReply, token, 0, [1; 4]);
        f.err(0, Error::Stale);
        assert!(f.host().reads.is_empty())
    })
}
#[test]
fn ipc_b1_charge_per_sender_and_preserve_receiver() {
    run(false, |f| {
        f.host().message(Space(4), b"large", 3);
        f.host().message(Space(5), b"ok", 3);
        f.host().message(Space(3), b"", 4);
        f.call(1, MED);
        f.call(2, MED);
        assert_eq!(f.take(2), None);
        f.host().page(Space(5))[16] = 0;
        f.recv(MED);
        f.err(1, Error::Invalid);
        let msg = f.ok(0);
        assert_eq!(&msg[..5], &[2, 0, 0, 0, 42]);
        assert_eq!(&f.host().page(Space(3))[16..21], b"ok\0\0\xdd");
        assert_eq!(f.host().reads.len(), 5);
        f.host().message(Space(3), b"!", 1);
        f.send(0, Op::IpcReply, msg[5], MODE, [ADDR, 0, 0, 0]);
        f.err(0, Error::Invalid);
        f.host().message(Space(3), b"!", 0);
        f.send(0, Op::IpcReply, msg[5], MODE, [ADDR, 0, 0, 0]);
        f.ok(0);
        f.ok(2);
        assert_eq!(&f.host().page(Space(5))[16..19], b"!\0\0");
    })
}
#[test]
fn ipc_b1_root_rollback_and_alias() {
    for alias in [false, true] {
        run(alias, |f| {
            f.host().message(Space(3), b"", 5);
            f.recv(MED);
            f.host().message(Space(4), b"x", 0);
            if !alias {
                f.host().fail.set(Some(Space(3)))
            }
            f.call(1, MED);
            assert!(f.host().active(Space(4)));
            f.err(1, if alias { Error::Invalid } else { Error::Quota });
            if alias {
                assert_eq!(f.take(0), None)
            } else {
                f.err(0, Error::Quota)
            }
        })
    }
}

#[test]
fn ipc_b1_close_and_recycle_both_sides_of_delivery() {
    for delivered in [false, true] {
        run(false, |f| {
            f.recv(INF);
            let stale = f.r;
            if delivered {
                f.call(1, INF);
                f.ok(0);
            }
            f.caps.close(0, stale).unwrap();
            f.r = f.caps.derive(0, f.b, f.root, R::RECEIVE, None).unwrap();
            assert_ne!(stale, f.r);
            f.drain();
            if delivered {
                f.err(1, Error::PeerGone)
            } else {
                f.err(0, Error::Cancelled)
            }
            f.drain();
            assert_eq!(f.b.used().queued, 0);
            f.call(1, INF);
            f.recv(INF);
            let token = f.ok(0)[5];
            f.send(0, Op::IpcReply, token, 0, [1; 4]);
            f.ok(0);
            f.ok(1);
        });
        run(false, |f| {
            f.call(1, INF);
            if delivered {
                f.recv(INF);
                f.ok(0);
            }
            f.caps.close(1, f.c[0]).unwrap();
            f.drain();
            f.err(1, Error::Cancelled);
            assert_eq!(f.b.used().queued, 0);
        });
    }
}
#[test]
fn ipc_b1_revoke_and_peer_exit() {
    for delivered in [false, true] {
        run(false, |f| {
            f.call(1, INF);
            if delivered {
                f.recv(INF);
                f.ok(0);
            }
            f.caps.revoke(0, f.root, &mut Calls::default()).unwrap();
            f.drain();
            f.err(1, Error::Cancelled);
            f.drain();
            assert_eq!(f.b.used().queued, 0);
        });
        run(false, |f| {
            f.call(1, INF);
            if delivered {
                f.recv(INF);
                f.ok(0);
            }
            f.host().current.set(LAB);
            Calls::retire(&mut f.caps, f.tasks.caller(f.ids[0]).unwrap()).unwrap();
            f.drain();
            f.err(1, Error::PeerGone);
            assert_eq!(f.b.used().queued, 0);
        });
    }
}
#[test]
fn ipc_b1_deadline_between_traps_does_not_consume_a_new_receive() {
    run(false, |f| {
        f.call(1, 5);
        f.now = 5;
        f.recv(INF);
        assert_eq!(f.take(0), None);
        f.drain();
        f.err(1, Error::Timeout);
        f.call(2, 10);
        let h = f.ok(0)[5];
        f.now = 10;
        f.send(0, Op::IpcReply, h, 0, [1; 4]);
        f.err(0, Error::Timeout);
        f.drain();
        f.err(2, Error::Timeout);
        f.send(0, Op::IpcReply, h, 0, [1; 4]);
        f.err(0, Error::Stale);
    });
}
#[test]
fn ipc_b1_notification_and_request_are_independent() {
    run(false, |f| {
        let set = f.local(Op::WaitSetCreate, [0; 6])[0];
        let ev = f.local(Op::EventCreate, [0; 6])[0];
        let x = f.local(Op::WaitSetControl, [set, 1, 9, f.r.raw(), 1, 0])[0];
        let y = f.local(Op::WaitSetControl, [set, 1, 8, ev, 1, 0])[0];
        f.call(1, INF);
        f.local(Op::EventSignal, [ev, 1, 0, 0, 0, 0]);
        assert_eq!(
            f.local(Op::WaitMany, [set, 2, 0, 0, 0, 0]),
            [9, x | (1 << 32), 8, y | (1 << 32)]
        );
        assert_eq!(f.local(Op::EventWait, [ev, 1, 0, 0, 0, 0]), [1, 0, 0, 0]);
        f.recv(0);
        let token = f.ok(0)[5];
        f.send(0, Op::IpcReplyRecv, token, 7, [1; 4]);
        f.ok(1);
        f.now = 7;
        f.drain();
        assert_eq!(f.take(0), Some((MODE | Error::Timeout as u64, [0; 6])));
    });
}
#[test]
fn ipc_b1_receiver_first_rejects_mixed_modes_and_restores_root_after_failure() {
    run(false, |f| {
        f.host().message(Space(3), b"", 8);
        f.recv(MED);
        f.call(1, INF);
        f.err(1, Error::Invalid);
        assert_eq!(f.take(0), None);
        f.host().message(Space(4), b"XY", 8);
        f.call(1, MED);
        let h = f.ok(0)[5];
        assert!(f.host().active(Space(4)));
        assert_eq!(&f.host().page(Space(3))[16..24], b"XY\0\0\0\0\0\0");
        f.host().message(Space(3), b"ok", 0);
        f.host().fail.set(Some(Space(4)));
        f.send(0, Op::IpcReply, h, MODE, [ADDR, 0, 0, 0]);
        f.err(0, Error::Quota);
        assert!(f.host().active(Space(3)));
        assert_eq!(f.take(1), None);
        f.host().fail_copy.set(true);
        f.send(0, Op::IpcReply, h, MODE, [ADDR, 0, 0, 0]);
        f.err(0, Error::Invalid);
        assert!(f.host().active(Space(3)));
        assert_eq!(f.b.used().pinned, 0);
        assert_eq!(f.take(1), None);
        f.send(0, Op::IpcReply, h, MODE, [ADDR, 0, 0, 0]);
        f.ok(0);
        f.ok(1);
        assert_eq!(&f.host().page(Space(4))[16..24], b"ok\0\0\0\0\0\0");
    });
}

#[test]
fn ipc_b1_dispatch_expiry_charges_service_and_wake_but_never_idle() {
    use quartz_core::{sched::Turn, task::dispatch::*};
    struct Driver {
        poll: bool,
        event: u64,
        set: u64,
        ticks: Cell<&'static [u64]>,
        server_started: bool,
        completed: [bool; 3],
    }
    impl<'a> Machine<'a, Host, (), State, 8> for Driver {
        fn now(&self) -> u64 {
            let times = self.ticks.get();
            if times.len() > 1 {
                self.ticks.set(&times[1..]);
            }
            times[0]
        }
        fn idle(&mut self, at: Option<u64>) {
            assert!(!self.poll);
            match at {
                Some(10) => self.ticks.set(&[10, 10, 13]),
                Some(20) => self.ticks.set(&[20]),
                _ => panic!("unexpected wake {at:?}"),
            }
        }
        fn enter(
            &mut self,
            vm: &mut Memory<'a, Host>,
            space: Space,
            c: &mut State,
            turn: Turn,
        ) -> Trap {
            vm.platform().switch(space).unwrap();
            let slot = space.0 as usize - 3;
            if slot == 0 && !self.server_started {
                self.server_started = true;
                assert_eq!(turn.start(0), 10);
                if self.poll {
                    // Return at 9, cross the deadline during syscall handling,
                    // then spend three units waking the timed-out sender.
                    self.ticks.set(&[9, 10, 10, 13]);
                    return Trap::Call(Op::WaitMany as u64, [self.set, 1, 0, 0, 0, 0]);
                }
                return Trap::Call(Op::EventWait as u64, [self.event, 1, 20, 0, 0, 0]);
            }
            if slot < 2 {
                assert_eq!(c.out.take(), Some((Error::Timeout as u64, [0; 6])));
            }
            assert!(!self.completed[slot]);
            self.completed[slot] = true;
            Trap::Call(Op::ThreadExit as u64, [0; 6])
        }
        fn make(&mut self, _: &Host, _: Launch) -> Result<State, Error> {
            Err(Error::Unsupported)
        }
    }
    for poll in [true, false] {
        run(false, |f| {
            let set = f.local(Op::WaitSetCreate, [0; 6])[0];
            let event = f.local(Op::EventCreate, [0; 6])[0];
            f.local(Op::WaitSetControl, [set, 1, 42, f.r.raw(), 1, 0]);
            f.call(1, 10);
            let mut d = Driver {
                poll,
                event,
                set,
                ticks: Cell::new(&[0]),
                server_started: false,
                completed: [false; 3],
            };
            drive(
                &mut f.tasks,
                &mut f.caps,
                &mut Child::in_registry(()),
                &mut d,
                None,
                3,
            )
            .unwrap();
            assert_eq!(d.completed, [true; 3]);
            assert_eq!(f.quota.slice(20), Ok(if poll { 37 } else { 47 }));
        });
    }
}

#[test]
fn ipc_b1_stack_extent_and_revocation_with_no_budget_left() {
    run(false, |f| {
        for bad in [0, STACK - STACK_BYTES - 4096, STACK, ADDR + 1, u64::MAX] {
            f.send(1, Op::IpcCall, f.c[0].raw(), MED, [bad, 0, 0, 0]);
            f.err(1, Error::Invalid);
            assert!(f.host().reads.is_empty());
        }
        f.call(1, INF);
        f.call(2, INF);
        let pressure = f.b.charge(f.b.available()).unwrap();
        f.caps.revoke(0, f.root, &mut Calls::default()).unwrap();
        f.drain();
        f.err(1, Error::Cancelled);
        f.err(2, Error::Cancelled);
        drop(pressure);
        assert_eq!(f.b.used().queued, 0);
    })
}

fn transfers(f: &mut Rig<'_>, i: usize, src: &[(CapId, R)], accept: u8) {
    let s = Space(i as u64 + 3);
    f.host().message(s, b"", 1);
    let mut p = f.host().page(s);
    p[0] = 2;
    p[2] = 48;
    p[8] = src.len() as u8;
    p[9] = accept;
    for (i, (id, r)) in src.iter().enumerate() {
        let off = 16 + i * 16;
        p[off..off + 8].copy_from_slice(&id.raw().to_le_bytes());
        p[off + 8..off + 16].copy_from_slice(&r.bits().to_le_bytes());
    }
}
fn offer(f: &mut Rig<'_>) -> (CapId, CapId) {
    let root = ipc::create(&mut f.caps, f.tasks.caller(f.ids[1]).unwrap()).unwrap();
    let source = f
        .caps
        .derive(1, f.b, root, R::CALL | R::GRANT, Some(90))
        .unwrap();
    (root, source)
}
#[test]
fn ipc_b2_move_pair_preserves_badge_and_revocation() {
    run(false, |f| {
        let (a, x) = offer(f);
        let (_, y) = offer(f);
        transfers(f, 1, &[(x, R::CALL), (y, R::CALL)], 0);
        f.send(1, Op::CapGrant, f.c[0].raw(), MED, [ADDR, 0, 0, 0]);
        assert_eq!(f.take(1), None);
        f.host().page(Space(4))[16..48].fill(0);
        transfers(f, 0, &[], 2);
        f.recv(MED);
        let msg = f.ok(0);
        assert_eq!([msg[0], msg[1], msg[4]], [0, 2, 41]);
        assert_ne!(msg[2], msg[3]);
        for (src, raw) in [(x, msg[2]), (y, msg[3])] {
            assert_eq!(f.caps.inspect(1, src), Err(Error::Stale));
            let cap = f.caps.inspect(0, raw.try_into().unwrap()).unwrap();
            assert_eq!((cap.rights, cap.badge), (R::CALL, Some(90)));
        }
        f.caps.revoke(1, a, &mut Calls::default()).unwrap();
        assert_eq!(
            f.caps.inspect(0, msg[2].try_into().unwrap()),
            Err(Error::Stale)
        );
        assert!(f.caps.inspect(0, msg[3].try_into().unwrap()).is_ok());
        f.host().message(Space(3), b"", 0);
        f.send(0, Op::IpcReply, msg[5], MODE, [ADDR, 0, 0, 0]);
        f.ok(0);
        f.ok(1);
    })
}
#[test]
fn ipc_b2_rollback_every_reservation_and_cancel_on_revoke() {
    for fail in 0..=3 {
        run(false, |f| {
            let (a, x) = offer(f);
            let (_, y) = offer(f);
            transfers(f, 1, &[(x, R::CALL), (y, R::CALL)], 0);
            f.call(1, MED);
            assert_eq!(f.take(1), None);
            if fail == 3 {
                f.caps.revoke(1, a, &mut Calls::default()).unwrap();
                f.drain();
                f.err(1, Error::Cancelled);
                assert!(f.caps.inspect(1, y).is_ok());
                return;
            }
            let base = f.b.used().slots;
            let pressure =
                f.b.charge(Cost {
                    slots: f.b.available().slots - fail,
                    ..Cost::default()
                })
                .unwrap();
            transfers(f, 0, &[], 2);
            f.host().fail_copy.set(fail == 2);
            f.recv(MED);
            let err = if fail == 2 {
                Error::Invalid
            } else {
                Error::Quota
            };
            f.err(0, err);
            f.err(1, err);
            drop(pressure);
            assert_eq!(f.b.used().slots, base);
            assert!(f.caps.inspect(1, x).is_ok() && f.caps.inspect(1, y).is_ok());
        })
    }
}
#[test]
fn ipc_b2_no_implicit_consent_or_escalation() {
    run(false, |f| {
        let (_, x) = offer(f);
        transfers(f, 0, &[], 0);
        f.recv(MED);
        for (src, err) in [
            (vec![(x, R::CALL), (x, R::CALL)], Error::Invalid),
            (vec![(x, R::RECEIVE)], Error::Denied),
            (vec![(f.c[0], R::CALL)], Error::Denied),
            (vec![(x, R::CALL)], Error::Invalid),
        ] {
            transfers(f, 1, &src, 0);
            f.call(1, MED);
            f.err(1, err);
            assert_eq!(f.take(0), None);
            assert!(f.caps.inspect(1, x).is_ok());
        }
        f.caps.close(0, f.r).unwrap();
        f.drain();
        f.err(0, Error::Cancelled);
    })
}

#[test]
fn ipc_b2_reply_pair_and_rejected_copy_preserve_token() {
    run(false, |f| {
        let make =
            |f: &mut Rig<'_>| ipc::create(&mut f.caps, f.tasks.caller(f.ids[0]).unwrap()).unwrap();
        let (x, y) = (make(f), make(f));
        transfers(f, 1, &[], 2);
        f.call(1, MED);
        f.host().message(Space(3), b"", 0);
        f.recv(MED);
        let token = f.ok(0)[5];
        transfers(f, 0, &[(x, R::CALL), (y, R::RECEIVE)], 0);
        f.host().page(Space(3))[6] = 0;
        f.host().fail_copy.set(true);
        f.send(0, Op::IpcReply, token, MODE, [ADDR, 0, 0, 0]);
        f.err(0, Error::Invalid);
        assert_eq!(f.take(1), None);
        assert!(f.caps.inspect(0, x).is_ok() && f.caps.inspect(0, y).is_ok());
        f.send(0, Op::IpcReply, token, MODE, [ADDR, 0, 0, 0]);
        f.ok(0);
        let out = f.ok(1);
        assert_eq!(out[1], 2);
        for (h, r, src) in [(out[2], R::CALL, x), (out[3], R::RECEIVE, y)] {
            assert_eq!(f.caps.inspect(1, h.try_into().unwrap()).unwrap().rights, r);
            assert_eq!(f.caps.inspect(0, src), Err(Error::Stale));
        }
        f.send(0, Op::IpcReply, token, 0, [0; 4]);
        f.err(0, Error::Stale);
    })
}

#[test]
fn ipc_b2_query_visibility_and_seal_during_queue() {
    use quartz_abi::Kind;
    use quartz_core::cap::References;
    run(false, |f| {
        let b = f.b;
        let v = f.caps.store_mut().vm.create(b, R::MANAGE, 8192).unwrap();
        let rights = R::GRANT | R::READ | R::WRITE | R::MANAGE | R::MAP | R::DERIVE;
        let source = f.caps.grant(1, b, v, rights).unwrap();
        f.caps.store_mut().release(v);
        let blind = f.caps.derive(1, b, source, R::MAP, None).unwrap();
        let factory = f.caps.store_mut().factory.insert(b, ()).unwrap();
        let code = f.caps.grant(1, b, factory, R::MANAGE).unwrap();
        f.caps.store_mut().release(factory);
        let call = |f: &mut Rig<'_>, op: Op, id: CapId, arg: u64| {
            Calls::default().local(
                &mut f.caps,
                f.tasks.caller(f.ids[1]).unwrap(),
                op as u64,
                [id.raw(), arg, 0, 0, 0, 0],
            )
        };
        assert_eq!(
            call(f, Op::ObjectQuery, source, 0).words,
            [Kind::Vmo.wire(), rights.bits(), 8192, 0]
        );
        assert_eq!(
            call(f, Op::ObjectQuery, blind, 0).words,
            [Kind::Vmo.wire(), R::MAP.bits(), 0, 0]
        );
        transfers(f, 1, &[(source, R::WRITE)], 0);
        f.call(1, MED);
        assert_eq!(f.take(1), None);
        // Simulate a sibling sealing after the sender blocks.
        assert_eq!(call(f, Op::VmoSeal, code, source.raw()).status, 0);
        transfers(f, 0, &[], 1);
        f.recv(MED);
        f.err(1, Error::Denied);
        assert_eq!(f.take(0), None);
        // The receiver is still waiting. A READ move remains valid.
        let read = f
            .caps
            .derive(1, b, source, R::READ | R::GRANT, None)
            .unwrap();
        transfers(f, 1, &[(read, R::READ)], 0);
        f.call(1, MED);
        let receipt = f.ok(0);
        assert_eq!(receipt[1], 1);
        assert_eq!(
            f.caps
                .inspect(0, receipt[2].try_into().unwrap())
                .unwrap()
                .rights,
            R::READ
        );
        f.host().message(Space(3), b"", 0);
        f.send(0, Op::IpcReply, receipt[5], MODE, [ADDR, 0, 0, 0]);
        f.ok(0);
        f.ok(1);
        assert_eq!(
            call(f, Op::ObjectQuery, source, 0).words,
            [Kind::Vmo.wire(), rights.bits() & !R::WRITE.bits(), 8192, 0]
        );
        let obj = f.caps.store_mut().budget.insert(b, b).unwrap();
        let budget = f.caps.grant(1, b, obj, R::MANAGE).unwrap();
        f.caps.store_mut().release(obj);
        assert_eq!(
            call(f, Op::ObjectQuery, budget, 0).words,
            [Kind::Budget.wire(), R::MANAGE.bits(), 0, 0]
        );
        let bad = call(f, Op::ObjectQuery, budget, 1);
        assert_eq!((bad.status, bad.words), (Error::Invalid as u64, [0; 4]));
        let proc = f.caps.store_mut().processes.insert(b, false).unwrap();
        let obj = f.caps.store_mut().replies.insert(b, proc).unwrap();
        let hidden = f.caps.grant(0, b, obj, R::CALL).unwrap();
        f.caps.store_mut().release(obj);
        let reply = Calls::default().handle(
            &mut f.caps,
            b,
            Op::ObjectQuery as u64,
            [hidden.raw(), 0, 0, 0, 0, 0],
            &mut Child::in_registry(()),
        );
        assert_eq!((reply.status, reply.words), (Error::Stale as u64, [0; 4]));
        f.caps.close(0, hidden).unwrap();
        f.caps.store_mut().release(proc);
    })
}

impl Rig<'_> {
    fn retire(&mut self, i: usize) {
        self.host().current.set(LAB);
        Calls::retire(&mut self.caps, self.tasks.caller(self.ids[i]).unwrap()).unwrap()
    }
    fn empty(&mut self, set: u64) {
        assert_eq!(
            events::request(
                &mut self.caps,
                self.tasks.caller(self.ids[0]).unwrap(),
                self.ids[0],
                Op::WaitMany as u64,
                [set, 1, 0, 0, 0, 0],
                self.now
            ),
            Some(Err(Error::Timeout))
        );
    }
    fn watch(&mut self, h: CapId) -> (u64, u64) {
        let set = self.local(Op::WaitSetCreate, [0; 6])[0];
        let gen_id = self.local(Op::WaitSetControl, [set, 1, 7, h.raw(), 1, 0])[0];
        (set, gen_id)
    }
    fn gone_once(&mut self, (set, generation): (u64, u64)) {
        assert_eq!(
            self.local(Op::WaitMany, [set, 1, 0, 0, 0, 0]),
            [7, generation | (4 << 32), 0, 0]
        );
        self.local(Op::WaitSetControl, [set, 2, 7, 0, 0, generation]);
        self.empty(set);
    }
}

#[test]
fn ipc_b3_last_writer_dies_after_readiness() {
    run(false, |f| {
        let watch = f.watch(f.r);
        f.caps.close(0, f.root).unwrap();
        f.call(1, INF);
        assert_eq!(
            f.local(Op::WaitMany, [watch.0, 1, 0, 0, 0, 0]),
            [7, watch.1 | (1 << 32), 0, 0]
        );
        f.retire(1);
        f.local(Op::WaitSetControl, [watch.0, 2, 7, 0, 0, watch.1]);
        f.empty(watch.0);
        f.recv(INF);
        f.retire(2);
        f.drain();
        f.err(0, Error::PeerGone);
        f.gone_once(watch);
        f.drain();
        assert!(f.take(0).is_none());
    })
}

#[test]
fn ipc_b3_transfer_preserves_writer_until_final_close_or_revoke() {
    for revoke in [false, true] {
        run(false, |f| {
            let (root, src) = offer(f);
            let recv = f.caps.derive_to(1, 0, f.b, root, R::RECEIVE).unwrap();
            let watch = f.watch(recv);
            if !revoke {
                f.caps.close(1, root).unwrap()
            }
            transfers(f, 1, &[(src, R::CALL)], 0);
            f.send(1, Op::CapGrant, f.c[0].raw(), MED, [ADDR, 0, 0, 0]);
            f.empty(watch.0);
            transfers(f, 0, &[], 1);
            f.recv(MED);
            let moved = f.ok(0)[2].try_into().unwrap();
            f.empty(watch.0);
            if revoke {
                f.caps.revoke(1, root, &mut Calls::default()).unwrap();
                assert_eq!(f.caps.inspect(0, moved), Err(Error::Stale));
                // The receiving handle is in the revoked subtree too.
                assert_eq!(
                    f.local(Op::WaitMany, [watch.0, 1, 0, 0, 0, 0]),
                    [7, watch.1 | (2 << 32), 0, 0]
                );
            } else {
                f.caps.close(0, moved).unwrap();
                f.gone_once(watch);
            }
        })
    }
}

#[test]
fn ipc_b3_death_before_and_after_grant_delivery() {
    for owner in [0, 1] {
        for delivered in [false, true] {
            run(false, |f| {
                let (_, source) = offer(f);
                transfers(f, 1, &[(source, R::CALL)], 0);
                f.send(1, Op::CapGrant, f.c[0].raw(), MED, [ADDR, 0, 0, 0]);
                let msg = delivered.then(|| {
                    transfers(f, 0, &[], 1);
                    f.recv(MED);
                    f.ok(0)
                });
                f.retire(owner);
                f.drain();
                if owner == 0 {
                    f.err(1, Error::PeerGone);
                    assert_eq!(f.caps.inspect(1, source).is_ok(), !delivered);
                } else if let Some(msg) = msg {
                    let moved = f.caps.inspect(0, msg[2].try_into().unwrap()).unwrap();
                    assert_eq!(moved.rights, R::CALL);
                    f.send(0, Op::IpcReply, msg[5], 0, [0; 4]);
                    f.err(0, Error::Stale);
                } else {
                    f.recv(0);
                    f.err(0, Error::Timeout);
                }
                f.drain();
                assert!(f.take(1).is_none());
                assert_eq!(f.b.used().queued, 0);
            })
        }
    }
}

#[test]
fn ipc_b3_first_terminal_cause_survives_server_exit() {
    run(false, |f| {
        f.call(1, INF);
        f.recv(INF);
        f.ok(0);
        f.caps.close(1, f.c[0]).unwrap();
        f.retire(0);
        f.drain();
        f.err(1, Error::Cancelled);
        f.drain();
        assert!(f.take(1).is_none());
    })
}

#[test]
fn ipc_b3_deadline_and_reuse_do_not_redirect_a_late_reply() {
    run(false, |f| {
        let (_, source) = offer(f);
        transfers(f, 1, &[(source, R::CALL)], 0);
        f.send(1, Op::CapGrant, f.c[0].raw(), MODE | 20, [ADDR, 0, 0, 0]);
        transfers(f, 0, &[], 1);
        f.recv(MED);
        let msg = f.ok(0);
        f.now = 20;
        f.drain();
        f.err(1, Error::Timeout);
        assert_eq!(f.caps.inspect(1, source), Err(Error::Stale));
        assert!(f.caps.inspect(0, msg[2].try_into().unwrap()).is_ok());
        f.call(1, INF);
        f.recv(INF);
        let retry = f.ok(0)[5];
        assert_ne!(msg[5], retry);
        f.send(0, Op::IpcReply, msg[5], 0, [9; 4]);
        f.err(0, Error::Stale);
        assert!(f.take(1).is_none());
        f.send(0, Op::IpcReply, retry, 0, [42; 4]);
        f.ok(0);
        f.retire(0);
        f.drain();
        assert_eq!(f.ok(1), [42, 42, 42, 42, 0, 0]);
        assert_eq!(f.b.used().queued, 0);
    })
}

#[test]
fn ipc_b3_surviving_registration_after_client_revoke() {
    run(false, |f| {
        let root = ipc::create(&mut f.caps, f.tasks.caller(f.ids[1]).unwrap()).unwrap();
        let recv = f.caps.derive_to(1, 0, f.b, root, R::RECEIVE).unwrap();
        let issuer = f
            .caps
            .derive(
                1,
                f.b,
                root,
                R::CALL | R::GRANT | R::DERIVE | R::REVOKE,
                None,
            )
            .unwrap();
        let src = f
            .caps
            .derive(1, f.b, issuer, R::CALL | R::GRANT, None)
            .unwrap();
        f.caps.close(1, root).unwrap();
        let watch = f.watch(recv);
        transfers(f, 1, &[(src, R::CALL)], 0);
        f.send(1, Op::CapGrant, f.c[0].raw(), MED, [ADDR, 0, 0, 0]);
        transfers(f, 0, &[], 1);
        f.recv(MED);
        let moved = f.ok(0)[2].try_into().unwrap();
        f.caps.revoke(1, issuer, &mut Calls::default()).unwrap();
        assert_eq!(f.caps.inspect(0, moved), Err(Error::Stale));
        f.empty(watch.0);
        f.caps.close(1, issuer).unwrap();
        f.gone_once(watch);
    })
}

#[test]
fn ipc_b3_server_thread_exit_keeps_sibling_receiver() {
    run(false, |f| {
        let original = f.ids[0];
        let worker = f
            .tasks
            .suspend_new(
                original,
                quartz_abi::task::ThreadLayout::worker(1).unwrap(),
                State::default(),
            )
            .unwrap();
        f.ids[0] = worker;
        f.tasks.start(original, worker).unwrap();
        f.call(1, INF);
        f.recv(INF);
        let token = f.ok(0)[5];
        f.tasks.park(original).unwrap();
        f.tasks.park(f.ids[2]).unwrap();
        assert_eq!(f.tasks.pick(1).unwrap().unwrap().thread, worker);
        f.tasks.finish(2, quartz_core::sched::Switch::Exit).unwrap();
        assert!(!f.tasks.exiting(worker, &mut f.caps).unwrap());
        f.tasks.reap(worker).unwrap();
        f.ids[0] = original;
        f.tasks.wake(original).unwrap();
        f.now = 2;
        f.drain();
        f.err(1, Error::PeerGone);
        f.send(0, Op::IpcReply, token, 0, [0; 4]);
        f.err(0, Error::Stale);
        f.call(1, INF);
        f.recv(INF);
        let id = f.ok(0)[5];
        f.send(0, Op::IpcReply, id, 0, [3; 4]);
        f.ok(0);
        assert_eq!(f.ok(1), [3, 3, 3, 3, 0, 0]);
    })
}

impl Rig<'_> {
    fn choose(&mut self, now: u64) -> usize {
        self.now = now;
        self.drain();
        while !ipc::prepare(&mut self.caps, &mut self.tasks, now).unwrap() {
            self.drain();
        }
        let d = self.tasks.pick(now).unwrap().unwrap();
        self.ids.iter().position(|id| *id == d.thread).unwrap()
    }
    fn stop_slice(&mut self, end: u64) {
        self.tasks
            .finish(end, quartz_core::sched::Switch::Expired)
            .unwrap();
        self.now = end
    }
    fn route(&mut self, from: usize, to: usize) -> (u64, u64) {
        let root = ipc::create(&mut self.caps, self.tasks.caller(self.ids[to]).unwrap()).unwrap();
        let c = self
            .caps
            .derive_to(to, from, self.b, root, R::CALL)
            .unwrap();
        let r = self
            .caps
            .derive(to, self.b, root, R::RECEIVE, None)
            .unwrap();
        self.caps.close(to, root).unwrap();
        (c.raw(), r.raw())
    }
}

#[test]
fn ipc_b4_inversion_bound_debit_and_timeout_reset() {
    setup(false, true, |f| {
        f.call(1, 8);
        f.recv(INF);
        f.ok(0);
        // Despite active display work the normal server runs next.
        assert_eq!(f.choose(1), 0);
        f.stop_slice(7);
        f.tasks.service(f.ids[0], 8).unwrap();
        assert_eq!(f.quota.slice(8), Ok(50));
        assert_eq!(f.choose(8), 1);
        f.err(1, Error::Timeout);
        f.stop_slice(11);
        // The requester spent seven on the service and three itself.
        assert_eq!(f.choose(11), 2);
        f.stop_slice(12);
    })
}

#[test]
fn ipc_b4_cycle_before_or_after_delivery() {
    for deliver in [false, true] {
        setup(false, true, |f| {
            let (back, _) = f.route(0, 1);
            f.call(1, INF);
            if deliver {
                f.recv(INF);
                f.ok(0);
            }
            f.send(0, Op::IpcCall, back, INF, [1; 4]);
            f.err(0, Error::Busy);
            assert_eq!(f.b.used().queued, 1);
        })
    }
}

#[test]
fn ipc_b4_transitive_exhaustion_reserve_is_not_lendable() {
    setup(false, true, |f| {
        let (next, recv) = f.route(0, 2);
        f.call(1, INF);
        f.recv(INF);
        let caller = f.ok(0)[5];
        f.send(0, Op::IpcCall, next, INF, [0; 4]);
        f.send(2, Op::IpcRecv, recv, INF, [0; 4]);
        let nested = f.ok(2)[5];
        assert_eq!(f.choose(1), 2);
        f.stop_slice(11);
        assert_eq!(f.choose(11), 2);
        f.stop_slice(12);
        f.send(2, Op::IpcCall, f.c[1].raw(), INF, [0; 4]);
        f.err(2, Error::Quota);
        f.send(2, Op::IpcReplyRecv, nested, INF, [3; 4]);
        assert_eq!(f.take(2), Some((MODE | Error::Quota as u64, [0; 6])));
        f.ok(0);
        assert_eq!(f.choose(12), 0);
        f.stop_slice(13);
        f.send(0, Op::IpcReply, caller, 0, [0; 4]);
        f.ok(1);
        f.ok(0);
        // Only the protected six-unit partition funded completion.
        assert_eq!(f.quota.slice(13), Ok(50));
        assert_eq!(f.quota.completion_slice(13), Ok(5));
        // Three inherited turns must still trigger the anti-starvation
        // slot, then display work beats the now unboosted server.
        assert_eq!(f.choose(13), 0);
        f.stop_slice(14);
        assert_eq!(f.choose(14), 2);
        f.stop_slice(15);
    })
}

#[test]
fn ipc_b4_exhaustion_at_commit_bounded_reserve_and_second_client() {
    setup(false, true, |f| {
        assert_eq!(f.choose(1), 1);
        f.stop_slice(11);
        f.call(1, INF);
        f.recv(INF);
        let old = f.ok(0)[5];
        assert_eq!(f.choose(11), 0);
        f.stop_slice(17);
        f.call(2, INF);
        assert_eq!(f.choose(17), 0);
        f.stop_slice(18);
        f.err(1, Error::Quota);
        f.send(0, Op::IpcReply, old, 0, [0; 4]);
        f.err(0, Error::Stale);
        f.recv(INF);
        let fresh = f.ok(0)[5];
        f.send(0, Op::IpcReply, fresh, 0, [0; 4]);
        f.ok(0);
        f.ok(2);
        // The second caller now boosts the pending receive. This was
        // the third priority turn, so verify the fairness slot as well.
        assert_eq!(f.choose(18), 0);
        f.stop_slice(19);
        assert_eq!(f.choose(100), 1);
        f.stop_slice(110);
        f.call(1, INF);
        f.recv(INF);
        f.ok(0);
        assert_eq!(f.choose(110), 0);
        f.stop_slice(111);
        assert_eq!(f.take(1), None);
    })
}

#[test]
fn ipc_b4_sole_receiver_runs_before_display_while_call_pending() {
    setup(false, true, |f| {
        f.call(1, INF);
        assert_eq!(f.choose(1), 0);
        f.stop_slice(2);
        f.recv(INF);
        let id = f.ok(0)[5];
        f.send(0, Op::IpcReply, id, 0, [0; 4]);
        f.ok(0);
        f.ok(1);
        assert_eq!(f.quota.slice(2), Ok(50));
    })
}

#[test]
fn ipc_b4_closing_one_of_two_receivers_exposes_pending_cycle() {
    setup(false, true, |f| {
        let extra = f.caps.derive_to(0, 2, f.b, f.root, R::RECEIVE).unwrap();
        let (back, _) = f.route(0, 1);
        f.call(1, INF);
        f.send(0, Op::IpcCall, back, INF, [0; 4]);
        assert_eq!(f.take(0), None);
        f.caps.close(2, extra).unwrap();
        assert_eq!(f.choose(1), 0);
        f.stop_slice(2);
        f.err(0, Error::Busy);
        f.recv(INF);
        let token = f.ok(0)[5];
        f.send(0, Op::IpcReply, token, 0, [0; 4]);
        f.ok(0);
        f.ok(1);
    })
}

#[test]
fn ipc_b4_ordinary_sender_cannot_fund_privileged_priority() {
    setup(false, true, |f| {
        assert_eq!(f.choose(1), 1);
        f.stop_slice(11);
        let (call, recv) = f.route(0, 1);
        f.send(0, Op::IpcCall, call, INF, [0; 4]);
        f.send(1, Op::IpcRecv, recv, INF, [0; 4]);
        f.ok(1);
        assert_eq!(f.choose(11), 2);
        f.stop_slice(12);
    })
}

#[test]
fn ipc_b4_normal_depletion_preserves_completion_time_and_charges_reply() {
    setup(false, true, |f| {
        f.call(1, INF);
        f.recv(INF);
        let token = f.ok(0)[5];
        assert!(!f.quota.account(0, 50).unwrap());
        assert_eq!(f.quota.slice(50), Ok(0));
        assert_eq!(f.choose(50), 0);
        f.stop_slice(60);
        f.send(0, Op::IpcReply, token, 0, [0; 4]);
        f.ok(0);
        f.ok(1);
        f.tasks.service(f.ids[0], 62).unwrap();
        f.call(1, INF);
        f.recv(INF);
        f.ok(0);
        assert_eq!(f.choose(62), 0);
        assert_eq!(f.take(1), None);
        f.stop_slice(66);
        assert_eq!(f.choose(66), 2);
        f.err(1, Error::Quota);
        f.stop_slice(67);
    })
}

#[test]
fn ipc_b4_reserve_bound_to_leaf_and_no_replay() {
    setup(false, true, |f| {
        f.call(1, INF);
        f.recv(INF);
        let first = f.ok(0)[5];
        f.call(2, INF);
        f.recv(INF);
        let second = f.ok(0)[5];
        assert_eq!(f.choose(1), 0);
        f.stop_slice(11);
        f.send(0, Op::IpcReply, second, 0, [0; 4]);
        f.err(0, Error::Quota);
        assert!(f.take(2).is_none());
        f.send(0, Op::IpcReply, first, 0, [0; 4]);
        f.ok(0);
        f.ok(1);
        assert_eq!(f.choose(11), 0);
        f.stop_slice(12);
        f.send(0, Op::IpcReply, second, 0, [0; 4]);
        f.ok(0);
        f.ok(2);
    })
}
#[test]
fn ipc_b4_normal_donor_stays_normal_through_input_intermediary() {
    setup(false, true, |f| {
        let (a, b) = f.route(0, 1);
        let (c, d) = f.route(1, 2);
        f.send(0, Op::IpcCall, a, INF, [0; 4]);
        f.send(1, Op::IpcRecv, b, INF, [0; 4]);
        f.ok(1);
        f.send(1, Op::IpcCall, c, INF, [0; 4]);
        f.send(2, Op::IpcRecv, d, INF, [0; 4]);
        f.ok(2);
        assert_eq!(f.choose(1), 2);
        f.stop_slice(3);
        assert_eq!(f.quota.slice(3), Ok(48));
    })
}

#[test]
fn ipc_b4_one_pending_call_becomes_self_cycle() {
    setup(false, true, |f| {
        let extra = f.caps.derive_to(0, 2, f.b, f.root, R::RECEIVE).unwrap();
        f.send(0, Op::IpcCall, f.root.raw(), INF, [0; 4]);
        assert!(f.take(0).is_none());
        f.caps.close(2, extra).unwrap();
        assert!(!ipc::prepare(&mut f.caps, &mut f.tasks, 1).unwrap());
        f.drain();
        f.err(0, Error::Busy);
    })
}
#[test]
fn ipc_b4_only_delivered_edges_may_propagate_to_nested_waits() {
    for delivered in [false, true] {
        setup(false, true, |f| {
            let (h, r) = f.route(0, 2);
            f.call(1, INF);
            if delivered {
                f.recv(INF);
                f.ok(0);
            }
            f.send(0, Op::IpcCall, h, INF, [0; 4]);
            if !delivered {
                f.send(2, Op::IpcRecv, r, INF, [0; 4]);
                f.ok(2);
            }
            assert_eq!(f.choose(1), 2);
            f.stop_slice(4);
            // Only acceptance of the outer request can route its budget onward.
            assert_eq!(f.quota.slice(4), Ok(if delivered { 50 } else { 47 }));
        })
    }
}
#[test]
fn ipc_b4_empty_reserve_cannot_commit_a_second_reply() {
    setup(false, true, |f| {
        f.call(1, INF);
        f.recv(INF);
        let first = f.ok(0)[5];
        assert_eq!(f.choose(1), 0);
        f.stop_slice(11);
        assert_eq!(f.choose(11), 0);
        f.stop_slice(17);
        // End the first exhausted call and begin a separate one.
        assert!(!ipc::prepare(&mut f.caps, &mut f.tasks, 17).unwrap());
        f.drain();
        f.err(1, Error::Quota);
        f.call(2, INF);
        f.recv(INF);
        let next = f.ok(0)[5];
        assert_ne!(first, next);
        assert_eq!(f.choose(17), 0);
        f.stop_slice(35);
        f.send(0, Op::IpcReply, next, 0, [1; 4]);
        f.err(0, Error::Quota);
        f.drain();
        f.err(2, Error::Quota);
    })
}

#[test]
fn ipc_b4_deferred_wake_keeps_match_cutoff_and_advances_payer_clock() {
    run(false, |f| {
        f.call(1, INF);
        f.recv(INF);
        let token = f.ok(0)[5];
        f.call(2, 10);
        assert_eq!(f.choose(1), 0);
        f.stop_slice(10);
        // Caller 2 expires at the cutoff. Charging its wake advances the
        // quota shared with caller 1, while this reply still matches at 10.
        let n = Cell::new(0);
        ipc::drain(&mut f.caps, &mut f.tasks, || {
            let i = n.get();
            n.set(i + 1);
            if i < 2 { 10 } else { 13 }
        })
        .unwrap();
        f.err(2, Error::Timeout);
        f.send(0, Op::IpcReply, token, 0, [5; 4]);
        f.ok(0);
        assert_eq!(f.ok(1), [5, 5, 5, 5, 0, 0]);
        assert_eq!(f.quota.slice(13), Ok(38));
    })
}

#[test]
fn ipc_b5_equivalent_selection_and_boundary_fallback() {
    for fast in [false, true] {
        for stop in 0..=5 {
            setup(false, true, |f| {
                f.tasks.park(f.ids[2]).unwrap();
                f.recv(INF);
                f.call(1, 10);
                let token = f.ok(0)[5];
                match stop {
                    1 => f.tasks.wake(f.ids[2]).unwrap(),
                    2 => {
                        f.caps.revoke(0, f.root, &mut Calls::default()).unwrap();
                    }
                    3 => f.caps.close(1, f.c[0]).unwrap(),
                    4 => f.now = 10,
                    5 => {
                        f.quota.account(0, 50).unwrap();
                        f.now = 50;
                    }
                    _ => {}
                }
                f.drain();
                assert!(ipc::prepare(&mut f.caps, &mut f.tasks, f.now).unwrap());
                let d = f.tasks.select(f.now, fast).unwrap().unwrap();
                assert_eq!(d.direct, fast && stop == 0);
                assert_eq!(d.thread, f.ids[if stop >= 2 { 1 } else { 0 }]);
                f.stop_slice(f.now + 1);
                if stop >= 2 {
                    f.err(
                        1,
                        if stop >= 4 {
                            Error::Timeout
                        } else {
                            Error::Cancelled
                        },
                    );
                    f.send(0, Op::IpcReply, token, 0, [1; 4]);
                    f.err(0, Error::Stale);
                } else {
                    f.send(0, Op::IpcReplyRecv, token, INF, [33; 4]);
                    assert_eq!(f.ok(1), [33, 33, 33, 33, 0, 0]);
                    assert!(ipc::prepare(&mut f.caps, &mut f.tasks, f.now).unwrap());
                    let d = f.tasks.select(f.now, fast).unwrap().unwrap();
                    assert_eq!(d.thread, f.ids[1]);
                    assert_eq!(d.direct, fast && stop == 0);
                    f.stop_slice(f.now + 1);
                }
            })
        }
    }
}
#[test]
fn ipc_b5_higher_priority_and_empty_credit_preempt_hint() {
    for fast in [false, true] {
        setup(false, true, |f| {
            f.recv(INF);
            f.call(2, INF);
            assert!(ipc::prepare(&mut f.caps, &mut f.tasks, 1).unwrap());
            let d = f.tasks.select(1, fast).unwrap().unwrap();
            assert!(!d.direct);
            assert_eq!(d.thread, f.ids[1]);
            f.stop_slice(11);
        });
        setup(false, true, |f| {
            f.tasks.park(f.ids[2]).unwrap();
            assert_eq!(f.choose(1), 1);
            f.stop_slice(11);
            f.recv(INF);
            f.call(1, INF);
            assert!(ipc::prepare(&mut f.caps, &mut f.tasks, 11).unwrap());
            let d = f.tasks.select(11, fast).unwrap().unwrap();
            assert!(!d.direct);
            assert_eq!(d.ns, 6);
            f.stop_slice(12);
        });
    }
}

// The combined prototype runs both real event operations under a single
// exclusive borrow. No new syscall or public wait contract is implied.
#[test]
fn ipc_b5_empty_ring_signal_wait_interleavings() {
    for combined in [false, true] {
        for position in 0..=2 {
            if combined && position == 1 {
                continue;
            }
            run(false, |f| {
                let request = f.local(Op::EventCreate, [0; 6])[0];
                let response = f.local(Op::EventCreate, [0; 6])[0];
                let publish = |f: &mut Rig<'_>| {
                    f.local(Op::EventSignal, [response, 1, 0, 0, 0, 0]);
                };
                if position == 0 {
                    publish(f);
                }
                let transition = |f: &mut Rig<'_>| {
                    f.local(Op::EventSignal, [request, 1, 0, 0, 0, 0]);
                    if position == 1 {
                        publish(f);
                    }
                    events::request(
                        &mut f.caps,
                        f.tasks.caller(f.ids[0]).unwrap(),
                        f.ids[0],
                        Op::EventWait as u64,
                        [response, 1, 100, 0, 0, 0],
                        1,
                    )
                    .unwrap()
                    .unwrap()
                };
                let result = transition(f);
                if position == 2 {
                    assert_eq!(result, None);
                    publish(f);
                    assert_eq!(
                        events::pop(&mut f.caps, 2),
                        Some((f.ids[0], Ok([1, 0, 0, 0])))
                    );
                } else {
                    assert_eq!(result, Some([1, 0, 0, 0]));
                }
                assert!(events::pop(&mut f.caps, 3).is_none());
                assert_eq!(
                    f.local(Op::EventWait, [request, 1, 0, 0, 0, 0]),
                    [1, 0, 0, 0]
                );
            })
        }
    }
}

#[test]
fn ipc_b5_same_cross_interrupted_and_nested_differential() {
    use std::time::Instant;
    for mode in ["same", "cross", "interrupted", "nested"] {
        let mut reference = None;
        for fast in [false, true, true, false] {
            run(false, |f| {
                let mut trace = Vec::new();
                let mut samples = Vec::new();
                let mut last = 1;
                let mut changes = 0;
                let mut switches = 0;
                let mut shortcuts = 0;
                let mut turns = 0;
                let mut select = |f: &mut Rig<'_>, expected: usize| {
                    f.drain();
                    assert!(ipc::prepare(&mut f.caps, &mut f.tasks, f.now).unwrap());
                    let d = f.tasks.select(f.now, fast).unwrap().unwrap();
                    assert_eq!(d.thread, f.ids[expected]);
                    turns += 1;
                    shortcuts += usize::from(d.direct);
                    switches += usize::from(expected != last);
                    changes += usize::from(mode != "same" && expected != last);
                    last = expected;
                    f.stop_slice(f.now + 1);
                    trace.push((expected, d.ns, f.quota.slice(f.now).unwrap()));
                };
                let nested = mode == "nested";
                let same = mode == "same";
                let (next, recv) = f.route(0, 2);
                let original = f.ids[1];
                if !nested {
                    f.tasks.park(f.ids[2]).unwrap();
                }
                if same {
                    f.tasks.park(original).unwrap();
                    let worker = f
                        .tasks
                        .suspend_new(
                            f.ids[0],
                            quartz_abi::task::ThreadLayout::worker(1).unwrap(),
                            State::default(),
                        )
                        .unwrap();
                    f.tasks.start(f.ids[0], worker).unwrap();
                    f.ids[1] = worker;
                }
                for i in 0..72 {
                    f.now = (i + 1) * 100;
                    if nested {
                        f.send(2, Op::IpcRecv, recv, INF, [0; 4]);
                    }
                    f.recv(INF);
                    let start = Instant::now();
                    f.send(
                        1,
                        Op::IpcCall,
                        if same { f.root.raw() } else { f.c[0].raw() },
                        INF,
                        [i; 4],
                    );
                    select(f, 0);
                    let msg = f.ok(0);
                    assert_eq!(msg[..4], [i; 4]);
                    assert_eq!(msg[4], if same { 0 } else { 41 });
                    if mode == "interrupted" {
                        select(f, 0);
                    }
                    if nested {
                        f.send(0, Op::IpcCall, next, INF, [i; 4]);
                        select(f, 2);
                        let child = f.ok(2)[5];
                        f.send(2, Op::IpcReply, child, 0, [i; 4]);
                        f.ok(2);
                        f.tasks.park(f.ids[2]).unwrap();
                        select(f, 0);
                        f.ok(0);
                        f.tasks.wake(f.ids[2]).unwrap();
                    }
                    f.send(0, Op::IpcReply, msg[5], 0, [i + 1; 4]);
                    f.ok(0);
                    f.tasks.park(f.ids[0]).unwrap();
                    if nested {
                        f.tasks.park(f.ids[2]).unwrap();
                    }
                    select(f, 1);
                    assert_eq!(f.ok(1), [i + 1, i + 1, i + 1, i + 1, 0, 0]);
                    if i >= 8 {
                        samples.push(start.elapsed().as_nanos());
                    }
                    f.tasks.wake(f.ids[0]).unwrap();
                    if nested {
                        f.tasks.wake(f.ids[2]).unwrap();
                    }
                }
                assert_eq!(shortcuts != 0, fast);
                assert_eq!(&trace, reference.get_or_insert_with(|| trace.clone()));
                samples.sort_unstable();
                // Hypothetical advertised IBPB. Candidate retains every
                // entry and elides exits only within a trusted domain.
                println!(
                    "{mode} fast={fast} p50={} p95={} p99={} switches={switches} domains={changes} direct={shortcuts} reference_barriers={} candidate_barriers={}",
                    samples[31],
                    samples[60],
                    samples[63],
                    turns * 2,
                    turns + changes
                );
                if same {
                    f.ids[1] = original;
                }
            })
        }
    }
}

#[test]
fn ipc_b5_reply_commit_wins_at_every_handoff_boundary() {
    for fast in [false, true] {
        for boundary in 0..4 {
            setup(false, true, |f| {
                f.tasks.park(f.ids[1]).unwrap();
                f.recv(INF);
                f.call(2, INF);
                assert_eq!(f.choose(1), 0);
                let token = f.ok(0)[5];
                f.stop_slice(2);
                f.send(0, Op::IpcReplyRecv, token, INF, [4; 4]);
                match boundary {
                    0 => f.caps.close(0, f.r).unwrap(),
                    1 => {
                        f.caps.revoke(0, f.root, &mut Calls::default()).unwrap();
                    }
                    2 => f.tasks.wake(f.ids[1]).unwrap(),
                    _ => {
                        f.tasks.deferred(f.ids[2], 2, 19).unwrap();
                        f.now = 19;
                    }
                }
                f.drain();
                assert!(ipc::prepare(&mut f.caps, &mut f.tasks, f.now).unwrap());
                let choice = f.tasks.select(f.now, fast).unwrap();
                if boundary == 3 {
                    assert!(choice.is_none());
                } else {
                    let d = choice.unwrap();
                    assert!(!d.direct);
                    assert_eq!(d.thread, f.ids[if boundary == 2 { 1 } else { 2 }]);
                    f.stop_slice(f.now + 1);
                }
                assert_eq!(f.ok(2), [4, 4, 4, 4, 0, 0]);
                if boundary < 2 {
                    assert_eq!(f.take(0), Some((MODE | Error::Cancelled as u64, [0; 6])));
                }
                f.drain();
                assert!(f.take(2).is_none());
            })
        }
    }
}

#[test]
fn ipc_b5_empty_ring_transition_cost() {
    // Host-only prototype, one exclusive borrow per simulated entry.
    #[inline(never)]
    fn entry(f: &mut Rig<'_>, signal: Option<u64>, wait: Option<u64>) {
        if let Some(request) = signal {
            f.local(Op::EventSignal, [request, 1, 0, 0, 0, 0]);
        }
        if let Some(response) = wait {
            assert_eq!(
                events::request(
                    &mut f.caps,
                    f.tasks.caller(f.ids[0]).unwrap(),
                    f.ids[0],
                    Op::EventWait as u64,
                    [response, 1, 100, 0, 0, 0],
                    1
                )
                .unwrap()
                .unwrap(),
                None
            );
        }
    }
    for combined in [false, true, true, false] {
        run(false, |f| {
            let request = f.local(Op::EventCreate, [0; 6])[0];
            let response = f.local(Op::EventCreate, [0; 6])[0];
            let mut samples = [0; 64];
            let peer = f
                .tasks
                .suspend_new(
                    f.ids[0],
                    quartz_abi::task::ThreadLayout::worker(1).unwrap(),
                    State::default(),
                )
                .unwrap();
            f.tasks.start(f.ids[0], peer).unwrap();
            for i in 0..72 {
                let start = std::time::Instant::now();
                if combined {
                    entry(f, Some(request), Some(response));
                } else {
                    entry(f, Some(request), None);
                    entry(f, None, Some(response));
                }
                if i >= 8 {
                    samples[i - 8] = start.elapsed().as_nanos();
                }
                let client = std::mem::replace(&mut f.ids[0], peer);
                assert_eq!(
                    f.local(Op::EventWait, [request, 1, 0, 0, 0, 0]),
                    [1, 0, 0, 0]
                );
                f.local(Op::EventSignal, [response, 1, 0, 0, 0, 0]);
                f.ids[0] = client;
                assert_eq!(
                    events::pop(&mut f.caps, 2),
                    Some((f.ids[0], Ok([1, 0, 0, 0])))
                );
                assert!(events::pop(&mut f.caps, 3).is_none());
            }
            samples.sort_unstable();
            println!(
                "empty transition combined={combined} host ns p50={} p95={} p99={}",
                samples[31], samples[60], samples[63]
            );
        });
    }
}

const WORD: u64 = quartz_abi::task::MAP_START;
fn futex(
    f: &mut Rig<'_>,
    i: usize,
    op: Op,
    args: [u64; 6],
    now: u64,
) -> Result<Option<[u64; 4]>, Error> {
    let id = f.ids[i];
    let caller = f.tasks.caller(id).unwrap();
    f.caps.store_mut().vm.platform().current.set(caller.space());
    events::request(&mut f.caps, caller, id, op as u64, args, now).expect("futex selector")
}
fn shared_words(f: &mut Rig<'_>) -> [MapGrant; 3] {
    let vm = &mut f.caps.store_mut().vm;
    let obj = vm.create(f.b, R::MANAGE, 8192).unwrap();
    let grants = std::array::from_fn(|i| {
        let g = MapGrant::new(
            Space(3 + i as u64),
            R::MAP,
            obj,
            R::READ | R::WRITE | R::MAP,
        )
        .unwrap();
        vm.map(
            g,
            WORD + i as u64 * 8192,
            if i == 0 { 0 } else { 4096 },
            if i == 0 { 8192 } else { 4096 },
            if i == 2 {
                Access::Read
            } else {
                Access::ReadWrite
            },
        )
        .unwrap();
        g
    });
    // Keep the re-map authority alive independently of pinned translations.
    f.caps
        .grant(0, f.b, obj, R::READ | R::WRITE | R::MAP)
        .unwrap();
    f.caps.store_mut().vm.close(obj).unwrap();
    grants
}
#[test]
fn ipc_c1_alias_offset_compare_and_exact_wake() {
    run(false, |f| {
        shared_words(f);
        let a = WORD + 4096 + 4;
        let b = WORD + 8192 + 4;
        let c = WORD + 16384 + 4;
        assert_eq!(
            futex(f, 0, Op::FutexWait, [a, 1, INF, 0, 0, 0], 1),
            Err(Error::NotReady)
        );
        assert_eq!(
            futex(f, 0, Op::FutexWait, [a, 0, INF, 0, 0, 0], 1),
            Ok(None)
        );
        assert_eq!(
            futex(f, 2, Op::FutexWait, [c, 0, INF, 0, 0, 0], 1),
            Ok(None)
        );
        assert_eq!(
            futex(f, 2, Op::FutexWake, [c, 1, 0, 0, 0, 0], 2),
            Err(Error::Denied)
        );
        assert_eq!(
            futex(f, 1, Op::FutexWake, [b - 4, 1, 0, 0, 0, 0], 2),
            Ok(Some([0; 4]))
        );
        for n in [0, 2] {
            assert_eq!(
                futex(f, 1, Op::FutexWake, [b, 1, 0, 0, 0, 0], 2),
                Ok(Some([1, 0, 0, 0]))
            );
            assert_eq!(events::pop(&mut f.caps, 2), Some((f.ids[n], Ok([0; 4]))));
            assert_eq!(events::pop(&mut f.caps, 2), None);
        }
        assert_eq!(
            futex(f, 1, Op::FutexWake, [b, 1, 0, 0, 0, 0], 2),
            Ok(Some([0; 4]))
        );
    });
}
#[test]
fn ipc_c1_unmap_remap_deadline_teardown() {
    run(false, |f| {
        let [g, ..] = shared_words(f);
        let a = WORD + 4096;
        let b = WORD + 8192;
        let wait = [a, 0, 8, 0, 0, 0];
        let wake = [b, 1, 0, 0, 0, 0];
        assert_eq!(futex(f, 0, Op::FutexWait, wait, 1), Ok(None));
        f.caps.store_mut().vm.unmap(g, WORD, 8192).unwrap();
        f.caps
            .store_mut()
            .vm
            .map(g, WORD, 0, 8192, Access::ReadWrite)
            .unwrap();
        assert_eq!(futex(f, 1, Op::FutexWake, wake, 2), Ok(Some([0; 4])));
        assert_eq!(
            events::pop(&mut f.caps, 2),
            Some((f.ids[0], Err(Error::Cancelled)))
        );
        assert_eq!(futex(f, 0, Op::FutexWait, wait, 2), Ok(None));
        assert_eq!(events::next(&mut f.caps), Some(8));
        assert_eq!(futex(f, 1, Op::FutexWake, wake, 8), Ok(Some([0; 4])));
        assert_eq!(
            events::pop(&mut f.caps, 8),
            Some((f.ids[0], Err(Error::Timeout)))
        );
        assert_eq!(futex(f, 0, Op::FutexWait, wait, 8), Err(Error::Timeout));
        assert_eq!(futex(f, 0, Op::FutexWait, [a, 0, 11, 0, 0, 0], 9), Ok(None));
        events::retire(&mut f.caps, 0);
        assert_eq!(events::next(&mut f.caps), None);
        assert_eq!(futex(f, 1, Op::FutexWake, wake, 10), Ok(Some([0; 4])));
    });
}
#[test]
fn ipc_c1_bad_words_flags_owner() {
    run(false, |f| {
        shared_words(f);
        for op in [Op::FutexWait, Op::FutexWake] {
            for args in [
                [WORD + 1, 1, 0, 0, 0, 0],
                [u64::MAX - 3, 1, 0, 0, 0, 0],
                [WORD, 1 << 32, 0, 0, 0, 0],
                [WORD, 1, 0, 1, 0, 0],
                [WORD, 1, 0, 0, 7, 0],
                [WORD, 1, 0, 0, 0, 7],
            ] {
                assert_eq!(futex(f, 0, op, args, 1), Err(Error::Invalid));
            }
        }
        assert_eq!(
            futex(f, 0, Op::FutexWake, [WORD, 0, 0, 0, 0, 0], 1),
            Err(Error::Invalid)
        );
        assert_eq!(
            futex(f, 2, Op::FutexWake, [WORD + 16384, 0, 0, 0, 0, 0], 1),
            Err(Error::Invalid)
        );
        assert_eq!(events::pop(&mut f.caps, 2), None);
    });
}

#[test]
fn ipc_c1_wake_before_unmap_commits_once_and_isolates_unrelated_objects() {
    run(false, |f| {
        let [g, ..] = shared_words(f);
        let other = WORD + 12288;
        let vm = &mut f.caps.store_mut().vm;
        let obj = vm.create(f.b, R::MANAGE, 8192).unwrap();
        let grant = MapGrant::new(Space(4), R::MAP, obj, R::READ | R::WRITE | R::MAP).unwrap();
        vm.map(grant, other, 4096, 4096, Access::ReadWrite).unwrap();
        vm.close(obj).unwrap();
        let a = WORD + 4096;
        let b = WORD + 8192;
        let frame = f.host().leaves[&(Space(3), Page::from_address(a).unwrap())].frame;
        let value = 0xabcd0001u32;
        f.host().bytes.borrow_mut().get_mut(&frame).unwrap()[..4]
            .copy_from_slice(&value.to_le_bytes());
        assert_eq!(
            futex(f, 0, Op::FutexWait, [a, 0, 8, 0, 0, 0], 1),
            Err(Error::NotReady)
        );
        assert_eq!(
            futex(f, 0, Op::FutexWait, [a, value.into(), 8, 0, 0, 0], 1),
            Ok(None)
        );
        assert_eq!(
            futex(f, 1, Op::FutexWake, [other, 1, 0, 0, 0, 0], 2),
            Ok(Some([0; 4]))
        );
        assert_eq!(
            futex(f, 1, Op::FutexWake, [b, 1, 0, 0, 0, 0], 2),
            Ok(Some([1, 0, 0, 0]))
        );
        assert_eq!(
            futex(f, 1, Op::FutexWake, [b, 1, 0, 0, 0, 0], 2),
            Ok(Some([0; 4]))
        );
        f.caps.store_mut().vm.unmap(g, WORD, 8192).unwrap();
        assert_eq!(events::pop(&mut f.caps, 9), Some((f.ids[0], Ok([0; 4]))));
        assert_eq!(events::pop(&mut f.caps, 9), None);
    });
}

/// Two ring clients and a synthetic interrupt share one server wait.
/// Both ring batches must be observable even if the IRQ wins the first poll.
#[test]
fn ipc_c2_multiplex_doorbells_and_irq() {
    run(false, |f| {
        let set = f.local(Op::WaitSetCreate, [0; 6])[0];
        let mut sources = [(0, 0); 3];
        for (i, row) in sources.iter_mut().enumerate() {
            let event = f.local(Op::EventCreate, [0; 6])[0];
            let generation = f.local(Op::WaitSetControl, [set, 1, i as u64 + 1, event, 1, 0])[0];
            *row = (event, generation);
        }
        for index in [2, 0, 0, 1, 2] {
            f.local(Op::EventSignal, [sources[index].0, 1, 0, 0, 0, 0]);
        }
        let mut seen = [false; 3];
        for count in [2, 1] {
            let out = f.local(Op::WaitMany, [set, 2, 50, 0, 0, 0]);
            for pair in out.as_chunks::<2>().0.iter().take(count) {
                let i = pair[0] as usize - 1;
                let (event, generation) = sources[i];
                assert!(!std::mem::replace(&mut seen[i], true));
                assert_eq!(pair[1], generation | (1 << 32));
                assert_eq!(f.local(Op::EventWait, [event, 1, 0, 0, 0, 0])[0], 1);
                f.local(Op::WaitSetControl, [set, 2, pair[0], 0, 0, generation]);
            }
        }
        assert_eq!(seen, [true; 3]);
        f.empty(set);
    });
}

#[test]
fn ipc_c3_revocation_reaches_transfers_aliases_and_waits() {
    use quartz_core::cap::References;
    for parked in [false, true] {
        run(false, |f| {
            let b = f.b;
            let r = R::READ | R::MAP;
            let x = r | R::GRANT;
            let obj = f.caps.store_mut().vm.create(b, R::MANAGE, 4096).unwrap();
            let root = f.caps.grant(1, b, obj, x | R::REVOKE | R::DERIVE).unwrap();
            f.caps.store_mut().release(obj);
            let branch = f
                .caps
                .derive(1, b, root, x | R::REVOKE | R::DERIVE, None)
                .unwrap();
            let a = f.caps.derive(1, b, branch, x, None).unwrap();
            let sibling = f.caps.derive(1, b, root, x, None).unwrap();
            let space = f.caps.store_mut().space.insert(b, Space(3)).unwrap();
            let map = f.caps.grant(0, b, space, R::MAP).unwrap();
            f.caps.store_mut().release(space);
            transfers(f, 1, &[(a, x), (sibling, r)], 0);
            f.send(1, Op::CapGrant, f.c[0].raw(), MED, [ADDR, 0, 0, 0]);
            transfers(f, 0, &[], 2);
            f.recv(MED);
            let [_, _, first, other, _, token] = f.ok(0);
            f.host().message(Space(3), b"", 0);
            f.send(0, Op::IpcReply, token, MODE, [ADDR, 0, 0, 0]);
            f.ok(0);
            f.ok(1);
            let access = |f: &mut Rig<'_>, op: Op, h, addr, mode| {
                f.host().current.set(Space(3));
                Calls::default()
                    .local(
                        &mut f.caps,
                        f.tasks.caller(f.ids[0]).unwrap(),
                        op as u64,
                        [map.raw(), h, addr, 0, 4096, mode],
                    )
                    .status
            };
            assert_eq!(access(f, Op::VmMap, first, WORD, 3), Error::Denied as u64);
            let base = b.used().tables;
            assert_eq!(access(f, Op::VmMap, other, WORD + 4096, 1), 0);
            let single = b.used().tables;
            assert!(single > base);
            assert_eq!(access(f, Op::VmMap, first, WORD, 1), 0);
            assert!(b.used().tables > single);
            if parked {
                assert_eq!(
                    futex(f, 0, Op::FutexWait, [WORD, 0, INF, 0, 0, 0], 1),
                    Ok(None)
                );
            } else {
                let (tx, _) = f.route(0, 2);
                transfers(f, 0, &[(first.try_into().unwrap(), r)], 0);
                f.send(0, Op::CapGrant, tx, MED, [ADDR, 0, 0, 0]);
                assert_eq!(f.take(0), None);
            }
            f.host().current.set(Space(4));
            f.caps.revoke(1, branch, &mut Calls::default()).unwrap();
            assert!(f.host().fenced);
            assert!(
                !f.host()
                    .leaves
                    .contains_key(&(Space(3), Page::from_address(WORD).unwrap()))
            );
            assert_eq!(b.used().tables, single);
            if parked {
                assert_eq!(
                    events::pop(&mut f.caps, 2),
                    Some((f.ids[0], Err(Error::Cancelled)))
                );
            } else {
                f.drain();
                f.err(0, Error::Cancelled);
            }
            assert_eq!(access(f, Op::VmMap, first, WORD, 1), Error::Stale as u64);
            assert_eq!(
                futex(f, 0, Op::FutexWait, [WORD, 0, 0, 0, 0, 0], 2),
                Err(Error::Invalid)
            );
            assert_eq!(
                futex(f, 0, Op::FutexWait, [WORD + 4096, 0, 0, 0, 0, 0], 2),
                Err(Error::Timeout)
            );
            assert_eq!(access(f, Op::VmUnmap, other, WORD + 4096, 0), 0);
            assert_eq!(b.used().tables, base);
        });
    }
}

#[test]
fn ipc_c6_shared_mapping_consumes_only_caller_capacity() {
    use quartz_core::cap::References;
    run(false, |f| {
        let obj = f
            .caps
            .store_mut()
            .vm
            .create(f.sponsor, R::MANAGE, 4096)
            .unwrap();
        let space = f.caps.store_mut().space.insert(f.b, Space(3)).unwrap();
        let map = f.caps.grant(0, f.b, space, R::MAP).unwrap();
        let view = f.caps.grant(0, f.b, obj, R::READ | R::MAP).unwrap();
        f.caps.store_mut().release(space);
        f.caps.store_mut().release(obj);
        f.host().current.set(Space(3));
        let call = |f: &mut Rig<'_>, op: Op, access| {
            Calls::default()
                .local(
                    &mut f.caps,
                    f.tasks.caller(f.ids[0]).unwrap(),
                    op as u64,
                    [map.raw(), view.raw(), WORD, 0, 4096, access],
                )
                .status
        };
        let before = f.sponsor.used();
        let own = f.b.used();
        let pressure =
            f.b.charge(Cost {
                tables: f.b.available().tables,
                ..Cost::default()
            })
            .unwrap();
        assert_eq!(call(f, Op::VmMap, 1), Error::Quota as u64);
        assert_eq!(f.sponsor.used(), before);
        drop(pressure);
        assert_eq!(call(f, Op::VmMap, 1), 0);
        assert!(f.b.used().tables > own.tables);
        assert_eq!(f.sponsor.used(), before);
        assert_eq!(call(f, Op::VmUnmap, 0), 0);
        assert_eq!(f.b.used(), own);
        assert_eq!(f.sponsor.used(), before);
    })
}

#[cfg(feature = "lab")]
#[test]
fn ipc_c5_live_kind_audit_is_owner_local() {
    use quartz_abi::Kind;
    run(false, |f| {
        assert!(f.caps.holds_kind(0, Kind::Endpoint));
        assert!(!f.caps.holds_kind(0, Kind::Device));
        let view = f.caps.store_mut().space.insert(f.b, Space(3)).unwrap();
        let id = f.caps.grant(0, f.b, view, R::MAP).unwrap();
        f.caps.store_mut().space.close(view).unwrap();
        assert!(f.caps.holds_kind(0, Kind::AddressSpace));
        assert!(!f.caps.holds_kind(1, Kind::AddressSpace));
        f.caps.close(0, id).unwrap();
        assert!(!f.caps.holds_kind(0, Kind::AddressSpace));
    })
}
