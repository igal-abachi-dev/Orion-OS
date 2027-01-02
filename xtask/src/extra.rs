//! Commands and built-in cases implemented in later modules.

use crate::cases::Outcome;
use crate::exit::Exit;

/// Dispatch commands beyond the core set. `None` means unknown.
pub fn dispatch(cmd: &str, rest: &[String]) -> Option<Exit> {
    match cmd {
        "__fake-qemu" => {
            let code =
                crate::qemu::fake::fake_qemu_main(rest.first().map(String::as_str).unwrap_or("ok"));
            std::process::exit(code)
        }
        "secret-scan" => Some(secret_scan(rest)),
        "repro-check" => Some(match crate::ci::repro_check(&crate::repo::root()) {
            Ok(m) => {
                println!("{m}");
                Exit::Ok
            }
            Err(e) => {
                eprintln!("{e}");
                Exit::Failed
            }
        }),
        "ci" => Some(crate::ci::run_job(
            &crate::repo::root(),
            rest.iter().any(|a| a == "--skip-repro"),
        )),
        "reference" => Some(reference(rest)),
        _ => None,
    }
}

fn secret_scan(rest: &[String]) -> Exit {
    let Some(path) = rest.first() else {
        eprintln!("secret-scan needs a PATH");
        return Exit::Usage;
    };
    let p = std::path::PathBuf::from(path);
    if !p.exists() {
        println!("secret-scan: {path} does not exist; nothing to scan");
        return Exit::Ok;
    }
    let findings = crate::secrets::scan_dir(&p);
    for f in &findings {
        eprintln!(
            "secret-scan: {} line {}: {}",
            f.path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            f.line,
            f.kind
        );
    }
    if findings.is_empty() {
        println!("secret-scan: clean");
        Exit::Ok
    } else {
        Exit::Failed
    }
}

fn reference(rest: &[String]) -> Exit {
    let root = crate::repo::root();
    let entries = match crate::reference::load(&root) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{e}");
            return Exit::Manifest;
        }
    };
    let run = rest.iter().any(|a| a == "--run");
    let mut report = vec![];
    for e in &entries {
        let status = if run {
            crate::reference::run_entry(&root, e)
        } else {
            crate::reference::Status::Unavailable("not run (use --run)".into())
        };
        println!("{:<14} expect {:>2}  {:?}", e.id, e.expect, status);
        report.push(serde_json::json!({"id": e.id, "project": e.project, "expect": e.expect, "status": format!("{status:?}"), "gate_eligible": false}));
    }
    if run {
        let _ = crate::util::write_json(
            &crate::reference::report_path(&root),
            &serde_json::json!({"mode": "reference", "gate_eligible": false, "entries": report}),
        );
    }
    Exit::Ok
}

/// Run a built-in (boot) case.
pub fn run_builtin(name: &str, arch: Option<&str>) -> Outcome {
    let root = crate::repo::root();
    match (name, arch) {
        ("boot-c2", Some("x86_64")) => crate::qemu::boot::quartz(&root, "BOOT-C2"),
        ("boot-c3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "BOOT-C3"),
        ("boot-c4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "BOOT-C4"),
        ("boot-c5", Some("x86_64")) => crate::qemu::boot::quartz(&root, "BOOT-C5"),
        ("boot-c6", Some("x86_64")) => crate::qemu::boot::quartz(&root, "BOOT-C6"),
        ("mem-c2", Some("x86_64")) => crate::qemu::boot::quartz(&root, "MEM-C2"),
        ("mem-c3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "MEM-C3"),
        ("mem-c4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "MEM-C4"),
        ("user-b3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-B3"),
        ("user-c1", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-C1"),
        ("user-c2", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-C2"),
        ("user-c3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-C3"),
        ("user-c4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-C4"),
        ("user-c5", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-C5"),
        ("user-d2", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-D2"),
        ("user-d3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-D3"),
        ("user-d4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-D4"),
        ("user-d6", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-D6"),
        ("user-e6", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-E6"),
        ("user-e7", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-E7"),
        ("user-f3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-F3"),
        ("user-f8", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-F8"),
        ("ops-a4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "OPS-A4"),
        ("user-f4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-F4"),
        ("user-f10", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-F10"),
        ("user-e1", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-E1"),
        ("user-e4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-E4"),
        ("user-f11", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-F11"),
        ("user-e8", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-E8"),
        ("ipc-a1", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-A1"),
        ("ipc-a2", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-A2"),
        ("user-g3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-G3"),
        ("user-g4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-G4"),
        ("user-g5", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-G5"),
        ("user-g8", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-G8"),
        ("user-g9", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-G9"),
        ("user-g10", Some("x86_64")) => crate::qemu::boot::quartz(&root, "USER-G10"),
        ("ipc-a3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-A3"),
        ("ops-a5", Some("x86_64")) => crate::qemu::boot::quartz(&root, "OPS-A5"),
        ("ipc-b1", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-B1"),
        ("ipc-b2", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-B2"),
        ("ipc-b3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-B3"),
        ("ipc-b4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-B4"),
        ("ipc-b5", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-B5"),
        ("ipc-c1", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-C1"),
        ("ipc-c2", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-C2"),
        ("ipc-c3", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-C3"),
        ("ipc-c4", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-C4"),
        ("ipc-c6", Some("x86_64")) => {
            match crate::cases::run_cargo_test(
                &root,
                "xtask",
                "ipc_c6_detect_missing_unmap_and_generation",
                true,
                false,
            ) {
                Outcome::Pass { ran: 1 } => crate::qemu::boot::quartz(&root, "IPC-C6"),
                Outcome::Pass { .. } => Outcome::Fail("expected one stress control".into()),
                other => other,
            }
        }
        ("ipc-c5", Some("x86_64")) => crate::qemu::boot::quartz(&root, "IPC-C5"),
        ("boot-c1", Some("x86_64")) => crate::qemu::boot::quartz(&root, "BOOT-C1"),
        ("lab-c5", Some(a)) => crate::qemu::boot::lab_c5(&root, a),
        ("rig-b2", _) => crate::trust::vm::rig_b2(&root),
        ("rig-b3", _) => crate::trust::vm::rig_b3(&root),
        _ => Outcome::Blocked(format!("built-in case `{name}` is not registered")),
    }
}
