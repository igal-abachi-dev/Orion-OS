//! Linked only into the isolated host test crate by xtask/tests/guards.rs.
use super::*;
use crate::{cap::CSpaces, return_frame::Frame as ReturnFrame};
use quartz_abi::Kind;

fn seed() -> u64 {
    env!("ORION_TEST_SEED").parse().unwrap()
}
#[test]
fn user_f5_wx() {
    let payer=Budget::new(Cost{tables:8,pinned:1,..Cost::default()},Cost::default()).unwrap();
 let mut aliases = Aliases::<2>::new();
    let mut h = Mock::default();
    let page = |va| Page::from_address(va).unwrap();
    let mapping = |access| Mapping {
        access,
        frame: Frame::from_address(4096 * (1 + seed() % 512)).unwrap(),
        user: true,
    };
    aliases
        .map(&payer,&mut h, S, page(A), mapping(Access::ReadWrite))
        .unwrap();
    assert_eq!(
        aliases.map(&payer,&mut h, S, page(A + 4096), mapping(Access::ReadExecute)),
        Err(Error::Denied),
        "guard:wx"
    );
    assert_eq!(h.leaves.len(), 1);
    aliases.unmap(&mut h, S, page(A)).unwrap();
    aliases
        .map(&payer,&mut h, S, page(A), mapping(Access::ReadExecute))
        .unwrap();
    assert_eq!(
        aliases.map(&payer,&mut h, S, page(A + 4096), mapping(Access::ReadWrite)),
        Err(Error::Denied),
        "guard:wx"
    );
    assert_eq!(h.leaves.len(), 1);
}
#[test]
fn user_f5_budget() {
    let b = Budget::new(Cost::pages(2), Cost::default()).unwrap();
    let first = b.charge(Cost::pages(1)).unwrap();
    assert!(
        matches!(b.charge(Cost::pages(2)), Err(Error::Quota)),
        "guard:budget"
    );
    drop(first);
    assert_eq!(b.used(), Cost::default());
}
#[test]
fn user_f5_generation() {
    let b = Budget::new(
        Cost {
            slots: 1,
            objects: 1,
            tables: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut slab = Slab::<_, 1>::new(Kind::Event);
    let id = slab.insert(&b, ()).unwrap();
    let directory=Budget::new(Cost{tables:1,..Cost::default()},Cost::default()).unwrap();
    let mut caps = CSpaces::<_, 1, 1>::with_directory(slab,&directory,1).unwrap();
    let old = caps.grant(0, &b, id, R::WAIT).unwrap();
    caps.close(0, old).unwrap();
    let live = caps.grant(0, &b, id, R::WAIT).unwrap();
    assert_eq!(old.slot(), live.slot());
    assert!(caps.inspect(0, live).is_ok());
    assert_eq!(caps.inspect(0, old), Err(Error::Stale), "guard:generation");
}
#[test]
fn user_f5_permission() {
    fixture(2, Mock::default(), |m, g, b| {
        m.protect(g, A, 8192, Access::Read).unwrap();
        assert_eq!(
            m.copy(b, S, A, Buffer::ToUser(&[7])),
            Err(Error::Denied),
            "guard:permission"
        );
        assert_eq!(m.platform().calls, 0);
    });
}
#[test]
fn user_f5_verify() {
    fixture(
        2,
        Mock {
            bad: Some(A + 4096),
            ..Mock::default()
        },
        |m, _, b| {
            assert_eq!(
                m.copy(b, S, A + 4095, Buffer::ToUser(&[7, 9])),
                Err(Error::Denied),
                "guard:verify"
            );
            assert_eq!(m.platform().calls, 0);
        },
    );
}
#[test]
fn user_f5_entry() {
    let base = A + (seed() % 64) * 4096;
    let f = ReturnFrame::new(base, base + 4096, 0, 0);
    assert!(f.valid());
    for bad in [
        ReturnFrame { pc: 1 << 47, ..f },
        ReturnFrame { sp: 0, ..f },
        ReturnFrame { flags: 0, ..f },
        ReturnFrame { cs: 8, ..f },
        ReturnFrame { ss: 16, ..f },
        ReturnFrame {
            flags: f.flags | 0x3000,
            ..f
        },
    ] {
        assert!(!bad.valid(), "guard:entry");
    }
}
