use quartz_abi::Error;
use quartz_core::{hal::*, mem::*, vm::Aliases};

fn budget(tables: u64) -> Budget<'static> {
    Budget::new(
        Cost {
            tables,
            pinned: 64,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap()
}
#[test]
fn user_e9_dma_pages_refuse_wrong_payer_and_rollback() {
    let a = budget(1);
    let b = budget(0);
    let mut aliases = Aliases::<64>::new();
    let f = Frame::from_address(4096).unwrap();
    aliases.dma_write(&a, f).unwrap();
    assert_eq!(a.used().tables, 1);
    assert_eq!(a.used().pinned, 1);
    assert_eq!(aliases.dma_write(&b, f), Err(Error::Quota));
    assert_eq!(aliases.dma_end(&b, f), Err(Error::Stale));
    assert_eq!(b.used(), Cost::default());
    assert_eq!(aliases.counts(f), (0, 0, 1));
    aliases.dma_end(&a, f).unwrap();
    assert_eq!(a.used(), Cost::default());
}

#[test]
fn user_e9_only_reviewed_storage_sites() {
    fn scan(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        for path in std::fs::read_dir(dir).unwrap().map(|p| p.unwrap().path()) {
            if path.is_dir() {
                scan(&path, files)
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![];
    scan(&root, &mut files);
    let mut sites = vec![];
    for path in files {
        let name = path
            .strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        if name == "vm/usercopy_tests.rs" {
            continue;
        }
        let source = std::fs::read_to_string(path).unwrap();
        for token in [
            "Box<",
            ".extend(",
            ".extend_from_slice(",
            ".resize(",
            ".to_owned(",
            "alloc::format!",
            "Box::",
            "vec![",
            "vec!(",
            ".collect(",
            ".collect::<",
            ".to_vec(",
            ".reserve(",
            ".reserve_exact(",
            ".try_reserve(",
            "Vec::with_capacity",
            "Vec::from(",
            "alloc::collections",
            "alloc::sync",
            "alloc::rc",
        ] {
            assert!(
                !source.contains(token),
                "review allocation {token} in {name}"
            );
        }
        for token in [
            ".try_reserve_exact(",
            "::reserve(",
            ".vacant(",
            ".push(",
            ".resize_with(",
            "use alloc::",
            "alloc::vec::Vec::new(",
        ] {
            for _ in source.match_indices(token) {
                sites.push((name.clone(), token))
            }
        }
    }
    sites.sort();
    let expected = [
        ("cap/mod.rs", ".push("),
        ("cap/mod.rs", ".resize_with("),
        ("cap/mod.rs", "::reserve("),
        ("cap/mod.rs", "::reserve("),
        ("cap/mod.rs", "use alloc::"),
        ("cap/tree.rs", "alloc::vec::Vec::new("),
        ("mem/budget.rs", ".push("),
        ("mem/budget.rs", "::reserve("),
        ("mem/budget.rs", "use alloc::"),
        // Every packed block is allocated once, through the same charged
        // reservation, then linked by moving the owning one-element Vec.
        ("mem/index.rs", ".push("),
        ("mem/index.rs", "::reserve("),
        ("mem/index.rs", "use alloc::"),
        ("mem/mod.rs", ".push("), // lab-only 129-page arena readback
        ("mem/mod.rs", ".try_reserve_exact("),
        ("mem/mod.rs", "use alloc::"),
        ("trace/mod.rs", ".push("), // fixed-size inline ring
    ];
    assert_eq!(sites, expected.map(|(p, t)| (p.to_owned(), t)));
}
