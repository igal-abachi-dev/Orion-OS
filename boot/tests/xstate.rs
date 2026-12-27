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

#[test]
fn user_g3_reject_incompatible_cpu_and_changed_live_controls() {
    ipc_a1_xstate_profiles_and_migration();
    let avx = Layout::detect(|leaf, sub| match (leaf, sub) {
        (0, _) => [13, 0, 0, 0],
        (1, _) => [0, 0, 0x14000000, 0x07000001],
        (13, 0) => [7, 832, 832, 0],
        (13, 2) => [256, 576, 0, 0],
        _ => [0; 4],
    })
    .unwrap();
    let sse = Layout::detect(|leaf, _| match leaf {
        0 => [13, 0, 0, 0],
        1 => [0, 0, 1 << 26, 0x07000001],
        13 => [3, 576, 576, 0],
        _ => [0; 4],
    })
    .unwrap();
    assert!(avx.can_restore(Some(avx), 0x40600, || 7));
    assert!(!avx.can_restore(None, 0x40600, || panic!("no local XSAVE")));
    assert!(!avx.can_restore(Some(sse), 0x40600, || panic!("incompatible CPU")));
    for bit in [9, 10, 18] {
        assert!(!avx.can_restore(Some(avx), 0x40600 ^ (1 << bit), || panic!(
            "missing control"
        )));
    }
    for bits in 0..64 {
        assert!(!avx.can_restore(Some(avx), 0x40600, || 7 ^ (1u64 << bits)));
        assert!(!avx.compatible(avx, 7 ^ (1u64 << bits), 832));
    }
}

#[test]
fn user_g4_shared_root_requires_qualified_cpu() {
    use quartz_boot::speculation::{Vendor, shared_root_allowed};
    let forbidden = || panic!("unadvertised MSR");
    for family in [0x17, 0x19, 0x1a] {
        let signature = ((family - 15) << 20) | (15 << 8);
        assert!(shared_root_allowed(Vendor::Amd, signature, 0, forbidden));
        assert!(!shared_root_allowed(
            Vendor::Other,
            signature,
            u32::MAX,
            forbidden
        ));
    }
    for signature in [0, 0x0700, 0x0f00, 0x0c00_0f00, u32::MAX] {
        assert!(!shared_root_allowed(
            Vendor::Amd,
            signature,
            u32::MAX,
            forbidden
        ));
    }
    assert!(!shared_root_allowed(
        Vendor::Intel,
        0,
        !(1 << 29),
        forbidden
    ));
    assert!(!shared_root_allowed(Vendor::Intel, 0, 1 << 29, || !1));
    assert!(shared_root_allowed(Vendor::Intel, 0, 1 << 29, || 1));
}
