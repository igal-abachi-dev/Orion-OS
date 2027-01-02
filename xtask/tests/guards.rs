//! USER-F5 compiles only host tests from disposable copies. No mutation
//! feature or alternative decision path exists in any guest crate.
#![forbid(unsafe_code)]
use std::{fs, path::Path, process::Command};
use xtask::{repo, runroot::RunRoot};

fn copy_rs(src: &Path, dst: &Path) {
    fs::create_dir(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let out = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_rs(&entry.path(), &out)
        } else if ty.is_file() && entry.path().extension().is_some_and(|v| v == "rs") {
            fs::copy(entry.path(), out).unwrap();
        }
    }
}
fn compile(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
#[test]
fn user_f5_isolated_guard_omissions() {
    let root = repo::root();
    let run = RunRoot::create(&root.join("out/runs"), "USER-F5").unwrap();
    let dir = run.path();
    let seed = std::env::var("ORION_TEST_SEED")
        .map(|v| v.parse::<u64>().expect("numeric test seed"))
        .unwrap_or(0xf501);
    let mut report = format!("ORION_TEST_SEED={seed}\n");
    fs::write(dir.join("guards.txt"), &report).unwrap();
    let src = dir.join("src");
    copy_rs(&root.join("kernel/core/src"), &src);
    fs::copy(
        root.join("kernel/hal/x86_64/src/traps/frame.rs"),
        src.join("return_frame.rs"),
    )
    .unwrap();
    for (path, extra) in [
        ("lib.rs", "\n#[cfg(test)] mod return_frame;\n"),
        ("vm/usercopy_tests.rs", "\nmod guards;\n"),
    ] {
        let path = src.join(path);
        let s = fs::read_to_string(&path).unwrap();
        fs::write(path, s + extra).unwrap();
    }
    fs::create_dir(src.join("vm/usercopy_tests")).unwrap();
    fs::copy(
        root.join("tests/model/guards.rs"),
        src.join("vm/usercopy_tests/guards.rs"),
    )
    .unwrap();
    let abi = dir.join("libquartz_abi.rlib");
    compile(
        Command::new("rustc")
            .current_dir(&root)
            .args([
                "--edition=2024",
                "--crate-name",
                "quartz_abi",
                "--crate-type=rlib",
                "os-abi/src/lib.rs",
                "-o",
            ])
            .arg(&abi),
    );
    let check = |i: usize| {
        let bin = dir.join(format!("control-{i}{}", std::env::consts::EXE_SUFFIX));
        compile(
            Command::new("rustc")
                .env("ORION_TEST_SEED", seed.to_string())
                .current_dir(&root)
                .args([
                    "--test",
                    "--edition=2024",
                    "--crate-name",
                    "guard_model",
                    "--extern",
                ])
                .arg(format!("quartz_abi={}", abi.display()))
                .arg(src.join("lib.rs"))
                .arg("-o")
                .arg(&bin),
        );
        Command::new(bin)
            .arg("user_f5_")
            .arg("--test-threads=1")
            .output()
            .unwrap()
    };
    let control = check(0);
    let log = String::from_utf8_lossy(&control.stdout);
    assert!(
        control.status.success() && log.contains("6 passed"),
        "{log}"
    );
    report.push_str("control 6 passed\n");
    let cases = [
        ("wx", "vm/mod.rs", "w != 0 || d != 0", "d != 0"),
        (
            "wx",
            "vm/mod.rs",
            "ReadWrite if x != 0",
            "ReadWrite if false",
        ),
        ("entry", "return_frame.rs", "self.flags & 2 != 0", "true"),
        (
            "budget",
            "mem/budget.rs",
            "limit: limit.subtract(reserve)?,",
            "limit: Cost {pages:u64::MAX,..limit.subtract(reserve)?},",
        ),
        (
            "generation",
            "cap/mod.rs",
            "s.generation != id.generation() || ",
            "",
        ),
        (
            "permission",
            "vm/object/copy.rs",
            " || write && m.access != Access::ReadWrite",
            "",
        ),
        (
            "verify",
            "vm/object/copy.rs",
            "self.hal.verify(space, page, m)?;",
            "",
        ),
        ("entry", "return_frame.rs", "self.cs == CS", "true"),
        ("entry", "return_frame.rs", "self.ss == SS", "true"),
        (
            "entry",
            "return_frame.rs",
            "(4096..1 << 47).contains(&self.pc)",
            "true",
        ),
        (
            "entry",
            "return_frame.rs",
            "(4096..1 << 47).contains(&self.sp)",
            "true",
        ),
        (
            "entry",
            "return_frame.rs",
            "self.flags & !0xed7 == 0",
            "true",
        ),
    ];
    for (i, (name, file, needle, replacement)) in cases.into_iter().enumerate() {
        let path = src.join(file);
        let original = fs::read_to_string(&path).unwrap();
        assert_eq!(
            original.matches(needle).count(),
            1,
            "fixture drift {file} {needle}"
        );
        fs::write(&path, original.replace(needle, replacement)).unwrap();
        let result = check(i + 1);
        fs::write(path, original).unwrap();
        let log = String::from_utf8_lossy(&result.stdout);
        assert!(
            !result.status.success()
                && log.contains("5 passed; 1 failed")
                && log.contains(&format!("user_f5_{name} ... FAILED"))
                && log.contains(&format!("guard:{name}")),
            "mutation {i} {name}: {log}"
        );
        report.push_str(&format!("replay {i} {name} detected, 5 controls passed\n"));
    }
    fs::write(dir.join("guards.txt"), report).unwrap();
}

/// Compile the real IPC and capability tests against isolated copies. Require
/// a named assertion failure, so a broken build cannot satisfy the control.
#[test]
fn ipc_c6_detect_missing_unmap_and_generation() {
    let root = repo::root();
    let run = RunRoot::create(&root.join("out/runs"), "IPC-C6-controls").unwrap();
    let dir = run.path();
    let src = dir.join("src");
    copy_rs(&root.join("kernel/core/src"), &src);
    let abi = dir.join("libquartz_abi.rlib");
    compile(
        Command::new("rustc")
            .current_dir(&root)
            .args([
                "--edition=2024",
                "--crate-name",
                "quartz_abi",
                "--crate-type=rlib",
                "os-abi/src/lib.rs",
                "-o",
            ])
            .arg(&abi),
    );
    let mut evidence = String::new();
    for (file, needle, replacement, suite, test, reason) in [
        (
            "vm/mod.rs",
            "h.invalidate_live(s, p, leaf.mapping);",
            "",
            "ipc",
            "ipc_c3_revocation_reaches_transfers_aliases_and_waits",
            "!f.host().leaves",
        ),
        (
            "cap/mod.rs",
            "s.generation != id.generation() || !live",
            "!live",
            "caps",
            "user_a1_caller_type_rights_and_reuse",
            "c.lookup(1, a, Kind::Event, R::NONE).is_err()",
        ),
    ] {
        let path = src.join(file);
        let original = fs::read_to_string(&path).unwrap();
        assert_eq!(original.matches(needle).count(), 1);
        for omitted in [false, true] {
            if omitted {
                fs::write(&path, original.replace(needle, replacement)).unwrap();
            }
            let core = dir.join("libquartz_core.rlib");
            let bin = dir.join(format!("{suite}-{omitted}{}", std::env::consts::EXE_SUFFIX));
            let mut rustc = Command::new("rustc");
            rustc
                .current_dir(&root)
                .args(["--edition=2024", "--extern"])
                .arg(format!("quartz_abi={}", abi.display()));
            compile(
                rustc
                    .args(["--crate-type=rlib", "--crate-name", "quartz_core"])
                    .arg(src.join("lib.rs"))
                    .arg("-o")
                    .arg(&core),
            );
            compile(
                Command::new("rustc")
                    .current_dir(&root)
                    .args(["--edition=2024", "--test", "--extern"])
                    .arg(format!("quartz_abi={}", abi.display()))
                    .arg("--extern")
                    .arg(format!("quartz_core={}", core.display()))
                    .arg(root.join(format!("kernel/core/tests/{suite}.rs")))
                    .arg("-o")
                    .arg(&bin),
            );
            let result = Command::new(bin).args(["--exact", test]).output().unwrap();
            let text = String::from_utf8_lossy(&result.stdout);
            let expected = if omitted { "FAILED" } else { "ok" };
            assert!(
                text.contains(&format!("{test} ... {expected}"))
                    && result.status.success() != omitted,
                "{text}"
            );
            if omitted {
                let compact = |s: &str| s.split_whitespace().collect::<String>();
                assert!(compact(&text).contains(&compact(reason)), "{text}");
            }
            evidence.push_str(&format!("{test} omission={omitted} expected={expected}\n"));
        }
        fs::write(path, original).unwrap();
    }
    fs::write(dir.join("guards.txt"), evidence).unwrap();
}
