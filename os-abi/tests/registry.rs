use quartz_abi::{Rights as R, Syscall::*, *};

#[test]
fn mem_a1_numbers_match_v0() {
    let golden = [
        CapDerive,
        CapGrant,
        CapClose,
        CapRevoke,
        EndpointCreate,
        IpcCall,
        IpcRecv,
        IpcReply,
        EventCreate,
        EventSignal,
        EventWait,
        VmoCreate,
        VmoClone,
        VmMap,
        VmUnmap,
        VmProtect,
        ProcCreate,
        ThreadCreate,
        ThreadStart,
        ThreadExit,
        FutexWait,
        FutexWake,
        IrqBind,
        IrqAck,
        IommuMap,
        DebugLog,
        IommuUnmap,
        TaskStop,
        TaskWait,
        ClockRead,
        DeviceControl,
        FaultReply,
    ];
    for (i, op) in golden.into_iter().enumerate() {
        assert_eq!(op as u64, i as u64);
        assert_eq!(Syscall::try_from(i as u64), Ok(op));
        assert_eq!(
            dispatch(i as u64, 0, |_| None::<Result<(), Error>>),
            Err(Error::Unsupported)
        );
    }
    for (i, error) in [
        Error::Denied,
        Error::Stale,
        Error::Invalid,
        Error::Busy,
        Error::Quota,
        Error::Timeout,
        Error::Cancelled,
        Error::PeerGone,
        Error::Unsupported,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(error as u64, i as u64 + 1);
        assert_eq!(Error::try_from(i as u64 + 1), Ok(error));
    }
    assert_eq!(Error::try_from(0), Err(Error::Invalid));
    assert_eq!(Error::try_from(10), Err(Error::Invalid));
}
#[test]
fn mem_a1_invalid_inputs_never_dispatch() {
    for (op, flags) in [(32, 0), (u64::MAX, 0), (1 << 32, 0), (12, 1), (31, 1 << 63)] {
        let r: Result<(), _> = dispatch(op, flags, |_| panic!("dispatched unchecked input"));
        assert!(r.is_err());
    }
    assert_eq!(dispatch(25, 0, |op| Some(Ok(op))), Ok(DebugLog));
}
#[test]
fn mem_a1_rights_are_typed_and_monotone() {
    for (bit, right) in [
        R::READ,
        R::WRITE,
        R::EXECUTE,
        R::MAP,
        R::DERIVE,
        R::GRANT,
        R::REVOKE,
        R::CALL,
        R::RECEIVE,
        R::SIGNAL,
        R::WAIT,
        R::MANAGE,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(right.bits(), 1 << bit);
        assert_eq!(R::NONE.require(right), Err(Error::Denied));
        assert_eq!(R::decode(Kind::Vmo, 1 << (12 + bit)), Err(Error::Invalid));
    }
    assert_eq!(
        R::decode(Kind::Endpoint, R::READ.bits()),
        Err(Error::Denied)
    );
    assert_eq!(R::decode(Kind::Vmo, R::CALL.bits()), Err(Error::Denied));
    assert_eq!(R::decode(Kind::Event, 1 << 63), Err(Error::Invalid));
    let parent = R::READ | R::DERIVE;
    assert_eq!(parent.derive(Kind::Vmo, R::READ), Ok(R::READ));
    assert_eq!(parent.derive(Kind::Vmo, R::WRITE), Err(Error::Denied));
    assert_eq!(parent.derive(Kind::Event, R::READ), Err(Error::Denied));
    assert_eq!(R::READ.derive(Kind::Vmo, R::READ), Err(Error::Denied));
}

#[test]
fn user_g8_retired_proc_create_never_dispatches() {
    assert_eq!(ProcCreate as u64, 16);
    assert_eq!(dispatch(16, 0, |_| Some(Ok(42))), Err(Error::Unsupported));
}

#[test]
fn ipc_a3_checked_time_samples() {
    use quartz_abi::time::sample;
    assert_eq!(sample(|_| 0), None);
    let stable = |i: usize| [4, 10][i];
    assert_eq!(quartz_abi::time::after(9, stable), Some(10));
    assert_eq!(quartz_abi::time::after(10, stable), None);
    assert_eq!(quartz_abi::time::after(11, stable), None);
    let mut reads = 0;
    assert_eq!(
        sample(|_| {
            reads += 1;
            1
        }),
        None
    );
    assert_eq!(reads, 3);
    let mut words = [2, 17, 4, 4, 21, 4].into_iter();
    assert_eq!(sample(|_| words.next().unwrap()), Some(21));
    for n in [70, 85, 86] {
        assert!(quartz_abi::Syscall::try_from(n).is_ok());
        assert_eq!(
            quartz_abi::ReservedSyscall::try_from(n),
            Err(Error::Unsupported)
        );
        assert_eq!(dispatch::<()>(n, 0, |_| None), Err(Error::Unsupported));
    }
}

#[test]
fn ops_a5_inspect_is_separate_from_management() {
    assert_eq!(R::INSPECT.bits(), 1 << 12);
    assert_eq!(R::decode(Kind::Debug, R::INSPECT.bits()), Ok(R::INSPECT));
    assert_eq!(R::INSPECT.require(R::MANAGE), Err(Error::Denied));
    assert_eq!(R::MANAGE.require(R::INSPECT), Err(Error::Denied));
    assert!(R::decode(Kind::Thread, R::INSPECT.bits()).is_err());
    assert!(R::decode(Kind::Debug, (R::WRITE | R::INSPECT).bits()).is_err());
}
