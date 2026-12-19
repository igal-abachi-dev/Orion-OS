#[test]
fn user_d5_charge_per_table_not_per_leaf() {
    use quartz_core::mem::table_pages;
    assert_eq!(table_pages(1 << 30, 1 << 30).unwrap(), 514);
    assert_eq!(table_pages((1 << 39) - 4096, 8192).unwrap(), 6);
    assert_eq!(table_pages(4096, 4096).unwrap(), 3);
    assert!(table_pages(u64::MAX - 4095, 8192).is_err());
}
use quartz_core::{
    hal::Frame,
    mem::{Bitmap, ram_leaves},
};
#[test]
fn user_d5_32gib_with_hole_and_unaligned_edges() {
    let h = 0xffff800000000000;
    let big = 2 << 20;
    let gib = 1u64 << 30;
    let base = 4 * gib + 4096;
    let end = 33 * gib - 4096;
    let mut cursor = base;
    let mut large = 0;
    for (p, len) in ram_leaves(h, base, end).unwrap() {
        assert_eq!(p, cursor);
        if len == big {
            assert_eq!(p % big, 0);
            large += 1;
        } else {
            assert_eq!(len, 4096);
        }
        cursor += len;
    }
    assert_eq!(cursor, end);
    assert_eq!(large, 29 * 512 - 2);
    assert!(ram_leaves(h, 0, 4097).is_err());
    assert!(ram_leaves(h, 4096, 0).is_err());
    assert!(ram_leaves(u64::MAX - 4095, 0, 8192).is_err());
    assert!(
        ram_leaves(h + 4096, big, 2 * big)
            .unwrap()
            .all(|(_, len)| len == 4096)
    );
    let mut storage = vec![0; Bitmap::words_for(end).unwrap()];
    let bytes = storage.len() as u64 * 8;
    assert!(bytes > 2 << 20);
    let bitmap = Bitmap::seed(
        &mut storage,
        Frame::from_address(base).unwrap(),
        &[(0, 3 * gib), (base, end - base)],
    )
    .unwrap();
    assert_eq!(
        bitmap.remaining(),
        (3 * gib + end - base) / 4096 - bytes.div_ceil(4096)
    );
}
