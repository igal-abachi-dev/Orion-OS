use quartz_core::{elf::*, hal::Access};
fn fixture() -> Vec<u8> {
    let mut f = vec![0; 0x2008];
    f[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    for (i, v) in [(16, 2u16), (18, 62), (20, 1), (52, 64), (54, 56), (56, 2)] {
        f[i..i + 2].copy_from_slice(&v.to_le_bytes());
    }
    put(&mut f, 24, 0x400000);
    put(&mut f, 32, 64);
    for (p, flags, va, off, mem) in [(64, 5, 0x400000, 4096, 8), (120, 6, 0x401000, 8192, 4128)] {
        for (at, v) in [
            (0, 1 | (flags << 32)),
            (8, off),
            (16, va),
            (24, va),
            (32, 8),
            (40, mem),
            (48, 4096),
        ] {
            put(&mut f, p + at, v)
        }
    }
    f[4096] = 0xcc;
    f
}
fn put(data: &mut [u8], i: usize, v: u64) {
    data[i..i + 8].copy_from_slice(&v.to_le_bytes())
}
#[test]
fn user_b1_two_segments_and_zero_fill() {
    let f = fixture();
    let p = plan(&f, Machine::X86_64).unwrap();
    assert_eq!(p.entry, 0x400000);
    let s = p.segments();
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].access, Access::ReadExecute);
    assert_eq!(s[0].data[0], 0xcc);
    assert_eq!(s[1].access, Access::ReadWrite);
    assert_eq!(s[1].zero_fill(), 4120);
    assert_eq!(s[1].pages(), 2);
    assert!(plan(&f, Machine::Aarch64).is_err());
}
#[test]
fn user_b1_arm_entry_is_one_complete_aligned_instruction() {
    let mut f = fixture();
    f[18] = 183;
    for pc in [0x400001, 0x400007] {
        put(&mut f, 24, pc);
        assert!(plan(&f, Machine::Aarch64).is_err());
    }
    put(&mut f, 24, 0x400004);
    assert!(plan(&f, Machine::Aarch64).is_ok());
    put(&mut f, 96, 7);
    assert!(plan(&f, Machine::Aarch64).is_err());
}
#[test]
fn user_b1_truncation_and_header_corruption() {
    let f = fixture();
    for n in 0..f.len() {
        assert!(plan(&f[..n], Machine::X86_64).is_err(), "{n}")
    }
    for i in [0, 4, 5, 6, 16, 18, 20, 32, 52, 54, 56] {
        let mut bad = f.clone();
        bad[i] ^= 0xff;
        assert!(plan(&bad, Machine::X86_64).is_err(), "{i}")
    }
}
#[test]
fn user_b1_reject_privilege_overlap_and_dynamic() {
    for (at, value) in [
        (24, 0x401000),
        (24, 0x400008),
        (24, 0xffff800000000000),
        (64, 1 | (7 << 32)),
        (64, 1 | (1 << 32)),
        (120, 2),
        (120, 3),
        (120, 7),
        (120, 0x6474e551 | (7 << 32)),
        (128, u64::MAX),
        (128, 8191),
        (136, 0),
        (136, 0x400000),
        (136, 1 << 47),
        (136, u64::MAX - 4095),
        (152, 4129),
        (160, u64::MAX),
        (168, 3),
        (168, 8192),
    ] {
        let mut f = fixture();
        put(&mut f, at, value);
        assert!(plan(&f, Machine::X86_64).is_err(), "{at} {value}");
    }
}
