use core::mem::{offset_of, size_of};
use quartz_boot::*;

#[test]
fn boot_a1_layout() {
    assert_eq!(size_of::<Requests>(), 344);
    assert_eq!(offset_of!(Requests, flags), 336);
    assert_eq!(offset_of!(Requests, modules), 144);
    assert_eq!(offset_of!(Requests, display), 192);
    assert_eq!(size_of::<Framebuffer>(), 40);
    assert_eq!(offset_of!(Framebuffer, pitch), 24);
    assert_eq!(offset_of!(Framebuffer, channels), 33);
    assert_eq!(size_of::<Request>(), 48);
    assert_eq!(offset_of!(Request, response), 40);
    assert_eq!(size_of::<BootInfo>(), 128);
    assert_eq!(offset_of!(BootInfo, direct_map), 8);
    assert_eq!(offset_of!(BootInfo, kernel), 16);
    assert_eq!(offset_of!(BootInfo, archive), 32);
    assert_eq!(offset_of!(BootInfo, platform), 48);
    assert_eq!(offset_of!(BootInfo, framebuffer), 64);
    assert_eq!(offset_of!(BootInfo, ranges), 104);
    assert_eq!(offset_of!(BootInfo, cpus), 112);
    assert_eq!(offset_of!(BootInfo, range_count), 120);
}
#[test]
fn boot_a1_reject_before_response_access() {
    for tag in [BASE, [BASE[0], 4, 0], [BASE[0], 5, 1], [0, 5, 0]] {
        assert_eq!(
            negotiate(tag, || panic!("early access")),
            Err(UnsupportedRevision)
        );
    }
    assert_eq!(negotiate([BASE[0], 5, 0], || 7), Ok(7));
}
