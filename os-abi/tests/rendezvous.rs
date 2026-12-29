use quartz_abi::{Error, Syscall, ipc::*};
#[test]
fn ipc_b1_snapshot_bounds_and_mode_are_unambiguous() {
    assert_eq!(Syscall::try_from(81), Ok(Syscall::IpcReplyRecv));
    assert_eq!(deadline(u64::MAX, false), Ok(u64::MAX));
    assert_eq!(deadline(MODE, false), Err(Error::Invalid));
    assert_eq!(deadline(MODE - 1, true), Err(Error::Invalid));
    assert_eq!(deadline(0, true), Ok(MODE));
    let mut b = [0u8; 16];
    b[0] = 1;
    b[2..4].copy_from_slice(&3072u16.to_le_bytes());
    b[4..6].copy_from_slice(&1024u16.to_le_bytes());
    b[6..8].copy_from_slice(&1024u16.to_le_bytes());
    assert_eq!(Header::decode(b).unwrap().length, 1024);
    for (i, v) in [(0, 0), (1, 1), (2, 1), (4, 1), (6, 1), (8, 1), (15, 1)] {
        let mut bad = b;
        bad[i] = v;
        assert_eq!(Header::decode(bad), Err(Error::Invalid));
    }
    b[2..4].fill(0);
    assert_eq!(Header::decode(b), Err(Error::Invalid));
}
