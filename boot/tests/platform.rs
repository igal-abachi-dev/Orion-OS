use quartz_boot::{platform::*, *};
const MEM: Region = Region {
    base: Phys(4096),
    bytes: 4096,
};
#[test]
fn boot_a4_no_graphics_and_bounded_records() {
    let cpu = Cpu {
        hardware_id: 4,
        processor_id: 0,
        record: MEM,
    };
    let m = Module {
        memory: MEM,
        available: 4096,
    };
    let p = Platform::copy(&[m], &[cpu], None, None).unwrap();
    assert_eq!(p.cpus(), [cpu]);
    assert_eq!(p.modules(), [MEM]);
    assert!(p.display.is_none());
    assert!(Platform::copy(&[Module { available: 32, ..m }], &[], None, None).is_err());
    assert!(Platform::copy(&[m; 17], &[], None, None).is_err());
    let alias = Cpu {
        hardware_id: 5,
        processor_id: 1,
        record: Region {
            base: Phys(4104),
            bytes: 32,
        },
    };
    assert!(Platform::copy(&[], &[cpu, alias], None, None).is_err());
    assert!(Platform::copy(&[], &[cpu, cpu], None, None).is_err());
    assert!(Platform::copy(&[], &[cpu; 65], None, None).is_err());
    assert_eq!(classify(b"RSD PTR "), Some(Kind::Acpi));
    assert_eq!(classify(&[0xd0, 0x0d, 0xfe, 0xed]), Some(Kind::Fdt));
    assert_eq!(classify(b"RSD"), None);
}
#[test]
fn boot_a4_display_validation() {
    let f = Framebuffer {
        memory: MEM,
        width: 16,
        height: 2,
        pitch: 64,
        bpp: 32,
        channels: [8, 16, 8, 8, 8, 0],
        reserved: 0,
    };
    assert!(f.validate().is_ok());
    for invalid in [
        Framebuffer {
            pitch: u64::MAX,
            ..f
        },
        Framebuffer { pitch: 63, ..f },
        Framebuffer {
            channels: [8, 0, 8, 1, 8, 8],
            ..f
        },
        Framebuffer {
            channels: [8, 32, 8, 1, 8, 8],
            ..f
        },
        Framebuffer { height: 100, ..f },
    ] {
        assert!(invalid.validate().is_err());
    }
}
