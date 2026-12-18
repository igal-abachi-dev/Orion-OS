//! `cargo xtask doctor`: report what this machine can and cannot do, with exact file names.

pub mod inputs;

use crate::toolchain;
use inputs::{InputManifest, process_env, resolve_toolset};
use std::fmt::Write as _;
use std::path::Path;

/// Rendered report plus overall verdict.
pub struct Doctor {
    /// Text for the terminal.
    pub text: String,
    /// True when every required input resolved.
    pub ok: bool,
}

/// Build the doctor report for the repository at `root`.
pub fn report(root: &Path) -> Doctor {
    let mut text = String::new();
    let mut ok = true;
    let _ = writeln!(text, "Orion OS lab doctor");

    let tc = toolchain::preflight(root);
    let _ = writeln!(text, "\n[toolchain]");
    for f in &tc.facts {
        let _ = writeln!(text, "  ok    {f}");
    }
    for p in &tc.problems {
        ok = false;
        let _ = writeln!(text, "  FAIL  {p}");
    }

    let _ = writeln!(text, "\n[qemu and firmware]");
    match InputManifest::load(root) {
        Err(e) => {
            ok = false;
            let _ = writeln!(text, "  FAIL  {e}");
        }
        Ok(m) => {
            for arch in ["x86_64", "aarch64"] {
                match resolve_toolset(&m, arch, root, &process_env, false) {
                    Ok(t) => {
                        let _ = writeln!(
                            text,
                            "  ok    {arch}: QEMU {} ({})",
                            t.qemu_version,
                            t.qemu.display()
                        );
                        let _ = writeln!(
                            text,
                            "          code {} sha256 {}",
                            t.firmware.code.path.display(),
                            t.firmware.code.sha256
                        );
                        let _ = writeln!(
                            text,
                            "          vars {} sha256 {}",
                            t.firmware.vars.path.display(),
                            t.firmware.vars.sha256
                        );
                    }
                    Err(e) => {
                        ok = false;
                        let _ = writeln!(text, "  FAIL  {arch}: {e}");
                    }
                }
            }
        }
    }
    let _ = writeln!(
        text,
        "\n{}",
        if ok {
            "doctor: all required inputs present and verified"
        } else {
            "doctor: problems found"
        }
    );
    Doctor { text, ok }
}
