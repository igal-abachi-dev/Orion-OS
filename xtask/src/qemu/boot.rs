//! LAB-C5: boot an empty machine under firmware and prove it is running.
//!
//! The flow is the same for every boot test: verify inputs, build a disposable run
//! directory, launch under QMP supervision, follow the serial log with deadlines,
//! then quit and confirm the read-only inputs were not modified.

use super::argv::{Arch, LaunchSpec, build_argv, validate_argv};
use super::qmp::{Qmp, QmpError};
use super::serial::{Expectation, Failure, Follower, SerialMatcher, Verdict};
use crate::cases::Outcome;
use crate::doctor::inputs::{InputManifest, Toolset, process_env, resolve_toolset};
use crate::runroot::{HashGuard, RunRoot};
use crate::{repo, util};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Events that mean the guest reset or died, which `-no-reboot` turns into an exit.
const BAD_EVENTS: &[&str] = &["RESET", "GUEST_PANICKED", "WATCHDOG"];

/// Firmware banner lines to expect with no media attached, per architecture.
///
/// These are real strings from the pinned EDK II builds. The x86 line is printed by
/// the boot manager once it has found nothing to boot. The Arm line is the first thing
/// ArmVirtQemu prints on the PL011 console.
pub fn firmware_markers(arch: Arch) -> &'static [&'static str] {
    match arch {
        Arch::X86_64 => &["BdsDxe: No bootable option or device was found"],
        Arch::Aarch64 => &[
            "UEFI firmware",
            "BdsDxe: No bootable option or device was found",
        ],
    }
}

/// Lines that are firmware warnings rather than OS-boot results. Recorded separately.
pub fn firmware_warnings(log: &str) -> Vec<String> {
    log.lines()
        .filter(|l| {
            let l = l.to_ascii_lowercase();
            (l.contains("tpm")
                || l.contains("rng")
                || l.contains("trng")
                || l.contains("random")
                || l.contains("startimage")
                || l.contains("image start")
                || l.contains("image at")
                || l.contains("imagestart"))
                && (l.contains("fail")
                    || l.contains("warn")
                    || l.contains("error")
                    || l.contains("not found")
                    || l.contains("unsupported")
                    || l.contains("could not")
                    || l.contains("start failed")
                    || l.contains("no "))
        })
        .map(|l| l.trim().to_string())
        .collect()
}

/// What a firmware boot observed.
#[derive(Clone, Debug)]
pub struct BootReport {
    /// Architecture.
    pub arch: Arch,
    /// Run directory.
    pub run_dir: PathBuf,
    /// Serial log path.
    pub serial_log: PathBuf,
    /// `running` as reported by `query-status`.
    pub status: String,
    /// Markers matched with line numbers.
    pub matched: Vec<(String, usize)>,
    /// Firmware warnings, kept apart from OS results.
    pub warnings: Vec<String>,
    /// Wall-clock seconds.
    pub seconds: f64,
    /// Final verdict text.
    pub verdict: String,
    /// QEMU version and executable hash.
    pub qemu: String,
    /// Firmware hashes.
    pub firmware: String,
}

impl BootReport {
    /// JSON for the evidence store.
    pub fn to_json(&self) -> Value {
        json!({
            "arch": self.arch.name(),
            "run_dir": self.run_dir.display().to_string(),
            "serial_log": self.serial_log.display().to_string(),
            "status": self.status,
            "markers": self.matched.iter().map(|(m, l)| json!({"marker": m, "line": l})).collect::<Vec<_>>(),
            "firmware_warnings": self.warnings,
            "seconds": self.seconds,
            "verdict": self.verdict,
            "qemu": self.qemu,
            "firmware": self.firmware,
        })
    }
}

/// Why a boot attempt did not pass.
#[derive(Debug)]
pub enum BootError {
    /// Inputs failed verification before anything launched.
    Inputs(String),
    /// Setup of the run directory or arguments failed before launch.
    Setup(String),
    /// QMP control failed.
    Qmp(QmpError),
    /// The transcript did not match.
    Transcript(Failure, Option<BootReport>),
    /// A read-only input changed during the run.
    InputsModified(String),
    /// The guest reported a reset or crash event.
    GuestEvent(String),
}

impl std::fmt::Display for BootError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BootError::Inputs(m) => write!(f, "inputs: {m}"),
            BootError::Setup(m) => write!(f, "setup: {m}"),
            BootError::Qmp(e) => write!(f, "{e}"),
            BootError::Transcript(fail, _) => write!(f, "serial transcript failed: {fail:?}"),
            BootError::InputsModified(m) => write!(f, "{m}"),
            BootError::GuestEvent(m) => write!(f, "unplanned guest event: {m}"),
        }
    }
}

