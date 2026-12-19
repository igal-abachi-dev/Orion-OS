//! LAB-C4: the locked host checks that CI (and `cargo xtask ci`) enforce.

use crate::exit::Exit;
use crate::hashing::sha256_file;
use crate::{cases, repo, util};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

/// One step of a job.
pub struct Step {
    /// Short name.
    pub name: &'static str,
    /// Result.
    pub ok: bool,
    /// Detail.
    pub detail: String,
    /// Seconds.
    pub secs: f64,
}

fn run(root: &Path, name: &'static str, prog: &str, args: &[&str]) -> Step {
    let t = Instant::now();
    let out = Command::new(prog).current_dir(root).args(args).output();
    let (ok, detail) = match out {
        Ok(o) => {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            let tail: Vec<&str> = text.lines().rev().take(12).collect();
            (
                o.status.success(),
                tail.into_iter().rev().collect::<Vec<_>>().join("\n"),
            )
        }
        Err(e) => (false, format!("cannot run {prog}: {e}")),
    };
    Step {
        name,
        ok,
        detail,
        secs: t.elapsed().as_secs_f64(),
    }
}

/// Run `xtask` itself with `args`, returning its exit code.
fn self_exit(root: &Path, args: &[&str]) -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    Command::new(exe)
        .current_dir(root)
        .args(args)
        .env("ORION_ROOT", root)
        .output()
        .ok()?
        .status
        .code()
}

/// Build the artifact twice into different directories and compare.
pub fn repro_check(root: &Path) -> Result<String, String> {
    let tmp = crate::tmp::TempDir::new("repro");
    let mut hashes = vec![];
    for name in ["a", "b"] {
        let target = tmp.path().join(name);
        let flags = [
            format!("--remap-path-prefix={}=/orion", root.display()),
            format!("--remap-path-prefix={}=/target", target.display()),
            "-Cdebuginfo=0".to_string(),
        ];
        let mut cmd = Command::new("cargo");
        cmd.current_dir(root)
            .args([
                "build",
                "--locked",
                "--profile",
                "dev",
                "-p",
                "xtask",
                "--bin",
                "xtask",
                "--target-dir",
            ])
            .arg(&target)
            .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
        if cfg!(windows) {
            let mut all = flags.to_vec();
            all.push("-Clink-arg=/Brepro".into());
            all.push("-Clink-arg=/PDBALTPATH:xtask.pdb".into());
            cmd.env("CARGO_ENCODED_RUSTFLAGS", all.join("\x1f"));
        }
        let out = cmd.output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!(
                "build {name} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        let exe = target
            .join("debug")
            .join(if cfg!(windows) { "xtask.exe" } else { "xtask" });
        hashes.push((exe.clone(), sha256_file(&exe).map_err(|e| e.to_string())?));
    }
    if hashes[0].1 == hashes[1].1 {
        return Ok(format!("reproducible: both builds hash to {}", hashes[0].1));
    }
    let (a, b) = (
        std::fs::read(&hashes[0].0).map_err(|e| e.to_string())?,
        std::fs::read(&hashes[1].0).map_err(|e| e.to_string())?,
    );
    let first = a.iter().zip(b.iter()).position(|(x, y)| x != y);
    let diffs = a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
    Err(format!(
        "NOT reproducible: {} vs {}; sizes {} and {}, first differing byte at offset {:?}, {diffs} differing bytes. \
         Likely inputs: embedded paths, timestamps or the linker's build ID.",
        hashes[0].1,
        hashes[1].1,
        a.len(),
        b.len(),
        first
    ))
}

fn tool_line(prog: &str, args: &[&str]) -> String {
    Command::new(prog)
        .args(args)
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .replace('\n', " | ")
        })
        .unwrap_or_else(|_| "unavailable".into())
}

