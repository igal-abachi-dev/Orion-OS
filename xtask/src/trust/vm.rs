//! RIG-B2 and RIG-B3: Secure Boot and TPM fixtures.
//!
//! Both need tools this machine may not have. The probes below report *exactly* what is
//! missing and what would clear it. They never fall back to a permissive mode, so a
//! missing prerequisite can only ever yield `Blocked`, never a pass.

use crate::cases::Outcome;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Find an executable on `PATH` (or at an explicit override).
pub fn find_tool(
    name: &str,
    override_var: &str,
    env: &dyn Fn(&str) -> Option<OsString>,
    path_dirs: &[PathBuf],
) -> Option<PathBuf> {
    if let Some(p) = env(override_var) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    path_dirs
        .iter()
        .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

/// Directories from the process `PATH`.
pub fn process_path() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default()
}

/// A missing prerequisite and how to clear it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocker {
    /// What is missing.
    pub missing: String,
    /// What would clear it.
    pub remedy: String,
}

/// Prerequisites for the Secure Boot VM (RIG-B2).
pub fn secure_boot_blockers(
    env: &dyn Fn(&str) -> Option<OsString>,
    path: &[PathBuf],
    secure_firmware: Result<(), String>,
) -> Vec<Blocker> {
    let mut b = vec![];
    if let Err(e) = secure_firmware {
        b.push(Blocker { missing: format!("secure firmware pair: {e}"), remedy: "install QEMU with edk2-x86_64-secure-code.fd and provide a vars template (OVMF_VARS)".into() });
    }
    if find_tool("virt-fw-vars", "ORION_VIRT_FW_VARS", env, path).is_none() {
        b.push(Blocker {
            missing: "virt-fw-vars (key enrollment into a disposable variable store)".into(),
            remedy: "install the `virt-firmware` Python package in a venv and set ORION_VIRT_FW_VARS, or add an in-tree enroller".into(),
        });
    }
    let signer = find_tool("sbsign", "ORION_SBSIGN", env, path)
        .or_else(|| find_tool("osslsigncode", "ORION_OSSLSIGNCODE", env, path));
    if signer.is_none() {
        b.push(Blocker {
            missing: "an Authenticode/EFI signer (sbsign or osslsigncode)".into(),
            remedy: "install sbsigntools or osslsigncode and set ORION_SBSIGN / ORION_OSSLSIGNCODE"
                .into(),
        });
    }
    b
}

/// Prerequisites for TPM state (RIG-B3).
pub fn tpm_blockers(env: &dyn Fn(&str) -> Option<OsString>, path: &[PathBuf]) -> Vec<Blocker> {
    if find_tool("swtpm", "ORION_SWTPM", env, path).is_some() {
        vec![]
    } else {
        vec![Blocker { missing: "swtpm (software TPM emulator)".into(), remedy: "install swtpm (no Windows build is bundled with QEMU) and set ORION_SWTPM, or run this case on a Linux CI runner".into() }]
    }
}

/// Command line for a per-run swtpm instance. State persists across a test reboot only.
pub fn swtpm_args(state_dir: &Path, socket: &Path) -> Vec<OsString> {
    vec![
        "socket".into(),
        "--tpm2".into(),
        "--tpmstate".into(),
        format!("dir={}", state_dir.display()).into(),
        "--ctrl".into(),
        format!("type=unixio,path={}", socket.display()).into(),
        "--flags".into(),
        "not-need-init".into(),
    ]
}

fn render(case: &str, blockers: &[Blocker]) -> Outcome {
    let lines: Vec<String> = blockers
        .iter()
        .map(|b| format!("  - missing {}; clears with: {}", b.missing, b.remedy))
        .collect();
    Outcome::Blocked(format!(
        "{case} cannot run here (no permissive fallback):\n{}",
        lines.join("\n")
    ))
}

/// `RIG-B2`. Blocks unless every prerequisite exists.
pub fn rig_b2(root: &Path) -> Outcome {
    let env = crate::doctor::inputs::process_env;
    let firmware = crate::doctor::inputs::InputManifest::load(root).and_then(|m| {
        crate::doctor::inputs::resolve_pair(&m, "x86_64-q35-secure", root, &env).map(|_| ())
    });
    let b = secure_boot_blockers(&env, &process_path(), firmware);
    if b.is_empty() {
        Outcome::Blocked(
            "RIG-B2 prerequisites exist but the signed-EFI enrollment flow is not implemented yet"
                .into(),
        )
    } else {
        render("RIG-B2", &b)
    }
}

/// `RIG-B3`. Blocks unless swtpm exists.
pub fn rig_b3(_root: &Path) -> Outcome {
    let b = tpm_blockers(&crate::doctor::inputs::process_env, &process_path());
    if b.is_empty() {
        Outcome::Blocked(
            "RIG-B3 prerequisites exist but the TPM boot flow is not implemented yet".into(),
        )
    } else {
        render("RIG-B3", &b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<OsString> {
        None
    }

    #[test]
    fn rig_b2_missing_tools_block_and_never_pass() {
        let b = secure_boot_blockers(&no_env, &[], Ok(()));
        assert_eq!(b.len(), 2);
        assert!(b[0].missing.contains("virt-fw-vars") && b[1].missing.contains("signer"));
        let b = secure_boot_blockers(&no_env, &[], Err("no vars".into()));
        assert_eq!(b.len(), 3);
        assert!(
            matches!(render("RIG-B2", &b), Outcome::Blocked(m) if m.contains("no permissive fallback"))
        );
    }

    #[test]
    fn rig_b2_tools_are_found_on_path_and_by_override() {
        let d = crate::tmp::TempDir::new("tools");
        let exe = d.path().join(if cfg!(windows) {
            "virt-fw-vars.exe"
        } else {
            "virt-fw-vars"
        });
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(
            find_tool("virt-fw-vars", "X", &no_env, &[d.path().to_path_buf()]),
            Some(exe.clone())
        );
        let env = |k: &str| (k == "X").then(|| exe.clone().into_os_string());
        assert_eq!(find_tool("virt-fw-vars", "X", &env, &[]), Some(exe));
        let bad = |k: &str| (k == "X").then(|| OsString::from("/no/such/file"));
        assert_eq!(
            find_tool("virt-fw-vars", "X", &bad, &[d.path().to_path_buf()]),
            None,
            "an explicit override never falls through"
        );
    }

    #[test]
    fn rig_b3_missing_tpm_is_separately_detectable() {
        let b = tpm_blockers(&no_env, &[]);
        assert_eq!(b.len(), 1);
        assert!(b[0].missing.contains("swtpm"));
    }

    #[test]
    fn rig_b3_swtpm_command_keeps_state_per_run() {
        let a = swtpm_args(Path::new("/r1/tpm"), Path::new("/r1/tpm.sock"));
        let b = swtpm_args(Path::new("/r2/tpm"), Path::new("/r2/tpm.sock"));
        assert_ne!(a, b);
        assert!(a.iter().any(|x| x.to_string_lossy() == "dir=/r1/tpm"));
    }
}
