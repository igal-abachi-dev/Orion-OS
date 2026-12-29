use super::*;

#[test]
fn ipc_b1_denials_survive_unrelated_poll_pressure() {
    let mut d = Diagnostics::<2>::new(7, 0);
    let first = d.subject();
    let peer = d.subject();
    d.failure(first, Syscall::TaskStop as u64, Error::Denied, 3);
    for t in 4..104 {
        d.failure(peer, Syscall::TaskWait as u64, Error::Busy, t);
    }
    assert_eq!(d.dropped(), 99);
    assert_eq!(d.count(Some(Syscall::TaskWait), Error::Busy), 100);
    let denial = Record::decode(&d.latest_denial(Syscall::TaskStop).unwrap()).unwrap();
    assert_eq!(denial.subject, first);
    assert_eq!(denial.tick, 3);
    assert!(d.latest_denial(Syscall::TaskWait).is_none());
}

#[test]
fn ops_a1_wrap_keeps_order_and_denial_counts() {
    let mut d = Diagnostics::<3>::new(0x1234, 7);
    let first = d.subject();
    let second = d.subject();
    assert_ne!(first, second);
    for tick in 1..=8 {
        d.failure(first, Syscall::DeviceControl as u64, Error::Denied, tick);
    }
    d.failure(second, Syscall::DeviceControl as u64, Error::Stale, 9);
    assert_eq!(d.count(Some(Syscall::DeviceControl), Error::Denied), 8);
    assert_eq!(d.count(Some(Syscall::DeviceControl), Error::Stale), 1);
    assert_eq!(d.count(Some(Syscall::TaskStop), Error::Denied), 0);
    assert_eq!(d.dropped(), 6);
    let mut records = d.records();
    for tick in 7..=9 {
        let bytes = records.next().unwrap();
        let record = Record::decode(&bytes).unwrap();
        assert_eq!(record.tick, tick);
        assert_eq!(record.build, 0x1234);
        assert_eq!(record.cpu, 7);
        assert_eq!(record.subject, if tick == 9 { second } else { first });
        assert_eq!(record.operation, Some(Syscall::DeviceControl));
        assert_eq!(
            record.reason,
            if tick == 9 {
                Error::Stale
            } else {
                Error::Denied
            }
        );
    }
    assert!(records.next().is_none());
}
#[test]
fn ops_a1_unknown_operation_cannot_carry_user_bytes() {
    let mut d = Diagnostics::<4>::new(1, 0);
    let id = d.subject();
    for raw in [
        *b"lab-pass",
        *b"USERDATA",
        0xffff800012345678u64.to_le_bytes(),
        71u64.to_le_bytes(),
    ] {
        d.failure(id, u64::from_le_bytes(raw), Error::Unsupported, 3);
    }
    assert_eq!(d.count(None, Error::Unsupported), 4);
    let mut records = d.records();
    let bytes = records.next().unwrap();
    assert_eq!(bytes.len(), 32);
    assert_eq!(Record::decode(&bytes).unwrap().operation, None);
    // Vary all attacker-controlled bytes. Even the encoded output is identical.
    assert!(records.all(|r| r == bytes));
    assert_eq!(&bytes[..8], &[1, 1, 0, 0, 255, 255, 9, 0]);
    assert!(Record::decode(&bytes[..31]).is_none());
    for (offset, value) in [(0, 2), (1, 2), (4, 19), (6, 0), (7, 1)] {
        let mut corrupt = bytes;
        corrupt[offset] = value;
        assert!(Record::decode(&corrupt).is_none());
    }
}

#[test]
fn ops_a1_zero_capacity_and_saturation_are_nonblocking() {
    let mut d = Diagnostics::<0>::new(1, 0);
    let id = d.subject();
    d.counts[32][0] = u32::MAX;
    d.dropped = u64::MAX;
    d.failure(id, Syscall::VmoSeal as u64, Error::Denied, 4);
    assert_eq!(d.count(Some(Syscall::VmoSeal), Error::Denied), u32::MAX);
    assert_eq!(d.dropped(), u64::MAX);
    assert!(d.records().next().is_none());
}

#[test]
fn user_e4_trace_extensions_are_distinct() {
    let mut d = Diagnostics::<0>::new(1, 0);
    let id = d.subject();
    for op in [Syscall::ProcCreateEmpty, Syscall::ProcLoad] {
        d.failure(id, op as u64, Error::Invalid, 0);
        assert_eq!(d.count(Some(op), Error::Invalid), 1);
    }
    assert_eq!(d.count(None, Error::Invalid), 0);
}

#[test]
fn user_e10_sparse_reason_is_distinct_and_saturates() {
    let mut d = Diagnostics::<1>::new(1, 0);
    let id = d.subject();
    d.counts[28][9] = u32::MAX;
    d.failure(id, Syscall::TaskWait as u64, Error::NotReady, 4);
    assert_eq!(d.count(Some(Syscall::TaskWait), Error::NotReady), u32::MAX);
    assert_eq!(d.count(Some(Syscall::TaskWait), Error::Busy), 0);
    assert_eq!(
        Record::decode(&d.records().next().unwrap()).unwrap().reason,
        Error::NotReady
    );
}
