use quartz_abi::{Error, Kind, Rights as R};
use quartz_core::{cap::*, mem::*};

#[derive(Default)]
struct Observer {
    retained: Vec<Resolved>,
    visits: usize,
}
impl<H: References> Invalidate<H> for Observer {
    fn transfers(&mut self, b: Branch<'_>) {
        self.visits = b.descendants();
    }
    fn mappings(&mut self, b: Branch<'_>, _: &mut H) -> bool {
        let before = self.retained.len();
        self.retained.retain(|cap| !b.contains(cap));
        before != self.retained.len()
    }
    fn waits(&mut self, _: Branch<'_>) {}
}

fn budget() -> Budget<'static> {
    Budget::new(
        Cost {
            objects: 1,
            tables: 36,
            slots: 256,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap()
}
#[test]
fn user_e3_equal_local_handles_and_deep_cross_process_tree() {
    let b = budget();
    let mut s = Slab::<_, 1>::new(Kind::Event);
    let o = s.insert(&b, ()).unwrap();
    let mut c = CSpaces::<_, 2, 128>::with_directory(s, &b, 2).unwrap();
    let r = R::DERIVE | R::REVOKE | R::WAIT | R::GRANT;
    let a = c.grant(0, &b, o, r).unwrap();
    c.close(0, a).unwrap();
    let root = c.grant(0, &b, o, r).unwrap();
    let other = c.grant(1, &b, o, r).unwrap();
    assert_eq!(root, other);
    let mut hooks = Observer::default();
    let sibling = c.derive(1, &b, other, r, None).unwrap();
    hooks.retained.push(c.inspect(1, sibling).unwrap());
    let mut last = root;
    for i in 0..128 {
        last = c.derive_to(i % 2, 1 - i % 2, &b, last, r).unwrap();
        hooks.retained.push(c.inspect(1 - i % 2, last).unwrap());
    }
    assert_eq!(c.revoke(0, root, &mut hooks), Ok(128));
    assert_eq!(hooks.visits, 128);
    assert_eq!(hooks.retained, [c.inspect(1, sibling).unwrap()]);
    assert_eq!(c.inspect(0, last), Err(Error::Stale));
    assert_eq!(c.revoke(0, root, &mut hooks), Ok(0));
    assert_eq!(hooks.visits, 0);
    assert_eq!(b.used().slots, 3);
    let weak = c.derive(0, &b, root, R::DERIVE, None).unwrap();
    assert_eq!(c.derive_to(0, 1, &b, weak, R::NONE), Err(Error::Denied));
    assert_eq!(c.derive_to(0, 1, &b, root, R::SIGNAL), Err(Error::Denied));
    assert_eq!(b.used().slots, 4);
}
#[test]
fn user_e3_closed_path_keeps_snapshot_until_ancestor_revoke() {
    let b = budget();
    let mut s = Slab::<_, 1>::new(Kind::Event);
    let o = s.insert(&b, ()).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 1, 96>::with_directory(s, &directory, 1).unwrap();
    let r = R::DERIVE | R::REVOKE;
    let root = c.grant(0, &b, o, r).unwrap();
    let mut hooks = Observer::default();
    for _ in 0..128 {
        let mut last = root;
        for _ in 0..64 {
            let id = c.derive(0, &b, last, r, None).unwrap();
            if last != root {
                c.close(0, last).unwrap();
            }
            last = id;
        }
        let hold = c.hold(0, last).unwrap();
        hooks.retained.push(c.inspect(0, last).unwrap());
        c.close(0, last).unwrap();
        assert_eq!(c.revoke(0, root, &mut hooks), Ok(0));
        assert!(hooks.retained.is_empty());
        c.release_hold(hold);
    }
    c.close(0, root).unwrap();
    c.store_mut().close(o).unwrap();
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_e3_promote_live_children_across_closed_nodes_and_reuse() {
    let b = budget();
    let mut s = Slab::<_, 1>::new(Kind::Event);
    let o = s.insert(&b, ()).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 1, 96>::with_directory(s, &directory, 1).unwrap();
    let r = R::DERIVE | R::REVOKE;
    let root = c.grant(0, &b, o, r).unwrap();
    let mut hooks = Observer::default();
    let mut live = vec![];
    for _ in 0..20 {
        let mid = c.derive(0, &b, root, r, None).unwrap();
        let child = c.derive(0, &b, mid, r, None).unwrap();
        let leaf = c.derive(0, &b, child, r, None).unwrap();
        hooks.retained.push(c.inspect(0, child).unwrap());
        hooks.retained.push(c.inspect(0, leaf).unwrap());
        c.close(0, mid).unwrap();
        live.push(child);
    }
    c.close(0, root).unwrap();
    let fresh = c.grant(0, &b, o, r).unwrap();
    let a = c.derive(0, &b, fresh, r, None).unwrap();
    c.derive(0, &b, a, r, None).unwrap();
    assert_eq!(c.revoke(0, fresh, &mut hooks), Ok(2));
    assert_eq!(hooks.retained.len(), 40);
    for child in live {
        assert_eq!(c.revoke(0, child, &mut hooks), Ok(1));
        c.close(0, child).unwrap();
    }
    assert_eq!(hooks.retained.len(), 20);
    c.close(0, fresh).unwrap();
    c.store_mut().close(o).unwrap();
    assert_eq!(b.used(), Cost::default());
}

#[test]
fn user_g2_queue_and_wait_hold_independent_lineage_until_release() {
    let b = budget();
    let mut s = Slab::<_, 1>::new(Kind::Event);
    let o = s.insert(&b, ()).unwrap();
    let mut c = CSpaces::<_, 2, 128>::with_directory(s, &b, 1).unwrap();
    let r = R::DERIVE | R::REVOKE | R::GRANT;
    let root = c.grant(0, &b, o, r).unwrap();
    let base = b.used();
    let mut hooks = Observer::default();
    for revoke in [false, true] {
        let a = c.derive_to(0, 1, &b, root, r).unwrap();
        let leaf = c.derive(1, &b, a, r, None).unwrap();
        let transfer = c.hold(1, leaf).unwrap();
        let wait = c.hold(1, leaf).unwrap();
        c.close(1, a).unwrap();
        c.close(1, leaf).unwrap();
        c.release_hold(transfer);
        assert_eq!(b.used().tables, base.tables + 1);
        if revoke {
            hooks.retained.push(wait.snapshot());
            assert_eq!(c.revoke(0, root, &mut hooks), Ok(0));
            assert!(hooks.retained.is_empty());
            assert_eq!(hooks.visits, 1);
            let new = c.derive_to(0, 1, &b, root, r).unwrap();
            c.release_hold(wait);
            assert!(c.inspect(1, new).is_ok());
            c.close(1, new).unwrap();
        } else {
            c.release_hold(wait);
        }
        assert_eq!(b.used(), base);
    }
}

#[test]
fn user_g2_promoted_handle_holds_ignore_vacant_and_reused_issuers() {
    let b = budget();
    let mut store = Slab::<_, 1>::new(Kind::Event);
    let object = store.insert(&b, ()).unwrap();
    let mut caps = CSpaces::<_, 2, 64>::with_directory(store, &b, 1).unwrap();
    let rights = R::DERIVE | R::GRANT | R::REVOKE;
    let base = b.used();
    for reuse in [false, true] {
        let root = caps.grant(0, &b, object, rights).unwrap();
        let promoted = caps.derive_to(0, 1, &b, root, rights).unwrap();
        caps.close(0, root).unwrap();
        let without_replacement = b.used();
        let replacement = reuse.then(|| {
            let root = caps.grant(1, &b, object, rights).unwrap();
            let mid = caps.derive_to(1, 0, &b, root, rights).unwrap();
            (root, mid)
        });
        let hold = caps.hold(1, promoted).unwrap();
        caps.release_hold(hold);
        if let Some((root, mid)) = replacement {
            caps.close(0, mid).unwrap();
            assert_eq!(b.used().tables, without_replacement.tables);
            caps.close(1, root).unwrap();
        }
        caps.close(1, promoted).unwrap();
        assert_eq!(b.used(), base);
    }
}
