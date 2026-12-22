use quartz_boot::xstate::Layout;

#[test]
fn ipc_a1_xstate_profiles_and_migration() {
    for vendor in [*b"GenuineIntel", *b"AuthenticAMD"] {
        let detect = |flags: u32, mask: u32, offset: u32, bytes: u32| {
            Layout::detect(|leaf, sub| match (leaf, sub) {
                (0, _) => [
                    13,
                    u32::from_le_bytes(vendor[..4].try_into().unwrap()),
                    u32::from_le_bytes(vendor[8..].try_into().unwrap()),
                    u32::from_le_bytes(vendor[4..8].try_into().unwrap()),
                ],
                (1, _) => [0, 0, flags, 0x07000001],
                (13, 0) => [mask, 0, bytes, 0],
                (13, 2) => [256, offset, 0, 0],
                _ => [0; 4],
            })
        };
        let avx = detect(0x14000000, u32::MAX, 576, 12000).unwrap();
        assert_eq!((avx.mask(), avx.bytes()), (7, 832));
        let sse = detect(1 << 26, 3, 0, 576).unwrap();
        assert_eq!((sse.mask(), sse.bytes()), (3, 576));
        assert!(avx.compatible(avx, 7, 832));
        assert!(!avx.compatible(sse, 3, 576));
        assert!(!sse.compatible(avx, 7, 832));
        assert!(!avx.compatible(avx, 0xe7, 832));
        assert!(!avx.compatible(avx, 7, 831));
        assert!(detect(0, 7, 576, 832).is_none());
        assert!(detect(1 << 26, 1, 576, 832).is_none());
        assert!(detect(0x14000000, 7, 640, 832).is_none());
        assert!(detect(0x14000000, 7, 576, 831).is_none());
    }
}
