use quartz_boot::{Framebuffer, Phys, Region, display::render};
#[test]
fn boot_c5_odd_pitch_and_guards() {
    let f = Framebuffer {
        memory: Region {
            base: Phys(0),
            bytes: 1025 * 48,
        },
        width: 256,
        height: 48,
        pitch: 1025,
        bpp: 32,
        channels: [8, 16, 8, 8, 8, 0],
        reserved: 0,
    };
    let mut bytes = [0xcd; 1025 * 48 + 2];
    assert!(render(Some(f), |p, b| bytes[p + 1] = b));
    assert_eq!(bytes[0], 0xcd);
    assert_eq!(bytes[bytes.len() - 1], 0xcd);
    for i in 1..=48 {
        assert_eq!(bytes[i * 1025], 0xcd);
    }
    for bad in [
        None,
        Some(Framebuffer { bpp: 15, ..f }),
        Some(Framebuffer { pitch: 1023, ..f }),
    ] {
        assert!(!render(bad, |_, _| panic!("unexpected write")));
    }
}