/// Run the full host job and write its record. Returns the exit status.
pub fn run_job(root: &Path, skip_repro: bool) -> Exit {
    let seed: u64 = std::env::var("ORION_TEST_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| u64::from_le_bytes(util::random_bytes(8).try_into().unwrap_or([0; 8])));
    let mut steps = vec![
        run(root, "fmt", "cargo", &["fmt", "--all", "--", "--check"]),
        run(
            root,
            "clippy",
            "cargo",
            &[
                "clippy",
                "--workspace",
                "--locked",
                "--all-targets",
                "--target-dir",
                "target/host-tests",
                "--",
                "-D",
                "warnings",
            ],
        ),
        run(
            root,
            "build",
            "cargo",
            &[
                "build",
                "--workspace",
                "--locked",
                "--target-dir",
                "target/host-tests",
            ],
        ),
        run(
            root,
            "metadata",
            "cargo",
            &["metadata", "--locked", "--no-deps", "--format-version", "1"],
        ),
    ];
    let t = Instant::now();
    let layering = crate::layering::check_workspace(root);
    steps.push(Step {
        name: "layering",
        ok: layering.as_ref().is_ok_and(|r| r.violations.is_empty()),
        detail: format!("{:?}", layering.map(|r| r.violations)),
        secs: t.elapsed().as_secs_f64(),
    });
    let t = Instant::now();
    let suite = Command::new("cargo")
        .current_dir(root)
        .env("ORION_TEST_SEED", seed.to_string())
        .args([
            "test",
            "--workspace",
            "--locked",
            "--target-dir",
            "target/host-tests",
        ])
        .output();
    steps.push(Step {
        name: "test-host",
        ok: suite.as_ref().is_ok_and(|o| o.status.success()),
        detail: suite
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| l.starts_with("test result"))
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .unwrap_or_default(),
        secs: t.elapsed().as_secs_f64(),
    });
    let t = Instant::now();
    let fixtures = [
        ("FIXTURE-PASS", 0),
        ("FIXTURE-FAIL", 1),
        ("FIXTURE-EMPTY", 4),
        ("NO-SUCH-CASE", 3),
    ];
    let results: Vec<(String, Option<i32>, i32)> = fixtures
        .iter()
        .map(|(c, want)| {
            (
                c.to_string(),
                self_exit(root, &["test-host", "--case", c]),
                *want,
            )
        })
        .collect();
    steps.push(Step {
        name: "fixtures",
        ok: results.iter().all(|(_, got, want)| *got == Some(*want)),
        detail: results
            .iter()
            .map(|(c, g, w)| format!("{c}: exit {g:?} (want {w})"))
            .collect::<Vec<_>>()
            .join("; "),
        secs: t.elapsed().as_secs_f64(),
    });
    if !skip_repro {
        let t = Instant::now();
        let r = repro_check(root);
        steps.push(Step {
            name: "repro",
            ok: r.is_ok(),
            detail: r.unwrap_or_else(|e| e),
            secs: t.elapsed().as_secs_f64(),
        });
    }
    let t = Instant::now();
    let findings = crate::secrets::scan_dir(&repo::out_dir(root).join("evidence"));
    steps.push(Step {
        name: "no-secrets",
        ok: findings.is_empty(),
        detail: format!("{} finding(s) under out/evidence", findings.len()),
        secs: t.elapsed().as_secs_f64(),
    });

    let ok = steps.iter().all(|s| s.ok);
    for s in &steps {
        println!(
            "{:<5} {:<10} {:>6.1}s  {}",
            if s.ok { "ok" } else { "FAIL" },
            s.name,
            s.secs,
            s.detail.lines().last().unwrap_or("")
        );
    }
    let rev = repo::revision(root);
    let record: Value = json!({
        "schema": 1, "job": "host-ci", "revision": {"commit": rev.commit, "dirty": rev.dirty}, "seed": seed,
        "command": "cargo xtask ci",
        "tools": {
            "rustc": tool_line("rustc", &["-vV"]), "cargo": tool_line("cargo", &["--version"]),
            "xtask_sha256": std::env::current_exe().ok().and_then(|p| sha256_file(&p).ok()),
            "cargo_lock_sha256": sha256_file(&root.join("Cargo.lock")).ok(),
        },
        "result": if ok { "pass" } else { "fail" },
        "steps": steps.iter().map(|s| json!({"name": s.name, "ok": s.ok, "seconds": s.secs, "detail": crate::secrets::redact_text(&s.detail)})).collect::<Vec<_>>(),
    });
    let path: PathBuf = repo::out_dir(root)
        .join("evidence")
        .join("CI")
        .join(util::utc_stamp())
        .join("job.json");
    if let Err(e) = util::write_json(&path, &record) {
        eprintln!("cannot save job record: {e}");
        return Exit::Failed;
    }
    println!("job record: {}", path.display());
    if ok { Exit::Ok } else { Exit::Failed }
}

/// Verify the manifest loads (used by the job and by tests).
pub fn manifest_ok(root: &Path) -> bool {
    cases::load(root).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_c4_manifest_loads_and_ci_workflow_exists() {
        let root = crate::repo::root();
        assert!(manifest_ok(&root));
        let wf = std::fs::read_to_string(root.join("workflows/ci.yml")).unwrap();
        assert!(
            !wf.contains("if: always()"),
            "never publish after a failed scan"
        );
        for needle in ["cargo xtask ci", "--locked", "secret-scan", "reference"] {
            assert!(wf.contains(needle), "workflow lacks `{needle}`");
        }
    }

    #[test]
    fn lab_c4_missing_tool_is_reported_not_panicked() {
        let d = crate::tmp::TempDir::new("ci-step");
        let s = run(d.path(), "x", "definitely-not-a-program-xyz", &[]);
        assert!(!s.ok && s.detail.contains("cannot run"));
    }
}
