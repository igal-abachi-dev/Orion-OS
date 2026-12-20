use quartz_abi::{Error, ReservedSyscall::*, Syscall, dispatch};
#[test]
fn user_f9_reply_recv_is_reserved_only() {
    assert_eq!(IpcReplyRecv as u64, 81);
    assert_eq!(quartz_abi::ReservedSyscall::try_from(81), Ok(IpcReplyRecv));
    assert_eq!(Syscall::try_from(81), Err(Error::Unsupported));
    assert_eq!(
        dispatch::<()>(81, 0, |_| panic!("unexpected IPC handler")),
        Err(Error::Unsupported)
    );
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
        (WaitMany, 70),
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
        (IpcReplyRecv, 81),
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
