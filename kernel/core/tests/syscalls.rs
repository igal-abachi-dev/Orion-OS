use quartz_abi::{Error, Kind, Rights, Syscall as Op};
use quartz_core::{cap::References, hal::*, mem::*, syscall::*, vm::Vm};

#[test]
fn user_e2_real_inventory_grows_across_holes_and_mappings() {
    let words = Box::leak(Box::new([0; 12]));
    let pool = Pool::with_reserve(
        Bitmap::seed(
            words,
            Frame::from_address(0).unwrap(),
            &[(0, 65 * 4096), (128 * 4096, 128 * 4096)],
        )
        .unwrap(),
        4,
    );
    let b = Budget::new(
        Cost {
            pages: 256,
            tables: 512,
            slots: 80,
            objects: 128,
            threads: 8,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let before = pool.remaining();
    {
        let directory = Budget::new(
            Cost {
                tables: 1,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap();
        let mut c = Caps::with_directory(
            Inventory::new(Vm::new(&pool, Fake::default())),
            &directory,
            1,
        )
        .unwrap();
        let mut processes = Vec::new();
        for i in 0..32 {
            let store = c.store_mut();
            let p = store.processes.insert(&b, false).unwrap();
            let t = store.threads.insert(&b, p).unwrap();
            let slot = c.grant(i / 16, &b, p, Rights::WAIT).unwrap();
            processes.push((p, t, i / 16, slot));
        }
        let other = c.grant(3, &b, processes[0].0, Rights::WAIT).unwrap();
        c.close(3, other).unwrap();
        let vm = &mut c.store_mut().vm;
        let cost = b.used();
        assert_eq!(vm.create(&b, Rights::MANAGE, 189 * 4096), Err(Error::Quota));
        assert_eq!(b.used(), cost);
        let id = vm.create(&b, Rights::MANAGE, 128 * 4096).unwrap();
        let g =
            quartz_core::vm::MapGrant::new(Space(1), Rights::MAP, id, Rights::MAP | Rights::READ)
                .unwrap();
        for i in 0..128 {
            vm.map(g, (i + 1) * 4096, i * 4096, 4096, Access::Read)
                .unwrap();
        }
        assert_eq!(b.usage(Allocation::Mapping).live, 128);
        assert_eq!(b.usage(Allocation::Data).payload_bytes, 128 * 4096);
        vm.close(id).unwrap();
        vm.clear_space(Space(1)).unwrap();
        assert!(vm.platform().leaves.is_empty());
        assert_eq!(b.used(), cost);
        for (p, t, i, slot) in processes {
            c.close(i, slot).unwrap();
            c.store_mut().threads.close(t).unwrap();
            c.store_mut().processes.close(p).unwrap();
        }
        assert_eq!(b.used(), Cost::default());
    }
    assert_eq!(pool.remaining(), before);
}
#[derive(Default)]
struct Fake<'a> {
    track: Option<&'a Budget<'a>>,
    removals: [u64; 4],
    count: usize,
    fail_unmap: std::cell::Cell<bool>,
    leaves: Vec<(Page, Mapping)>,
    second: Option<Vec<(Page, Mapping)>>,
}
impl Frames for Fake<'_> {
    fn zero(&mut self, _: Frame) -> Result<(), Error> {
        Ok(())
    }
}
impl Translation for Fake<'_> {
    fn replace(
        &mut self,
        s: Space,
        p: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Result<(), Error> {
        let leaves = match s {
            Space(1) => &mut self.leaves,
            Space(2) => self.second.as_mut().expect("second space configured"),
            _ => panic!("foreign space"),
        };
        assert_eq!(leaves.iter().find(|(q, _)| *q == p).map(|x| x.1), old);
        if new.is_none() && self.fail_unmap.get() {
            return Err(Error::Busy);
        }
        leaves.retain(|x| x.0 != p);
        if let Some(m) = new {
            leaves.push((p, m))
        }
        Ok(())
    }
}
impl RevokeTranslation for Fake<'_> {
    fn release_root(&mut self, space: Space) -> Result<(), Error> {
        if space == Space(3) {
            Ok(())
        } else {
            Err(Error::Unsupported)
        }
    }
    fn invalidate_live(&mut self, space: Space, page: Page, expected: Mapping) {
        assert_eq!(space, Space(1));
        if let Some(b) = self.track {
            self.removals[self.count] = b.used().slots;
            self.count += 1;
        }
        let i = self
            .leaves
            .iter()
            .position(|v| *v == (page, expected))
            .unwrap();
        self.leaves.remove(i);
    }
}
impl UserAccess for Fake<'_> {
    fn verify(&self, _: Space, _: Page, _: Mapping) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn transfer(&mut self, _: Space, _: u64, _: Buffer<'_>) -> Result<(), Error> {
        Err(Error::Invalid)
    }
}

