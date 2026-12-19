use quartz_core::mem::{Budget, Cost, table_pages};
use std::hint::black_box;
#[test]
fn user_d8_checked_release_arithmetic() {
    let profile = include_str!("../../../Cargo.toml")
        .split_once("[profile.release]")
        .unwrap()
        .1;
    assert!(
        profile
            .lines()
            .take_while(|l| !l.starts_with('['))
            .any(|l| l.trim() == "overflow-checks = true")
    );
    assert!(std::panic::catch_unwind(|| black_box(u64::MAX) + 1).is_err());
    assert!(table_pages(u64::MAX - 4095, 8192).is_err());
    let b = Budget::new(Cost::pages(u64::MAX), Cost::default()).unwrap();
    let full = b.charge(Cost::pages(u64::MAX)).unwrap();
    assert!(b.charge(Cost::pages(1)).is_err());
    assert_eq!(b.used(), Cost::pages(u64::MAX));
    drop(full);
    assert_eq!(b.used(), Cost::default());
}
