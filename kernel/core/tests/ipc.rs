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
    current: Cell<Space>,
    fail: Cell<Option<Space>>,
    fail_copy: bool,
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
        let off = (a - ADDR) as usize;
        match b {
            Buffer::FromUser(out) => {
                self.reads.push((s, a, out.len()));
                out.copy_from_slice(&self.page(s)[off..off + out.len()]);
            }
            Buffer::ToUser(data) => {
                if self.fail_copy {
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
    b: &'a Budget<'a>,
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
        self.host().current.set(Space(i as u64 + 3));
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
    let q = CpuQuota::new(100, 100).unwrap();
    {
        let mut tasks = Registry::<State, 8>::default();
        let ids = std::array::from_fn(|_| tasks.admit(&b, &q, State::default()).unwrap());
        let mut vm = Vm::new(
            &pool,
            Host {
                current: Cell::new(LAB),
                fail: Cell::new(None),
                fail_copy: false,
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
            b: &b,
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
            Calls::retire(&mut f.caps, f.tasks.caller(id).unwrap()).unwrap();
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
        f.send(0, Op::IpcReply, h, MODE, [ADDR, 0, 0, 0]);
        f.ok(0);
        f.ok(1);
        assert_eq!(&f.host().page(Space(4))[16..24], b"ok\0\0\0\0\0\0");
    });
}
