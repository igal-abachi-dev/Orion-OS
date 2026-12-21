//! Explicit fail-stop inventory. Implicit bounds and arithmetic require
//! source review and boundary tests. See docs/decisions/panic-paths.md.
use std::{fs, path::Path};

fn collect(root: &Path, path: &Path, out: &mut Vec<String>) {
    if path.is_dir() {
        for ent in fs::read_dir(path).unwrap() {
            collect(root, &ent.unwrap().path(), out);
        }
        return;
    }
    if path.extension().is_none_or(|s| s != "rs") {
        return;
    }
    let rel = path
        .strip_prefix(root)
        .unwrap()
        .to_str()
        .unwrap()
        .replace('\\', "/");
    if matches!(
        rel.as_str(),
        "kernel/core/src/trace/tests.rs" | "kernel/core/src/vm/usercopy_tests.rs"
    ) {
        return;
    }
    let src = fs::read_to_string(path).unwrap();
    // Keep scanning beyond unit tests so later production additions are covered.
    for line in src.lines() {
        let code = line
            .split("//")
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<String>();
        if [
            ".unwrap(",
            ".expect(",
            ".unwrap_err(",
            ".expect_err(",
            "panic!",
            "unreachable!",
            "assert!",
            "assert_eq!",
            "assert_ne!",
            "todo!",
            "unimplemented!",
            "panic_any(",
        ]
        .iter()
        .any(|s| code.contains(s))
        {
            out.push(format!("{rel} {code}"));
        }
    }
}
#[test]
fn user_f11_explicit_fail_stops_are_reviewed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut actual = Vec::new();
    for dir in [
        "kernel/core/src",
        "os-abi/src",
        "kernel/hal/x86_64/src/execution.rs",
        "kernel/hal/x86_64/src/execution",
        "kernel/hal/x86_64/src/traps",
        "kernel/hal/x86_64/src/traps.rs",
        "kernel/hal/x86_64/src/mmu/user.rs",
        "kernel/hal/x86_64/src/mmu/user",
    ] {
        collect(root, &root.join(dir), &mut actual);
    }
    actual.sort();
    let actual = actual.join("\n") + "\n";
    let reviewed = fs::read_to_string(root.join("docs/decisions/panic-sites.txt"))
        .unwrap_or_default()
        .replace('\r', "");
    if actual != reviewed {
        let dir = root.join("out/evidence/review");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("USER-F11-observed.txt"), actual).unwrap();
        panic!(
            "Review changes in out/evidence/review/USER-F11-observed.txt and update the documented invariants"
        )
    }
}