/// Parameters of one firmware boot.
pub struct Plan<'a> {
    /// Repository root.
    pub root: &'a Path,
    /// Where run directories go.
    pub out: &'a Path,
    /// Case name, used for the run directory.
    pub case: &'a str,
    /// Architecture.
    pub arch: Arch,
    /// Expected serial transcript.
    pub expectation: Expectation,
}

/// Boot the architecture's firmware with no media and verify it runs.
pub fn run_firmware_boot(plan: &Plan<'_>, toolset: &Toolset) -> Result<BootReport, BootError> {
    let started = Instant::now();
    let run = RunRoot::create(plan.out, &format!("{}-{}", plan.case, plan.arch.name()))
        .map_err(BootError::Setup)?;
    let vars = run
        .copy_vars(&toolset.firmware.vars.path, "vars.fd")
        .map_err(BootError::Setup)?;
    let (serial_log, _f) = run
        .create_new_file(Path::new("logs/serial.log"))
        .map_err(BootError::Setup)?;
    drop(_f);
    let code_guard =
        HashGuard::new(&toolset.firmware.code.path).map_err(|e| BootError::Setup(e.to_string()))?;
    let template_guard =
        HashGuard::new(&toolset.firmware.vars.path).map_err(|e| BootError::Setup(e.to_string()))?;

    let spec = LaunchSpec::baseline(
        plan.arch,
        toolset.firmware.code.path.clone(),
        vars,
        serial_log.clone(),
    );
    let argv = build_argv(&spec);
    validate_argv(&argv).map_err(BootError::Setup)?;
    util::write_json(
        &run.sub("evidence").join("command.json"),
        &json!({
            "executable": toolset.qemu.display().to_string(),
            "argv": argv.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "run_id": run.run_id(),
        }),
    )
    .map_err(|e| BootError::Setup(e.to_string()))?;

    let mut qmp =
        Qmp::spawn(&toolset.qemu, &argv, Duration::from_secs(30)).map_err(BootError::Qmp)?;
    let status = qmp
        .execute("query-status", None, Duration::from_secs(10))
        .map_err(BootError::Qmp)?;
    let status_text = status["status"].as_str().unwrap_or("?").to_string();
    if status_text != "running" {
        qmp.terminate();
        return Err(BootError::Qmp(QmpError::Protocol(format!(
            "expected status running, got {status_text}"
        ))));
    }

    let mut follower = Follower::open(&serial_log).map_err(|e| BootError::Setup(e.to_string()))?;
    let mut matcher = SerialMatcher::new(plan.expectation.clone());
    let mut transcript = String::new();
    let verdict = loop {
        let now = started.elapsed();
        let bytes = follower
            .read_new()
            .map_err(|e| BootError::Setup(e.to_string()))?;
        transcript.push_str(&String::from_utf8_lossy(&bytes));
        let v = matcher.feed(&bytes, now);
        for ev in qmp.poll_events() {
            let name = ev["event"].as_str().unwrap_or("");
            if BAD_EVENTS.contains(&name)
                || (name == "SHUTDOWN" && matcher.matched().len() < plan.expectation.markers.len())
            {
                qmp.terminate();
                return Err(BootError::GuestEvent(ev.to_string()));
            }
        }
        if v != Verdict::Running {
            break v;
        }
        if !qmp.child_running() {
            break matcher.finish(started.elapsed());
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    let report_base =
        |status: String, verdict: String, matcher: &SerialMatcher, transcript: &str| BootReport {
            arch: plan.arch,
            run_dir: run.path().to_path_buf(),
            serial_log: serial_log.clone(),
            status,
            matched: matcher
                .matched()
                .iter()
                .map(|m| (m.marker.clone(), m.line))
                .collect(),
            warnings: firmware_warnings(transcript),
            seconds: started.elapsed().as_secs_f64(),
            verdict,
            qemu: format!(
                "QEMU {} sha256 {}",
                toolset.qemu_version, toolset.qemu_sha256
            ),
            firmware: format!(
                "pair {} code {} vars {}",
                toolset.firmware.pair, toolset.firmware.code.sha256, toolset.firmware.vars.sha256
            ),
        };

    // Confirm the guest is still alive at the end, then stop it.
    let final_status = if matches!(verdict, Verdict::Pass) {
        qmp.execute("query-status", None, Duration::from_secs(10))
            .map(|s| s["status"].as_str().unwrap_or("?").to_string())
            .ok()
    } else {
        None
    };
    qmp.quit(Duration::from_secs(10));

    let report = report_base(
        final_status.clone().unwrap_or_else(|| status_text.clone()),
        format!("{verdict:?}"),
        &matcher,
        &transcript,
    );
    let _ = util::write_json(&run.sub("evidence").join("result.json"), &report.to_json());

    code_guard.verify().map_err(BootError::InputsModified)?;
    template_guard.verify().map_err(BootError::InputsModified)?;

    match verdict {
        Verdict::Pass if final_status.as_deref() == Some("running") => Ok(report),
        Verdict::Pass => Err(BootError::GuestEvent(format!(
            "guest was not running at the end (status {final_status:?})"
        ))),
        Verdict::Fail(f) => Err(BootError::Transcript(f, Some(report))),
        Verdict::Running => Err(BootError::Setup("boot loop ended without a verdict".into())),
    }
}

fn expectation_for(arch: Arch) -> Expectation {
    let mut e = Expectation::new(firmware_markers(arch));
    e.quiet_period = Duration::from_millis(1500);
    e.deadline = Duration::from_secs(180);
    e.progress_timeout = Duration::from_secs(90);
    e
}

/// The `LAB-C5` case for one architecture.
pub fn lab_c5(root: &Path, arch_name: &str) -> Outcome {
    lab_c5_with(root, arch_name, &process_env)
}

/// `LAB-C5` with an injectable environment, so tests can remove inputs safely.
pub fn lab_c5_with(root: &Path, arch_name: &str, env: crate::doctor::inputs::Env<'_>) -> Outcome {
    let Some(arch) = Arch::parse(arch_name) else {
        return Outcome::Fail(format!("unknown architecture {arch_name}"));
    };
    let manifest = match InputManifest::load(root) {
        Ok(m) => m,
        Err(e) => return Outcome::Fail(e),
    };
    // Verification happens before any run directory exists or QEMU starts.
    let toolset = match resolve_toolset(&manifest, arch.name(), root, env, false) {
        Ok(t) => t,
        Err(e) => return Outcome::Fail(format!("cannot launch {}: {e}", arch.name())),
    };
    let out = repo::out_dir(root).join("runs");
    let plan = Plan {
        root,
        out: &out,
        case: "LAB-C5",
        arch,
        expectation: expectation_for(arch),
    };
    match run_firmware_boot(&plan, &toolset) {
        Ok(rep) => {
            println!(
                "  {}: status {} in {:.1}s, markers {:?}, {} firmware warning(s) recorded separately\n  evidence: {}",
                arch.name(),
                rep.status,
                rep.seconds,
                rep.matched,
                rep.warnings.len(),
                rep.run_dir.join("evidence").display()
            );
            for w in &rep.warnings {
                println!("    firmware warning: {w}");
            }
            Outcome::Pass { ran: 1 }
        }
        Err(e) => {
            let mut msg = format!("{e}");
            if let BootError::Transcript(_, Some(rep)) = &e {
                msg.push_str(&format!("\n  serial log: {}", rep.serial_log.display()));
            }
            Outcome::Fail(msg)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn lab_c5_missing_vars_template_fails_before_launch_and_leaves_it_untouched() {
        let real = crate::repo::root();
        let tmp = crate::tmp::TempDir::new("c5-missing");
        // A temporary "repository" that has the real manifest but no run history.
        std::fs::create_dir_all(tmp.path().join("profiles/lab")).unwrap();
        std::fs::copy(
            real.join("profiles/lab/inputs.json"),
            tmp.path().join("profiles/lab/inputs.json"),
        )
        .unwrap();
        let template = tmp.path().join("vars-template.fd");
        std::fs::write(&template, b"template").unwrap();
        let before = crate::hashing::sha256_file(&template).unwrap();
        std::fs::remove_file(&template).unwrap();
        let missing = template.clone();
        let env = move |k: &str| (k == "OVMF_VARS").then(|| OsString::from(&missing));
        let out = lab_c5_with(tmp.path(), "x86_64", &env);
        assert!(matches!(out, Outcome::Fail(_)), "{out:?}");
        assert!(
            !tmp.path().join("out").exists(),
            "no run directory may exist when inputs fail verification"
        );
        assert!(!template.exists());
        let _ = before;
    }

    #[test]
    fn lab_c5_firmware_warnings_are_classified_separately() {
        let log = "Tpm2SubmitCommand - Tcg2 - Not Found\nArmTrngLib could not be correctly initialized.\nBdsDxe: loading\nError: Image at 0004661E000 start failed: Not Found\n";
        let w = firmware_warnings(log);
        assert_eq!(w.len(), 3, "{w:?}");
        assert!(w[0].contains("Tpm2") && w[1].contains("Trng") && w[2].contains("Image at"));
    }
}
