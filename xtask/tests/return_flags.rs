#[path = "../../kernel/hal/x86_64/src/traps/frame.rs"]
mod frame;
use frame::Frame;

#[test]
fn ipc_a2_normalize_only_captured_user_flags() {
    let mut f = Frame::new(4096, 8192, 1, 2);
    assert_eq!(f.args(), [1, 2, 0, 0, 0, 0]);
    for flags in [0x10206, 0x10202, 0x250302, 0x250702] {
        f.flags = flags;
        assert!(!f.valid());
        f.normalize_captured();
        assert_eq!(f.flags, flags & 0xed7);
        assert!(f.valid());
    }
    for bit in [12, 13, 14, 17, 19, 20, 22, 63] {
        f.flags = 0x250302 | (1 << bit);
        f.normalize_captured();
        assert!(!f.valid());
    }
}
