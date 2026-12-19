use quartz_abi::{
    CapId, Error, Rights as R,
    task::{FAULT, STOPPED},
};
use quartz_core::task::{Death, Lifecycle};
const BOSS: R = R::MANAGE;
fn fault() -> Death {
    Death::Fault {
        vector: 14,
        address: 0x5ffeffff,
        error: 4,
    }
}
#[test]
fn user_c4_suspended_stop_and_wait_are_authorized() {
    let mut t = Lifecycle::default();
    assert_eq!(t.wait(R::NONE), Err(Error::Denied));
    assert_eq!(t.wait(R::WAIT), Err(Error::Busy));
    assert_eq!(t.stop(R::WAIT), Err(Error::Denied));
    t.stop(BOSS).unwrap();
    assert_eq!(t.start(BOSS), Err(Error::Busy));
    assert_eq!(t.stop(BOSS), Err(Error::Stale));
    for _ in 0..2 {
        assert_eq!(t.wait(R::WAIT), Ok([STOPPED, 0, 0, 0]));
    }
}
#[test]
fn user_c4_fault_token_is_single_use_and_caller_limited() {
    let id = CapId::new(3, 9).unwrap();
    let mut t = Lifecycle::default();
    t.start(BOSS).unwrap();
    t.finish(fault(), Some(id)).unwrap();
    assert!(!t.terminal());
    assert_eq!(t.start(BOSS), Err(Error::Busy));
    assert_eq!(t.wait(R::WAIT).unwrap()[3], 0);
    assert_eq!(
        t.wait(BOSS | R::WAIT),
        Ok([FAULT + 14, 0x5ffeffff, 4, id.raw()])
    );
    assert_eq!(
        t.reply(CapId::new(3, 8).unwrap(), R::CALL),
        Err(Error::Stale)
    );
    assert_eq!(t.reply(id, R::WAIT), Err(Error::Denied));
    t.reply(id, R::CALL).unwrap();
    assert!(t.terminal());
    assert_eq!(t.reply(id, R::CALL), Err(Error::Stale));
    assert_eq!(t.wait(R::WAIT), Ok([FAULT + 14, 0x5ffeffff, 4, 0]));
}
#[test]
fn user_c4_unsupervised_fault_and_exit_have_disjoint_reasons() {
    for (death, code) in [
        (fault(), FAULT + 14),
        (Death::Exit(u32::MAX), u32::MAX as u64),
        (Death::Exit(0), 0),
    ] {
        let mut t = Lifecycle::default();
        assert_eq!(t.finish(death, None), Err(Error::Busy));
        assert_eq!(t.start(R::WAIT), Err(Error::Denied));
        t.start(BOSS).unwrap();
        t.finish(death, None).unwrap();
        assert!(t.terminal());
        assert_eq!(t.wait(R::WAIT).unwrap()[0], code);
        assert!(t.finish(death, None).is_err());
    }
}
#[test]
fn user_c4_dropping_reply_preserves_fault_reason() {
    let mut t = Lifecycle::default();
    t.start(BOSS).unwrap();
    t.finish(fault(), Some(CapId::new(0, 1).unwrap())).unwrap();
    t.stop(BOSS).unwrap();
    assert!(t.terminal());
    assert_eq!(t.wait(R::WAIT).unwrap(), [FAULT + 14, 0x5ffeffff, 4, 0]);
}
