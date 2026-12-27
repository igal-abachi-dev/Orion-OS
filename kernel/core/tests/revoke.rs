use quartz_abi::{Error, Kind, Rights as R};
use quartz_core::{cap::*, mem::*};
#[derive(Default)]
struct Hooks([Vec<Resolved>; 3]);
impl<H: References> Invalidate<H> for Hooks {
    fn mappings(&mut self, b: Branch<'_>, _: &mut H) -> bool {
        let before = self.0[0].len();
        self.0[0].retain(|c| !b.contains(c));
        before != self.0[0].len()
    }
    fn transfers(&mut self, b: Branch<'_>) {
        self.0[1].retain(|c| !b.contains(c))
    }
    fn waits(&mut self, b: Branch<'_>) {
        self.0[2].retain(|c| !b.contains(c))
    }
}
#[test]
fn user_a3_closed_intermediate_reuse_and_sibling() {
    let b = Budget::new(
        Cost {
            objects: 1,
            tables: 3,
            slots: 12,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut store = Slab::<_, 1>::new(Kind::Event);
    let o = store.insert(&b, ()).unwrap();
    let directory = Budget::new(
        Cost {
            tables: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut c = CSpaces::<_, 2, 7>::with_directory(store, &directory, 1).unwrap();
    let rights = R::DERIVE | R::REVOKE | R::WAIT;
    let root = c.grant(0, &b, o, rights).unwrap();
    let a = c.derive(0, &b, root, rights, None).unwrap();
    let mid = c.derive(0, &b, a, rights, None).unwrap();
    let child = c.derive(0, &b, mid, R::WAIT, None).unwrap();
    let mut hooks = Hooks::default();
    hooks.0[0].push(c.lookup(0, mid, Kind::Event, R::WAIT).unwrap());
    c.close(0, mid).unwrap();
    let sibling = c.derive(0, &b, root, R::WAIT, None).unwrap();
    assert_eq!(sibling.slot(), mid.slot());
    for id in [a, child, sibling] {
        let r = c.lookup(0, id, Kind::Event, R::WAIT).unwrap();
        for list in &mut hooks.0 {
            list.push(r)
        }
    }
    assert_eq!(c.revoke(1, a, &mut hooks), Err(Error::Denied));
    assert_eq!(c.revoke(0, child, &mut hooks), Err(Error::Denied));
    assert_eq!(hooks.0[0].len(), 4);
    assert_eq!(c.revoke(0, a, &mut hooks), Ok(1));
    assert_eq!(c.revoke(0, a, &mut hooks), Ok(0));
    assert_eq!(c.close(0, child), Err(Error::Stale));
    assert_eq!(b.used().slots, 3);
    for id in [root, a, sibling] {
        assert!(c.lookup(0, id, Kind::Event, R::WAIT).is_ok())
    }
    for list in &hooks.0 {
        assert_eq!(list.len(), 2)
    }
    assert_eq!(c.revoke(0, root, &mut hooks), Ok(2));
    assert!(hooks.0.iter().all(Vec::is_empty));
    assert_eq!(b.used().slots, 1);
    let fresh = c.derive(0, &b, root, R::WAIT, None).unwrap();
    hooks.0[1].push(c.lookup(0, fresh, Kind::Event, R::WAIT).unwrap());
    c.close(0, fresh).unwrap();
    assert_eq!(c.revoke(0, root, &mut hooks), Ok(0));
    assert!(hooks.0[1].is_empty());
}
