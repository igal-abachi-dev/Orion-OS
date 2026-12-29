use quartz_abi::{Error, ReservedSyscall::*, Syscall, dispatch};
#[test]
fn user_f9_reply_recv_requires_profile_handler() {
    assert_eq!(Syscall::IpcReplyRecv as u64, 81);
    assert_eq!(
        quartz_abi::ReservedSyscall::try_from(81),
        Err(Error::Unsupported)
    );
    assert_eq!(Syscall::try_from(81), Ok(Syscall::IpcReplyRecv));
    assert_eq!(dispatch::<()>(81, 0, |_| None), Err(Error::Unsupported));
    assert_eq!((Syscall::IpcRecv as u64, Syscall::IpcReply as u64), (6, 7));
}
#[test]
fn user_f1_reservations_are_unique_and_inert() {
    let expected = [
        (BudgetCreate, 65),
        (BudgetQuery, 66),
        (AddressSpaceCreate, 67),
        (ThreadSetPriority, 68),
        (CpuQuotaSet, 69),
        (VmoResize, 71),
        (VmoDecommit, 72),
        (ThreadSuspend, 73),
        (ThreadReadRegisters, 74),
        (IpcSend, 75),
        (VcpuCreate, 76),
        (VcpuRun, 77),
        (VcpuReadState, 78),
        (VcpuWriteState, 79),
        (VcpuInjectInterrupt, 80),
    ];
    for (op, number) in expected {
        assert_eq!(op as u64, number);
        assert_eq!(quartz_abi::ReservedSyscall::try_from(number), Ok(op));
        assert_eq!(Syscall::try_from(number), Err(Error::Unsupported));
        assert_eq!(
            dispatch::<()>(number, 0, |_| panic!("reservation reached handler")),
            Err(Error::Unsupported)
        );
    }
    for n in (0..=64).chain([82, u64::MAX]) {
        assert_eq!(
            quartz_abi::ReservedSyscall::try_from(n),
            Err(Error::Unsupported)
        );
    }
    assert_eq!(Syscall::try_from(64), Ok(Syscall::VmoSeal));
}

#[test]
fn user_e10_extensions_cannot_dispatch() {
    for (op, n) in [
        (PagerCreate, 88),
        (VmoCreatePaged, 89),
        (PagerSupply, 90),
        (VmoRestrict, 91),
    ] {
        assert_eq!(op as u64, n);
        assert_eq!(quartz_abi::ReservedSyscall::try_from(n), Ok(op));
        assert_eq!(
            dispatch::<()>(n, 0, |_| panic!("reserved")),
            Err(Error::Unsupported)
        );
    }
    assert_eq!(Syscall::try_from(87), Ok(Syscall::ThreadYield));
    assert_eq!(
        quartz_abi::ReservedSyscall::try_from(87),
        Err(Error::Unsupported)
    );
    assert_eq!(dispatch::<()>(87, 0, |_| None), Err(Error::Unsupported));
    assert_eq!(Error::try_from(16), Ok(Error::NotReady));
    let mut bytes = [0u8; 56];
    bytes[4] = 56;
    assert!(quartz_abi::wire::SysResult::decode(&bytes).is_ok());
    bytes[16] = 16;
    assert_eq!(
        quartz_abi::wire::SysResult::decode(&bytes).err(),
        Some(Error::Invalid)
    );
}

#[test]
fn ipc_b2_object_query_requires_an_installed_handler() {
    assert_eq!(Syscall::try_from(84), Ok(Syscall::ObjectQuery));
    assert_eq!(
        quartz_abi::ReservedSyscall::try_from(84),
        Err(Error::Unsupported)
    );
    assert_eq!(dispatch::<()>(84, 0, |_| None), Err(Error::Unsupported));
}
