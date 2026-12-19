use quartz_boot::{memory::*, *};
const H: Virt = Virt(0xffff800000000000);
fn r(base: u64, bytes: u64) -> Region {
    Region {
        base: Phys(base),
        bytes,
    }
}
#[test]
fn boot_a3_sort_merge_and_exclude_partial_pages() {
    let ram = [r(1 << 32, 8192), r(4096, 32768), r(1, 10000), r(4096, 8192)];
    let reserved = [r(8193, 1), r(16383, 2), r(20480, 4096), r(22000, 3000)];
    let mut out = [Region::default(); 4];
    let spans = normalize(&ram, &reserved, H, &mut out).unwrap();
    assert_eq!(spans, [r(4096, 4096), r(28672, 8192), r(1 << 32, 8192)]);
    assert!(normalize(&ram, &reserved, H, &mut out[..2]).is_err());
}
#[test]
fn boot_a3_arithmetic_and_holes() {
    let mut out = [Region::default(); 3];
    for bad in [r(1, 0), r(u64::MAX, 2), r(1 << 47, 4096)] {
        assert!(normalize(&[bad], &[], H, &mut out).is_err());
    }
    assert!(normalize(&[], &[r(u64::MAX, 1)], H, &mut out).is_err());
    assert!(normalize(&[r(0, 4096)], &[], Virt(123), &mut out).is_err());
    assert_eq!(
        normalize(&[r(0, 4095), r(4096, 4096)], &[], H, &mut out).unwrap(),
        [r(4096, 4096)]
    );
}