#[test]
fn user_e2_same_vmo_and_address_different_space_revoke() {
    let memory = Box::leak(Box::new([0; 2]));
    let pool = Pool::new(
        Bitmap::seed(memory, Frame::from_address(0).unwrap(), &[(0, 64 * 4096)]).unwrap(),
    );
    let b = Budget::new(
        Cost {
            pages: 1,
            objects: 3,
            slots: 5,
            tables: 32,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let machine = Fake {
        second: Some(Vec::new()),
        ..Default::default()
    };
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut caps =
        Caps::with_directory(Inventory::new(Vm::new(&pool, machine)), &directory, 1).unwrap();
    let mut handles = Vec::new();
    for sid in [Space(1), Space(2)] {
        let id = caps.store_mut().space.insert(&b, sid).unwrap();
        let root = caps
            .grant(0, &b, id, Rights::MAP | Rights::DERIVE | Rights::REVOKE)
            .unwrap();
        let leaf = caps.derive(0, &b, root, Rights::MAP, None).unwrap();
        handles.push((root, leaf));
    }
    let id = caps
        .store_mut()
        .vm
        .create(&b, Rights::MANAGE, 4096)
        .unwrap();
    let v = caps.grant(0, &b, id, Rights::MAP | Rights::READ).unwrap();
    let mut calls = Calls::default();
    let mut task = Child::new(());
    let mut request = |op: Op, index: usize| {
        let (root, leaf) = handles[index];
        let args = if op == Op::CapRevoke {
            [root.raw(), 0, 0, 0, 0, 0]
        } else {
            [
                leaf.raw(),
                v.raw(),
                0x300_0000,
                0,
                4096,
                u64::from(op == Op::VmMap),
            ]
        };
        assert_eq!(
            calls
                .handle(&mut caps, &b, op as u64, args, &mut task)
                .status,
            0
        );
    };
    request(Op::VmMap, 0);
    request(Op::VmMap, 1);
    request(Op::VmUnmap, 1);
    request(Op::CapRevoke, 1);
    request(Op::CapRevoke, 0);
    let vm = &caps.store_mut().vm;
    assert!(vm.platform().leaves.is_empty() && vm.platform().second.as_ref().unwrap().is_empty());
    assert_eq!(vm.metadata_pages(), 0);
}
impl Platform for Fake<'_> {
    fn active(&self, s: Space) -> bool {
        s == Space(1)
    }
    fn switch(&self, _: Space) -> Result<(), Error> {
        Err(Error::Denied)
    }
    fn unmapped(&self, _: Space, _: u64) -> bool {
        true
    }
    fn debug(&self, _: &str) {
        panic!("unexpected debug authority")
    }
}
#[test]
fn user_d7_seeded_syscalls_preserve_authority_and_accounting() {
    let memory = Box::leak(Box::new([0; 8]));
    let pool = Pool::new(
        Bitmap::seed(memory, Frame::from_address(0).unwrap(), &[(0, 256 * 4096)]).unwrap(),
    );
    let b = Budget::new(
        Cost {
            pages: 64,
            objects: 32,
            tables: 128,
            slots: 12,
            pinned: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let initial = pool.remaining();
    {
        let directory = Budget::new(
            Cost {
                tables: 1,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap();
        let mut caps = Caps::with_directory(
            Inventory::new(Vm::new(&pool, Fake::default())),
            &directory,
            1,
        )
        .unwrap();
        let bid = caps.store_mut().budget.insert(&b, &b).unwrap();
        let sid = caps.store_mut().space.insert(&b, Space(1)).unwrap();
        let budget = caps.grant(0, &b, bid, Rights::MANAGE).unwrap();
        let space = caps.grant(0, &b, sid, Rights::MAP).unwrap();
        caps.store_mut().release(bid);
        caps.store_mut().release(sid);
        let mut calls = Calls::default();
        let mut child = Child::new(());
        let baseline = b.used();
        let mut seed = 0xa021bc392de384u64;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..256 {
            let mut call = |op, args| calls.handle(&mut caps, &b, op, args, &mut child);
            let create = call(Op::VmoCreate as u64, [budget.raw(), 4096, 0, 0, 0, 0]);
            assert_eq!(create.status, 0);
            let v = create.words[0];
            let base = 0x300_0000 + (random() % 1024) * 4096;
            assert_eq!(
                call(Op::VmMap as u64, [space.raw(), v, base, 0, 4096, 3]).status,
                0
            );
            let charged = b.used();
            for _ in 0..64 {
                let op = if random() & 1 == 0 {
                    random() % 48
                } else {
                    random()
                };
                let mut args = core::array::from_fn(|_| random());
                args[0] = [v, space.raw(), budget.raw(), args[0]][random() as usize % 4];
                if op == Op::CapClose as u64 || op == Op::CapRevoke as u64 {
                    args[0] = 0;
                }
                let reply = call(op, args);
                assert_ne!(reply.status, 0);
                assert_eq!(reply.words, [0; 4]);
                assert_eq!(b.used(), charged);
            }
            assert_eq!(
                call(Op::VmUnmap as u64, [space.raw(), v, base, 0, 4096, 0]).status,
                0
            );
            assert_eq!(call(Op::CapClose as u64, [v, 0, 0, 0, 0, 0]).status, 0);
            assert_eq!(
                call(Op::CapClose as u64, [v, 0, 0, 0, 0, 0]).status,
                Error::Stale as u64
            );
            assert_eq!(b.used(), baseline);
            assert_eq!(pool.remaining(), initial);
            assert!(
                caps.lookup(0, space, Kind::AddressSpace, Rights::MAP)
                    .is_ok()
            );
            assert!(caps.store_mut().vm.platform().leaves.is_empty());
        }
    }
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_g1_seal_and_stale_factory() {
    user_d9_seal_requires_factory_and_preserves_revocation()
}
#[test]
fn user_d9_seal_requires_factory_and_preserves_revocation() {
    assert_eq!(Op::VmoSeal as u64, 64);
    assert_eq!(Op::try_from(64), Ok(Op::VmoSeal));
    for n in 32..64 {
        assert_eq!(Op::try_from(n), Err(Error::Unsupported));
    }
    assert!(Rights::decode(Kind::CodeFactory, (Rights::MANAGE | Rights::DERIVE).bits()).is_err());
    let memory = Box::leak(Box::new([0; 8]));
    let pool = Pool::new(
        Bitmap::seed(memory, Frame::from_address(0).unwrap(), &[(0, 256 * 4096)]).unwrap(),
    );
    let b = Budget::new(
        Cost {
            pages: 64,
            objects: 32,
            tables: 128,
            slots: 12,
            pinned: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let initial = pool.remaining();
    {
        let directory = Budget::new(
            Cost {
                tables: 1,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap();
        let mut caps = Caps::with_directory(
            Inventory::new(Vm::new(&pool, Fake::default())),
            &directory,
            1,
        )
        .unwrap();
        let bid = caps.store_mut().budget.insert(&b, &b).unwrap();
        let sid = caps.store_mut().space.insert(&b, Space(1)).unwrap();
        let budget = caps.grant(0, &b, bid, Rights::MANAGE).unwrap();
        let space = caps.grant(0, &b, sid, Rights::MAP).unwrap();
        caps.store_mut().release(bid);
        caps.store_mut().release(sid);
        let mut calls = Calls::default();
        let mut child = Child::new(());

        let factory = caps.store_mut().factory.insert(&b, ()).unwrap();
        let code = caps.grant(0, &b, factory, Rights::MANAGE).unwrap().raw();
        caps.store_mut().release(factory);
        let mut call = |op: Op, args| calls.handle(&mut caps, &b, op as u64, args, &mut child);
        let obj = call(Op::VmoCreate, [budget.raw(), 8192, 0, 0, 0, 0]).words[0];
        let base = 0x3000000;
        let map = |id, mode| [space.raw(), id, base, 0, 4096, mode];
        let seal = [code, obj, 0, 0, 0, 0];
        let close = |id| [id, 0, 0, 0, 0, 0];
        let denied = Error::Denied as u64;
        assert_eq!(call(Op::VmMap, map(obj, 5)).status, denied);
        assert_eq!(
            call(Op::CapDerive, [obj, Rights::EXECUTE.bits(), 0, 0, 0, 0]).status,
            denied
        );
        assert_eq!(
            call(Op::VmoSeal, [budget.raw(), obj, 0, 0, 0, 0]).status,
            denied
        );
        assert_eq!(
            call(Op::VmoSeal, [code, obj, 1, 0, 0, 0]).status,
            Error::Invalid as u64
        );
        assert_eq!(call(Op::VmMap, map(obj, 3)).status, 0);
        assert_eq!(call(Op::VmProtect, map(obj, 5)).status, denied);
        assert_eq!(
            call(Op::VmProtect, map(obj, 7)).status,
            Error::Invalid as u64
        );
        assert_eq!(call(Op::VmoSeal, seal).status, Error::Busy as u64);
        assert_eq!(call(Op::VmProtect, map(obj, 1)).status, 0);
        let mut handles = vec![];
        while b.used().slots < 12 {
            let r = call(Op::CapDerive, [obj, Rights::READ.bits(), 0, 0, 0, 0]);
            assert_eq!(r.status, 0);
            handles.push(r.words[0]);
        }
        assert_eq!(call(Op::VmoSeal, seal).status, Error::Quota as u64);
        for id in handles {
            assert_eq!(call(Op::CapClose, close(id)).status, 0);
        }
        assert_eq!(call(Op::VmProtect, map(obj, 3)).status, 0);
        assert_eq!(call(Op::VmProtect, map(obj, 1)).status, 0);
        let rx = call(Op::VmoSeal, seal);
        assert_eq!(rx.status, 0);
        let rx = rx.words[0];
        assert_eq!(call(Op::VmoSeal, seal).status, Error::Busy as u64);
        assert_eq!(call(Op::VmProtect, map(obj, 3)).status, denied);
        assert_eq!(call(Op::VmUnmap, map(obj, 0)).status, 0);
        assert_eq!(call(Op::VmMap, map(obj, 3)).status, denied);
        assert_eq!(call(Op::VmMap, map(rx, 3)).status, denied);
        assert_eq!(call(Op::VmMap, map(rx, 5)).status, 0);
        assert_eq!(call(Op::CapClose, close(code)).status, 0);
        let fresh = call(Op::VmoCreate, [budget.raw(), 4096, 0, 0, 0, 0]);
        assert_eq!(fresh.status, 0);
        assert_eq!(
            call(Op::VmoSeal, [code, fresh.words[0], 0, 0, 0, 0]).status,
            Error::Stale as u64
        );
        assert_eq!(call(Op::VmMap, map(fresh.words[0], 5)).status, denied);
        assert_eq!(call(Op::CapRevoke, close(obj)).status, 0);
        assert_eq!(call(Op::CapClose, close(rx)).status, Error::Stale as u64);
        assert_eq!(call(Op::VmMap, map(obj, 3)).status, denied);
        assert!(caps.store_mut().vm.platform().leaves.is_empty());
    }
    assert_eq!(initial, pool.remaining());
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_f7_invalidate_every_leaf_before_releasing_either_authority() {
    for by_space in [false, true] {
        let bitmap = Box::leak(Box::new([0; 8]));
        let pool = Pool::new(
            Bitmap::seed(bitmap, Frame::from_address(0).unwrap(), &[(0, 256 * 4096)]).unwrap(),
        );
        let initial = pool.remaining();
        let b = Budget::new(
            Cost {
                pages: 64,
                objects: 32,
                tables: 128,
                slots: 12,
                pinned: 8,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap();
        {
            let fake = Fake {
                track: Some(&b),
                ..Fake::default()
            };
            let directory = Budget::new(
                Cost {
                    tables: 1,
                    ..Cost::default()
                },
                Cost::default(),
            )
            .unwrap();
            let mut caps =
                Caps::with_directory(Inventory::new(Vm::new(&pool, fake)), &directory, 1).unwrap();
            let sid = caps.store_mut().space.insert(&b, Space(1)).unwrap();
            let oid = caps
                .store_mut()
                .vm
                .create(&b, Rights::MANAGE, 8192)
                .unwrap();
            let rights = Rights::MAP | Rights::REVOKE | Rights::DERIVE;
            let space = caps.grant(0, &b, sid, rights).unwrap();
            let vmo = caps.grant(0, &b, oid, rights | Rights::READ).unwrap();
            caps.store_mut().release(sid);
            caps.store_mut().release(oid);
            let root = if by_space { space } else { vmo };
            let subset = if by_space {
                Rights::MAP
            } else {
                Rights::MAP | Rights::READ
            };
            let branch = caps
                .derive(0, &b, root, subset | Rights::REVOKE | Rights::DERIVE, None)
                .unwrap();
            let a = caps.derive(0, &b, branch, subset, None).unwrap();
            let c = caps.derive(0, &b, branch, subset, None).unwrap();
            let sibling = caps.derive(0, &b, root, subset, None).unwrap();
            let mut calls = Calls::default();
            let mut child = Child::new(());
            let args = |cap: quartz_abi::CapId, base| {
                if by_space {
                    [cap.raw(), vmo.raw(), base, 0, 8192, 1]
                } else {
                    [space.raw(), cap.raw(), base, 0, 8192, 1]
                }
            };
            let revoke = [branch.raw(), 0, 0, 0, 0, 0];
            for (cap, base) in [(a, 0x3000000), (c, 0x3010000), (sibling, 0x3020000)] {
                assert_eq!(
                    calls
                        .handle(&mut caps, &b, Op::VmMap as u64, args(cap, base), &mut child)
                        .status,
                    0
                );
            }
            caps.close(0, a).unwrap();
            let before = b.used().slots;
            caps.store_mut().vm.platform().fail_unmap.set(true);
            let mut unmap = args(c, 0x3010000);
            unmap[5] = 0;
            assert_eq!(
                calls
                    .handle(&mut caps, &b, Op::VmUnmap as u64, unmap, &mut child)
                    .status,
                Error::Busy as u64
            );
            assert_eq!(caps.store_mut().vm.platform().leaves.len(), 6);
            let r = calls.handle(&mut caps, &b, Op::CapRevoke as u64, revoke, &mut child);
            caps.store_mut().vm.platform().fail_unmap.set(false);
            assert_eq!(r.status, 0);
            assert_eq!(b.used().slots, before - 1);
            assert_eq!(caps.inspect(0, c), Err(Error::Stale));
            assert!(caps.inspect(0, sibling).is_ok());
            assert_eq!(
                calls
                    .handle(&mut caps, &b, Op::CapRevoke as u64, revoke, &mut child)
                    .status,
                0
            );
            let h = caps.store_mut().vm.platform();
            assert_eq!(h.count, 4);
            assert_eq!(h.removals, [before; 4]);
            assert_eq!(
                h.leaves.iter().map(|x| x.0.address()).collect::<Vec<_>>(),
                [0x3020000, 0x3021000]
            );
            assert_eq!(
                calls
                    .handle(
                        &mut caps,
                        &b,
                        Op::VmUnmap as u64,
                        args(sibling, 0x3020000),
                        &mut child
                    )
                    .status,
                Error::Invalid as u64
            );
            assert_eq!(caps.store_mut().vm.platform().leaves.len(), 2);
            let mut valid = args(sibling, 0x3020000);
            valid[5] = 0;
            assert_eq!(
                calls
                    .handle(&mut caps, &b, Op::VmUnmap as u64, valid, &mut child)
                    .status,
                0
            );
        }
        assert_eq!(pool.remaining(), initial);
        assert_eq!(b.used(), Cost::default());
    }
}

#[test]
fn user_f11_untrusted_ranges_and_pressure_leave_no_resources() {
    let ram = Box::leak(Box::new([0; 8]));
    let pool =
        Pool::new(Bitmap::seed(ram, Frame::from_address(0).unwrap(), &[(0, 256 * 4096)]).unwrap());
    let b = Budget::new(
        Cost {
            tables: 64,
            pages: 16,
            objects: 8,
            slots: 12,
            pinned: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut caps =
        Caps::with_directory(Inventory::new(Vm::new(&pool, Fake::default())), &b, 1).unwrap();
    let owner = caps.store_mut().budget.insert(&b, &b).unwrap();
    let space = caps.store_mut().space.insert(&b, LAB).unwrap();
    let manager = caps.store_mut().processes.insert(&b, true).unwrap();
    let [budget, space, manager] = [owner, space, manager].map(|id| {
        let rights = if id.kind() == Kind::AddressSpace {
            Rights::MAP
        } else {
            Rights::MANAGE
        };
        let handle = caps.grant(0, &b, id, rights).unwrap();
        caps.store_mut().release(id);
        handle.raw()
    });
    let mut calls = Calls::default();
    let mut child = Child::new(());
    let baseline = (b.used(), pool.remaining());
    let mut call = |op: Op, args| calls.handle(&mut caps, &b, op as u64, args, &mut child);
    let v = call(Op::VmoCreate, [budget, 4096, 0, 0, 0, 0]).words[0];
    assert_ne!(v, 0);
    let p = call(Op::ProcCreateEmpty, [manager, budget, 1, 1, 0, 0]).words[0];
    assert_ne!(p, 0);
    let before = (b.used(), pool.remaining());
    for edge in [
        0,
        1,
        4095,
        4096,
        (1 << 47) - 1,
        1 << 47,
        u64::MAX - 4095,
        u64::MAX,
    ] {
        for (op, args) in [
            (Op::VmMap, [space, v, edge, 0, 4096, 3]),
            (Op::VmMap, [space, v, 0x3000000, edge, u64::MAX, 3]),
            (Op::ProcLoad, [p, edge, 88, 0, 0, 0]),
            (Op::ProcLoad, [p, 4096, edge, 0, 0, 0]),
            (Op::ThreadCreate, [p, edge, 0, 0, 0, 0]),
            (Op::VmUnmap, [space, v, edge, 0, edge, 0]),
            (Op::VmoCreate, [budget, edge | 1, 0, 0, 0, 0]),
        ] {
            let reply = call(op, args);
            assert!(Error::try_from(reply.status).is_ok());
            assert_eq!(reply.words, [0; 4]);
            assert_eq!((b.used(), pool.remaining()), before);
        }
    }
    let pressure = b.charge(b.available()).unwrap();
    assert_eq!(
        call(Op::VmoCreate, [budget, 4096, 0, 0, 0, 0]).status,
        Error::Quota as u64
    );
    drop(pressure);
    for handle in [p, v] {
        assert_eq!(call(Op::CapClose, [handle, 0, 0, 0, 0, 0]).status, 0)
    }
    assert_eq!((b.used(), pool.remaining()), baseline);
}

#[test]
fn user_e10_bad_words_never_change_state() {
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
            slots: 16,
            objects: 32,
            pages: 64,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut caps =
        Caps::with_directory(Inventory::new(Vm::new(&pool, Fake::default())), &b, 1).unwrap();
    let bid = caps.store_mut().budget.insert(&b, &b).unwrap();
    let id = caps.grant(0, &b, bid, Rights::MANAGE).unwrap();
    caps.store_mut().release(bid);
    let mut child = Child::new(());
    let mut calls = Calls::default();
    let initial = b.used();
    for (op, reserved) in [
        (Op::CapClose, 62),
        (Op::CapRevoke, 62),
        (Op::CapDerive, 56),
        (Op::VmoCreate, 60),
        (Op::VmoSeal, 60),
        (Op::VmUnmap, 40),
        (Op::VmProtect, 8),
        (Op::DebugLog, 56),
        (Op::ProcLoad, 56),
        (Op::ProcCreateEmpty, 48),
        (Op::TaskStop, 62),
        (Op::TaskWait, 62),
        (Op::FaultReply, 60),
        (Op::ThreadCreate, 48),
        (Op::ThreadStart, 62),
    ] {
        for i in 0..6 {
            if reserved & (1 << i) == 0 {
                continue;
            }
            let mut args = [id.raw(), 0, 0, 0, 0, 0];
            if op == Op::VmoCreate {
                args[1] = 4096;
            }
            args[i] = u64::MAX;
            let reply = calls.handle(&mut caps, &b, op as u64, args, &mut child);
            assert_eq!(
                (reply.status, reply.words),
                (Error::Invalid as u64, [0; 4]),
                "{op:?} {i}"
            );
            assert_eq!(b.used(), initial);
            assert!(caps.inspect(0, id).is_ok());
        }
    }
    assert_eq!(
        calls.handle(&mut caps, &b, 84, [1; 6], &mut child).status,
        Error::Invalid as u64
    );
    for op in [Op::VmoClone as u64, u64::MAX, 88] {
        let reply = calls.handle(&mut caps, &b, op, [1; 6], &mut child);
        assert_eq!(
            (reply.status, reply.words),
            (Error::Unsupported as u64, [0; 4])
        );
    }
    for op in [Op::TaskStop, Op::DeviceControl, Op::ThreadExit] {
        for i in 1..6 {
            let mut a = [id.raw(), 0, 0, 0, 0, 0];
            a[i] = 1;
            assert_eq!(child.syscall(&caps, op as u64, a), Err(Error::Invalid));
        }
    }
    assert_eq!(
        child.syscall(&caps, Op::ThreadExit as u64, [17, 0, 0, 0, 0, 0]),
        Ok(quartz_core::task::Death::Exit(17))
    );
}

#[test]
fn user_g2_close_cycles_and_live_dependencies() {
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
            tables: 32,
            slots: 12,
            pages: 8,
            objects: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c =
        Caps::with_directory(Inventory::new(Vm::new(&pool, Fake::default())), &b, 1).unwrap();
    let sid = c.store_mut().space.insert(&b, LAB).unwrap();
    let obj = c.store_mut().vm.create(&b, Rights::MANAGE, 4096).unwrap();
    let rights = Rights::MAP | Rights::REVOKE | Rights::DERIVE;
    let space = c.grant(0, &b, sid, rights).unwrap();
    let rights = rights | Rights::READ;
    let root = c.grant(0, &b, obj, rights).unwrap();
    c.store_mut().release(sid);
    c.store_mut().release(obj);
    let sibling = c.derive(0, &b, root, rights, None).unwrap();
    let base = b.used();
    for reverse in [false, true] {
        for _ in 0..65_538 {
            let a = c.derive(0, &b, root, rights, None).unwrap();
            let leaf = c.derive(0, &b, a, rights, None).unwrap();
            for h in if reverse { [leaf, a] } else { [a, leaf] } {
                c.close(0, h).unwrap();
            }
            assert_eq!(c.inspect(0, leaf), Err(Error::Stale));
            assert_eq!(b.used(), base);
        }
    }
    let mut calls = Calls::default();
    let mut child = Child::new(());
    for end in (0..128).map(|i| i % 2).chain([2]) {
        let a = c.derive(0, &b, root, rights, None).unwrap();
        let leaf = c.derive(0, &b, a, rights, None).unwrap();
        let space_branch = (end == 1).then(|| {
            let issuer = c
                .derive(0, &b, space, Rights::MAP | Rights::DERIVE, None)
                .unwrap();
            let leaf = c.derive(0, &b, issuer, Rights::MAP, None).unwrap();
            (issuer, leaf)
        });
        let map = [
            space_branch.map_or(space, |(_, leaf)| leaf).raw(),
            leaf.raw(),
            0x3000000,
            0,
            4096,
            1,
        ];
        assert_eq!(
            calls
                .handle(&mut c, &b, Op::VmMap as u64, map, &mut child)
                .status,
            0
        );
        c.close(0, leaf).unwrap();
        c.close(0, a).unwrap();
        if let Some((issuer, leaf)) = space_branch {
            c.close(0, issuer).unwrap();
            c.close(0, leaf).unwrap();
        }
        assert_eq!(c.store_mut().vm.platform().leaves.len(), 1);
        if end == 0 {
            let unmap = [space.raw(), root.raw(), 0x3000000, 0, 4096, 0];
            assert_eq!(
                calls
                    .handle(&mut c, &b, Op::VmUnmap as u64, unmap, &mut child)
                    .status,
                0
            );
        } else if end == 1 {
            assert_eq!(c.revoke(0, space, &mut calls), Ok(0));
        } else {
            assert_eq!(c.revoke(0, root, &mut calls), Ok(1));
            assert_eq!(c.inspect(0, sibling), Err(Error::Stale));
        }
        assert!(c.store_mut().vm.platform().leaves.is_empty());
        if end != 2 {
            assert_eq!(b.used(), base);
            assert!(c.inspect(0, sibling).is_ok());
        }
    }
    c.close(0, root).unwrap();
    c.close(0, space).unwrap();
    drop(c);
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_g5_local_profile_rejects_foreign_and_missing_calls() {
    use quartz_core::{sched::CpuQuota, task::Registry};
    let q = CpuQuota::new(100, 100).unwrap();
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
            slots: 16,
            threads: 2,
            objects: 32,
            pages: 64,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut caps =
        Caps::with_directory(Inventory::new(Vm::new(&pool, Fake::default())), &b, 1).unwrap();
    let bid = caps.store_mut().budget.insert(&b, &b).unwrap();

    let mut tasks = Registry::<(), 4>::default();
    let a = tasks.admit(&b, &q, ()).unwrap();
    let z = tasks.admit(&b, &q, ()).unwrap();
    let handle = caps.grant(0, &b, bid, Rights::MANAGE).unwrap();
    caps.store_mut().release(bid);
    let mut calls = Calls::default();
    let before = b.used();
    for (op, expected) in [
        (Op::ThreadStart, Error::Unsupported),
        (Op::ProcLoad, Error::Unsupported),
        (Op::CapClose, Error::Invalid),
        (Op::ThreadYield, Error::Invalid),
    ] {
        let reply = calls.local(
            &mut caps,
            tasks.context(a).unwrap().0,
            op as u64,
            [handle.raw(), 1, 1, 1, 1, 1],
        );
        assert_eq!(reply.status, expected as u64);
        assert_eq!(reply.words, [0; 4]);
    }
    let reply = calls.local(
        &mut caps,
        tasks.context(z).unwrap().0,
        Op::VmoCreate as u64,
        [handle.raw(), 4096, 0, 0, 0, 0],
    );
    assert_eq!(reply.status, Error::Denied as u64);
    assert_eq!(b.used(), before);
    let reply = calls.local(
        &mut caps,
        tasks.context(a).unwrap().0,
        Op::VmoCreate as u64,
        [handle.raw(), 4096, 0, 0, 0, 0],
    );
    assert_eq!(reply.status, 0);
    assert!(caps.inspect(0, reply.words[0].try_into().unwrap()).is_ok());
    assert!(caps.inspect(1, reply.words[0].try_into().unwrap()).is_err());

    Calls::retire(&mut caps, tasks.context(a).unwrap().0).unwrap();
    assert_eq!(b.used().slots, 0);
    assert_eq!(b.used().pages, 0);
    assert_eq!(caps.inspect(0, handle), Err(Error::Stale));
}

#[test]
fn user_g6_mapping_window_guards_and_checked_end() {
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
            tables: 32,
            slots: 12,
            pages: 8,
            objects: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c =
        Caps::with_directory(Inventory::new(Vm::new(&pool, Fake::default())), &b, 1).unwrap();
    let sid = c.store_mut().space.insert(&b, LAB).unwrap();
    let obj = c.store_mut().vm.create(&b, Rights::MANAGE, 4096).unwrap();
    let rights = Rights::MAP | Rights::REVOKE | Rights::DERIVE;
    let space = c.grant(0, &b, sid, rights).unwrap();
    let rights = rights | Rights::READ;
    let root = c.grant(0, &b, obj, rights).unwrap();
    c.store_mut().release(sid);
    c.store_mut().release(obj);
    use quartz_abi::task::{MAP_END, MAP_START};
    let mut calls = Calls::default();
    let mut child = Child::new(());
    let baseline = b.used();
    for (at, len, want) in [
        (MAP_START - 4096, 4096, Error::Denied),
        (MAP_END, 4096, Error::Denied),
        (MAP_END - 4096, 8192, Error::Denied),
        (u64::MAX - 4095, 4096, Error::Invalid),
        (MAP_START, u64::MAX, Error::Invalid),
    ] {
        for op in [Op::VmMap, Op::VmUnmap, Op::VmProtect] {
            let args = [
                space.raw(),
                root.raw(),
                at,
                0,
                len,
                u64::from(op != Op::VmUnmap),
            ];
            assert_eq!(
                calls.handle(&mut c, &b, op as u64, args, &mut child).status,
                want as u64
            );
            assert_eq!(b.used(), baseline);
        }
    }
    for at in [MAP_START, 0x0400_0000, MAP_END - 4096] {
        for op in [Op::VmMap, Op::VmUnmap] {
            let args = [
                space.raw(),
                root.raw(),
                at,
                0,
                4096,
                u64::from(op == Op::VmMap),
            ];
            assert_eq!(
                calls.handle(&mut c, &b, op as u64, args, &mut child).status,
                0
            );
        }
        assert_eq!(b.used(), baseline);
    }
}

#[test]
fn ipc_b1_wait_registration_reserves_one_for_each_bsp_payer() {
    use quartz_core::{sched::CpuQuota, task::Registry};
    let pool = Pool::new(
        Bitmap::seed(
            Box::leak(Box::new([0; 8])),
            Frame::from_address(0).unwrap(),
            &[(0, 256 * 4096)],
        )
        .unwrap(),
    );
    let banks: [_; 32] = std::array::from_fn(|_| {
        Budget::new(
            Cost {
                objects: 64,
                slots: 64,
                tables: 512,
                threads: 2,
                queued: 32,
                ..Cost::default()
            },
            Cost::default(),
        )
        .unwrap()
    });
    let q = CpuQuota::new(10, 10).unwrap();
    {
        let mut tasks = Registry::<(), 32>::default();
        let mut caps = Caps::for_owners(
            Inventory::new(Vm::new(&pool, Fake::default())),
            &banks[0],
            32,
            64,
        )
        .unwrap();
        let mut handles = vec![];
        for (i, b) in banks.iter().enumerate() {
            let id = tasks.admit(b, &q, ()).unwrap();
            let caller = tasks.caller(id).unwrap();
            let mut req =
                |op: Op, args| events::request(&mut caps, caller, id, op as u64, args, 0).unwrap();
            let ev = req(Op::EventCreate, [0; 6]).unwrap().unwrap()[0];
            let set = req(Op::WaitSetCreate, [0; 6]).unwrap().unwrap()[0];
            handles.push((i, set, ev));
            let n = match i {
                0 | 1 => 16,
                2 => 3,
                _ => 1,
            };
            for k in 0..n {
                req(Op::WaitSetControl, [set, 1, k, ev, 1, 0]).unwrap();
            }
            assert_eq!(
                req(Op::WaitSetControl, [set, 1, n, ev, 1, 0]),
                Err(Error::Quota)
            );
            assert_eq!(b.used().queued, n);
        }
        for (i, set, ev) in handles {
            caps.close(i, set.try_into().unwrap()).unwrap();
            caps.close(i, ev.try_into().unwrap()).unwrap();
        }
    }
    assert!(banks.iter().all(|b| b.used() == Cost::default()));
}
#[test]
fn ipc_a3_wait_set_rearm_revoke_peer_loss_and_refunds() {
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
            objects: 16,
            slots: 16,
            tables: 80,
            threads: 2,
            queued: 3,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let q = CpuQuota::new(10, 10).unwrap();
    {
        let mut tasks = Registry::<(), 4>::default();
        let id = tasks.admit(&b, &q, ()).unwrap();
        let mut caps =
            Caps::with_directory(Inventory::new(Vm::new(&pool, Fake::default())), &b, 1).unwrap();
        let caller = tasks.caller(id).unwrap();
        macro_rules! req {
            ($op:ident, $args:expr) => {
                events::request(&mut caps, caller, id, Op::$op as u64, $args, 3).unwrap()
            };
        }
        let event = req!(EventCreate, [0; 6]).unwrap().unwrap()[0];
        // A live wrong-kind handle would give Denied if lookup ran first.
        for mut args in [
            [0, 1, 1, 1, 0, 0],
            [0, 1, 1, 1, 1, 1],
            [0, 2, 3, 1, 0, 0],
            [0, 3, 1, 0, 1, 0],
            [0, 4, 1, 0, 0, 0],
        ] {
            args[0] = event;
            assert_eq!(req!(WaitSetControl, args), Err(Error::Invalid));
        }
        let set = req!(WaitSetCreate, [0; 6]).unwrap().unwrap()[0];
        let watch = caps
            .derive(0, &b, event.try_into().unwrap(), Rights::WAIT, None)
            .unwrap()
            .raw();
        assert_eq!(
            req!(EventSignal, [watch, 1, 0, 0, 0, 0]),
            Err(Error::Denied)
        );
        assert_eq!(
            req!(EventSignal, [event, 1, 1, 0, 0, 0]),
            Err(Error::Invalid)
        );
        for _ in 0..100 {
            req!(EventSignal, [event, 1, 0, 0, 0, 0]).unwrap();
        }
        let mut generations = [0; 3];
        for (key, generation) in generations.iter_mut().enumerate() {
            *generation = req!(WaitSetControl, [set, 1, key as u64, watch, 1, 0])
                .unwrap()
                .unwrap()[0];
        }
        assert_eq!(
            req!(WaitSetControl, [set, 1, 3, watch, 1, 0]),
            Err(Error::Quota)
        );
        for n in [0, 3, u64::MAX] {
            assert_eq!(req!(WaitMany, [set, n, 0, 0, 0, 0]), Err(Error::Invalid));
        }
        let batch = req!(WaitMany, [set, 2, 0, 0, 0, 0]).unwrap().unwrap();
        assert_eq!(
            batch,
            [0, generations[0] | 1 << 32, 1, generations[1] | 1 << 32]
        );
        req!(WaitSetControl, [set, 2, 0, 0, 0, generations[0]]).unwrap();
        assert_eq!(req!(WaitMany, [set, 1, 0, 0, 0, 0]).unwrap().unwrap()[0], 2);
        assert_eq!(
            req!(EventWait, [watch, 1, 0, 0, 0, 0]),
            Ok(Some([1, 0, 0, 0]))
        );
        assert_eq!(req!(EventWait, [watch, 1, 3, 0, 0, 0]), Err(Error::Timeout));
        req!(WaitSetControl, [set, 3, 0, 0, 0, generations[0]]).unwrap();
        let g = req!(WaitSetControl, [set, 1, 0, watch, 1, 0])
            .unwrap()
            .unwrap()[0];
        assert_ne!(g, generations[0]);
        assert_eq!(
            req!(WaitSetControl, [set, 3, 0, 0, 0, generations[0]]),
            Err(Error::Stale)
        );
        assert_eq!(req!(WaitMany, [set, 2, 10, 0, 0, 0]), Ok(None));
        assert_eq!(events::next(&mut caps), Some(10));
        caps.revoke(0, event.try_into().unwrap(), &mut Calls::default())
            .unwrap();
        let (woken, reply) = events::pop(&mut caps, 5).unwrap();
        assert_eq!(woken, id);
        assert_eq!(reply.unwrap()[1] >> 32, 2);
        assert!(events::pop(&mut caps, 5).is_none());
        caps.close(0, set.try_into().unwrap()).unwrap();
        assert_eq!(b.used().queued, 0);
        let base = b.used();
        let old = caps
            .derive(0, &b, event.try_into().unwrap(), Rights::WAIT, None)
            .unwrap();
        assert_eq!(req!(EventWait, [old.raw(), 1, 30, 0, 0, 0]), Ok(None));
        let pressure = b.charge(b.available()).unwrap();
        caps.revoke(0, event.try_into().unwrap(), &mut Calls::default())
            .unwrap();
        assert_eq!(events::pop(&mut caps, 5), Some((id, Err(Error::Cancelled))));
        assert!(events::pop(&mut caps, 30).is_none());
        drop(pressure);
        assert_eq!(b.used(), base);
        let doomed = req!(WaitSetCreate, [0; 6]).unwrap().unwrap()[0];
        req!(WaitSetControl, [doomed, 1, 0, event, 1, 0]).unwrap();
        assert_eq!(req!(WaitMany, [doomed, 1, 30, 0, 0, 0]), Ok(None));
        let pressure = b.charge(b.available()).unwrap();
        caps.close(0, doomed.try_into().unwrap()).unwrap();
        assert_eq!(events::pop(&mut caps, 5), Some((id, Err(Error::Cancelled))));
        assert!(events::pop(&mut caps, 30).is_none());
        drop(pressure);
        assert_eq!(b.used(), base);
        assert_eq!(req!(EventWait, [event, 1, 30, 0, 0, 0]), Ok(None));
        let pressure = b.charge(b.available()).unwrap();
        events::retire(&mut caps, 0);
        assert!(events::pop(&mut caps, 30).is_none());
        drop(pressure);
        assert_eq!(b.used(), base);
        let watch = caps
            .derive(0, &b, event.try_into().unwrap(), Rights::WAIT, None)
            .unwrap()
            .raw();
        assert_eq!(req!(EventWait, [watch, 1, 9, 0, 0, 0]), Ok(None));
        assert!(events::pop(&mut caps, 8).is_none());
        assert_eq!(events::pop(&mut caps, 9), Some((id, Err(Error::Timeout))));
        assert!(events::pop(&mut caps, 10).is_none());
        assert_eq!(req!(EventWait, [watch, 1, u64::MAX, 0, 0, 0]), Ok(None));
        assert_eq!(events::next(&mut caps), None);
        caps.close(0, event.try_into().unwrap()).unwrap();
        assert_eq!(events::pop(&mut caps, 15), Some((id, Err(Error::PeerGone))));
        assert_eq!(b.used().queued, 0);
    }
    assert_eq!(b.used(), Cost::default());
}

#[cfg(feature = "lab")]
#[test]
fn ops_a5_ancestry_and_lease_expiry() {
    use quartz_core::{sched::CpuQuota, task::Registry};
    let pool = Pool::new(
        Bitmap::seed(
            Box::leak(Box::new([0; 8])),
            Frame::from_address(0).unwrap(),
            &[(0, 256 * 4096)],
        )
        .unwrap(),
    );
    let limit = Cost {
        objects: 16,
        slots: 16,
        tables: 64,
        threads: 2,
        ..Cost::default()
    };
    let root = Budget::new(limit, Cost::default()).unwrap();
    let family = root.child_with_limits(Cost::default(), limit).unwrap();
    let other = root.child_with_limits(Cost::default(), limit).unwrap();
    let leaf = family.child_with_limits(Cost::default(), limit).unwrap();
    let q = CpuQuota::new(1, 1).unwrap();
    {
        let mut tasks = Registry::<(), 4>::default();
        let child = tasks.admit(&leaf, &q, ()).unwrap();
        let sibling = tasks.admit(&other, &q, ()).unwrap();
        let mut c = Caps::with_directory(Inventory::new(Vm::new(&pool, Fake::default())), &root, 1)
            .unwrap();
        let scope = c.store_mut().debug.insert(&root, Some(&family)).unwrap();
        let root_handle = c
            .grant(
                3,
                &root,
                scope,
                Rights::INSPECT | Rights::DERIVE | Rights::REVOKE,
            )
            .unwrap();
        c.store_mut().release(scope);
        let lease = c
            .derive(3, &root, root_handle, Rights::INSPECT, None)
            .unwrap();
        assert_eq!(
            tasks.inspect(&mut c, 3, lease, child).unwrap().state,
            "ready"
        );
        assert!(matches!(
            tasks.inspect(&mut c, 3, lease, sibling),
            Err(Error::Denied)
        ));
        c.revoke(3, root_handle, &mut Calls::default()).unwrap();
        assert!(matches!(
            tasks.inspect(&mut c, 3, lease, child),
            Err(Error::Stale)
        ));
    }
    assert_eq!(root.used(), Cost::default());
}

#[test]
fn ipc_b1_host_drives_the_guest_dispatcher() {
    use quartz_core::{
        sched::CpuQuota,
        task::{Registry, dispatch::*},
    };
    #[derive(Default)]
    struct State {
        calls: Calls,
        step: u8,
        last: u64,
        words: [u64; 6],
    }
    impl Context for State {
        fn complete(&mut self, status: u64, words: [u64; 6]) {
            self.last = status;
            self.words = words
        }
        fn calls(&mut self) -> &mut Calls {
            &mut self.calls
        }
    }
    #[derive(Default)]
    struct Host {
        time: u64,
        idled: bool,
        ended: bool,
    }
    impl<'a> Machine<'a, Fake<'a>, (), State, 4> for Host {
        fn now(&self) -> u64 {
            self.time
        }
        fn idle(&mut self, at: Option<u64>) {
            self.time = at.unwrap();
            self.idled = true
        }
        fn enter(
            &mut self,
            _: &mut Memory<'a, Fake<'a>>,
            space: Space,
            c: &mut State,
            turn: quartz_core::sched::Turn,
        ) -> Trap {
            let stop = turn.start(self.time);
            assert_eq!(space, Space(3));
            assert!(stop > self.time);
            self.time += 1;
            c.step += 1;
            match c.step {
                1 => Trap::Expired,
                2 => Trap::Call(Op::EventCreate as u64, [0; 6]),
                3 => {
                    assert_eq!(c.last, 0);
                    Trap::Call(Op::EventWait as u64, [c.words[0], 1, 50, 0, 0, 0])
                }
                4 => {
                    assert_eq!(self.time, 51);
                    assert_eq!(c.last, Error::Timeout as u64);
                    assert_eq!(c.words, [0; 6]);
                    Trap::Call(u64::MAX, [5; 6])
                }
                5 => {
                    assert_eq!(c.last, Error::Unsupported as u64);
                    self.ended = true;
                    Trap::Call(Op::ThreadExit as u64, [0; 6])
                }
                _ => panic!(),
            }
        }
        fn make(&mut self, _: &Fake<'a>, _: Launch) -> Result<State, Error> {
            Err(Error::Unsupported)
        }
    }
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
            objects: 16,
            slots: 16,
            tables: 80,
            threads: 2,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let q = CpuQuota::new(10, 100).unwrap();
    {
        let mut tasks = Registry::<State, 4>::default();
        tasks.admit(&b, &q, State::default()).unwrap();
        let mut caps =
            Caps::with_directory(Inventory::new(Vm::new(&pool, Fake::default())), &b, 1).unwrap();
        let mut m = Host::default();
        let mut child = Child::in_registry(());
        drive(&mut tasks, &mut caps, &mut child, &mut m, None, 1).unwrap();
        assert!(m.ended && m.idled);
    }
    assert_eq!(b.used(), Cost::default());
}
