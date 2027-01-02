//! LAB-A4: stable test selectors.
//!
//! `tests/cases.json` maps backlog card IDs to something runnable: an existing cargo
//! test filter, a script, or a built-in boot case. A selector that is missing from the
//! manifest, or that runs zero tests, can never pass.

use crate::exit::Exit;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Host (no VM) or boot (QEMU) case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Runs on the host only.
    Host,
    /// Launches QEMU.
    Boot,
}

/// How a case executes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// An existing cargo test selected by name filter.
    CargoTest {
        /// Package to test.
        package: String,
        /// Substring filter passed to the test harness.
        filter: String,
        /// Match the whole test path.
        exact: bool,
        /// Run ignored tests (used for deliberate-failure fixtures).
        ignored: bool,
    },
    /// An existing script, relative to the repository root.
    Script {
        /// Script path.
        path: String,
        /// Arguments.
        args: Vec<String>,
    },
    /// A case implemented inside this harness (boot cases).
    Builtin {
        /// Registered name.
        name: String,
    },
}

/// One manifest entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    /// Backlog card ID such as `LAB-B2`, or a `FIXTURE-*` harness self-test.
    pub id: String,
    /// Host or boot.
    pub kind: Kind,
    /// Harness self-test, excluded from `--case all` and card cross-checking.
    pub fixture: bool,
    /// Architectures a boot case supports.
    pub archs: Vec<String>,
    /// What to run.
    pub run: Run,
}

/// The checked manifest.
#[derive(Clone, Debug, Default)]
pub struct Manifest {
    /// All cases in file order.
    pub cases: Vec<Case>,
}

impl Manifest {
    /// Look a case up by ID.
    pub fn find(&self, id: &str) -> Option<&Case> {
        self.cases.iter().find(|c| c.id == id)
    }
}

fn s(v: &Value, key: &str) -> Result<String, String> {
    v[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("missing string `{key}`"))
}

/// Parse and structurally validate `tests/cases.json`.
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("cases.json: {e}"))?;
    let mut m = Manifest::default();
    for entry in v["cases"]
        .as_array()
        .ok_or("cases.json: missing `cases` array")?
    {
        let id = s(entry, "id")?;
        let ctx = |e: String| format!("case {id}: {e}");
        if !valid_id(&id) {
            return Err(ctx("ID must look like LAB-B2 or FIXTURE-PASS".into()));
        }
        if m.find(&id).is_some() {
            return Err(ctx("duplicate ID".into()));
        }
        let kind = match s(entry, "kind").map_err(ctx)?.as_str() {
            "host" => Kind::Host,
            "boot" => Kind::Boot,
            other => return Err(ctx(format!("unknown kind `{other}`"))),
        };
        let run_v = &entry["run"];
        let run = match s(run_v, "type").map_err(ctx)?.as_str() {
            "cargo-test" => Run::CargoTest {
                package: run_v["package"].as_str().unwrap_or("xtask").to_string(),
                filter: s(run_v, "filter").map_err(ctx)?,
                exact: run_v["exact"].as_bool().unwrap_or(false),
                ignored: run_v["ignored"].as_bool().unwrap_or(false),
            },
            "script" => Run::Script {
                path: s(run_v, "path").map_err(ctx)?,
                args: run_v["args"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
            },
            "builtin" => Run::Builtin {
                name: s(run_v, "name").map_err(ctx)?,
            },
            other => return Err(ctx(format!("unknown run type `{other}`"))),
        };
        if let Run::CargoTest { filter, .. } = &run {
            if filter.trim().is_empty() {
                return Err(ctx("empty test filter would select every test".into()));
            }
        }
        if kind == Kind::Boot && !matches!(run, Run::Builtin { .. } | Run::Script { .. }) {
            return Err(ctx("boot cases must be builtin or script".into()));
        }
        let archs = entry["archs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if kind == Kind::Boot && archs.is_empty() {
            return Err(ctx("boot cases must list `archs`".into()));
        }
        m.cases.push(Case {
            id,
            kind,
            fixture: entry["fixture"].as_bool().unwrap_or(false),
            archs,
            run,
        });
    }
    Ok(m)
}

fn valid_id(id: &str) -> bool {
    let Some((epic, rest)) = id.split_once('-') else {
        return false;
    };
    let epic_ok = !epic.is_empty() && epic.chars().all(|c| c.is_ascii_uppercase());
    if epic == "FIXTURE" {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_uppercase() || c == '-');
    }
    let mut chars = rest.chars();
    let letter = chars.next().is_some_and(|c| c.is_ascii_uppercase());
    let digits: String = chars.collect();
    epic_ok && letter && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

/// Cross-check the manifest against the backlog and the file system.
pub fn validate(m: &Manifest, backlog: &str, root: &Path) -> Vec<String> {
    let mut problems = vec![];
    for c in &m.cases {
        if !c.fixture {
            let header = format!("#### {} · ", c.id);
            if !backlog.lines().any(|l| l.starts_with(&header)) {
                problems.push(format!("case {} has no card in backlog.md", c.id));
            }
        }
        if let Run::Script { path, .. } = &c.run {
            if !root.join(path).is_file() {
                problems.push(format!("case {}: script {path} does not exist", c.id));
            }
        }
    }
    problems
}

/// Result of running one case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Passed; `ran` tests executed (1 for non-cargo cases).
    Pass {
        /// Number of tests that ran.
        ran: u32,
    },
    /// Ran and failed, with a short reason.
    Fail(String),
    /// The selection matched no tests.
    Empty,
    /// A prerequisite is missing; the check stays open.
    Blocked(String),
}

impl Outcome {
    /// Process status for this outcome.
    pub fn exit(&self) -> Exit {
        match self {
            Outcome::Pass { .. } => Exit::Ok,
            Outcome::Fail(_) => Exit::Failed,
            Outcome::Empty => Exit::EmptySelection,
            Outcome::Blocked(_) => Exit::Blocked,
        }
    }
}

/// Sum the tests the libtest harness reports in `output`.
pub fn count_tests(output: &str) -> (u32, u32) {
    let (mut passed, mut failed) = (0, 0);
    for line in output.lines() {
        let Some(rest) = line.trim().strip_prefix("test result: ") else {
            continue;
        };
        for part in rest.split(';') {
            let part = part
                .trim()
                .trim_start_matches("ok. ")
                .trim_start_matches("FAILED. ");
            let mut it = part.split_whitespace();
            if let (Some(n), Some(word)) = (it.next(), it.next()) {
                let n: u32 = n.parse().unwrap_or(0);
                match word {
                    "passed" => passed += n,
                    "failed" => failed += n,
                    _ => {}
                }
            }
        }
    }
    (passed, failed)
}

/// Directory for nested cargo runs. Separate from the running `cargo xtask` binary's
/// target dir, because Windows cannot replace an executable that is running.
pub fn nested_target_dir(root: &Path) -> PathBuf {
    root.join("target").join("host-tests")
}

pub(crate) fn run_cargo_test(
    root: &Path,
    package: &str,
    filter: &str,
    exact: bool,
    ignored: bool,
) -> Outcome {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root)
        .args(["test", "--locked", "-p", package, "--target-dir"])
        .arg(nested_target_dir(root))
        .arg("--")
        .arg(filter);
    if exact {
        cmd.arg("--exact");
    }
    if ignored {
        cmd.arg("--ignored");
    }
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => return Outcome::Blocked(format!("cannot run cargo: {e}")),
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let (passed, failed) = count_tests(&text);
    if !out.status.success() || failed > 0 {
        let tail: Vec<&str> = text.lines().rev().take(40).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Outcome::Fail(format!(
            "cargo test failed ({passed} passed, {failed} failed)\n{}",
            tail.join("\n")
        ));
    }
    if passed == 0 {
        return Outcome::Empty;
    }
    Outcome::Pass { ran: passed }
}

fn run_script(root: &Path, path: &str, args: &[String]) -> Outcome {
    let full = root.join(path);
    let ext = full.extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut cmd = match ext {
        "py" => Command::new("python"),
        "ps1" => {
            let mut c = Command::new("powershell");
            c.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ]);
            c
        }
        "sh" => Command::new("bash"),
        _ => return Outcome::Fail(format!("do not know how to run {path}")),
    };
    cmd.arg(&full).args(args).current_dir(root);
    match cmd.status() {
        Ok(st) if st.success() => Outcome::Pass { ran: 1 },
        Ok(st) => Outcome::Fail(format!("{path} exited with {st}")),
        Err(e) => Outcome::Blocked(format!("cannot start interpreter for {path}: {e}")),
    }
}

/// Callback for built-in cases: `(name, arch) -> outcome`.
pub type Builtin<'a> = &'a dyn Fn(&str, Option<&str>) -> Outcome;

/// Execute one case.
pub fn run_case(root: &Path, case: &Case, arch: Option<&str>, builtin: Builtin<'_>) -> Outcome {
    match &case.run {
        Run::CargoTest {
            package,
            filter,
            exact,
            ignored,
        } => run_cargo_test(root, package, filter, *exact, *ignored),
        Run::Script { path, args } => run_script(root, path, args),
        Run::Builtin { name } => builtin(name, arch),
    }
}

/// Load `tests/cases.json` from `root`.
pub fn load(root: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(root.join("tests/cases.json"))
        .map_err(|e| format!("cannot read tests/cases.json: {e}"))?;
    parse_manifest(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{"cases":[
      {"id":"FIXTURE-PASS","kind":"host","fixture":true,"run":{"type":"cargo-test","filter":"cases::tests::fixture_passing","exact":true}},
      {"id":"LAB-B2","kind":"host","run":{"type":"cargo-test","filter":"lab_b2_"}},
      {"id":"LAB-C5","kind":"boot","archs":["x86_64","aarch64"],"run":{"type":"builtin","name":"lab-c5"}}
    ]}"#;

    #[test]
    fn lab_a4_manifest_parses() {
        let m = parse_manifest(GOOD).unwrap();
        assert_eq!(m.cases.len(), 3);
        assert_eq!(m.find("LAB-C5").unwrap().archs, ["x86_64", "aarch64"]);
    }

    #[test]
    fn lab_a4_rejects_duplicates_empty_filters_and_bad_ids() {
        let dup = r#"{"cases":[
          {"id":"LAB-B2","kind":"host","run":{"type":"cargo-test","filter":"a"}},
          {"id":"LAB-B2","kind":"host","run":{"type":"cargo-test","filter":"b"}}]}"#;
        assert!(parse_manifest(dup).unwrap_err().contains("duplicate"));
        let empty =
            r#"{"cases":[{"id":"LAB-B2","kind":"host","run":{"type":"cargo-test","filter":" "}}]}"#;
        assert!(
            parse_manifest(empty)
                .unwrap_err()
                .contains("empty test filter")
        );
        let bad =
            r#"{"cases":[{"id":"lab-b2","kind":"host","run":{"type":"builtin","name":"x"}}]}"#;
        assert!(parse_manifest(bad).is_err());
        let boot =
            r#"{"cases":[{"id":"LAB-C5","kind":"boot","run":{"type":"builtin","name":"x"}}]}"#;
        assert!(parse_manifest(boot).unwrap_err().contains("archs"));
    }

    #[test]
    fn lab_a4_valid_ids() {
        for ok in ["LAB-A1", "RIG-B3", "FIXTURE-PASS", "FIXTURE-FAIL-ONE"] {
            assert!(valid_id(ok), "{ok}");
        }
        for bad in ["LAB-1", "LAB-A", "lab-A1", "LABA1", "LAB-A1x", ""] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn lab_a4_validate_requires_backlog_cards_and_scripts() {
        let m = parse_manifest(GOOD).unwrap();
        let backlog = "#### LAB-B2 · Resolve tools\n#### LAB-C5 · Prove firmware readiness\n";
        assert!(validate(&m, backlog, Path::new(".")).is_empty());
        let problems = validate(&m, "#### LAB-B2 · x\n", Path::new("."));
        assert_eq!(problems, ["case LAB-C5 has no card in backlog.md"]);
    }

    #[test]
    fn lab_a4_count_tests_sums_binaries() {
        let out = "test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n\
                   test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out\n\
                   test result: FAILED. 1 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out\n";
        assert_eq!(count_tests(out), (4, 2));
    }

    #[test]
    fn lab_a4_outcomes_map_to_distinct_exit_codes() {
        let codes = [
            Outcome::Pass { ran: 1 }.exit(),
            Outcome::Fail("x".into()).exit(),
            Outcome::Empty.exit(),
            Outcome::Blocked("x".into()).exit(),
        ];
        let mut nums: Vec<u8> = codes.iter().map(|c| c.code()).collect();
        nums.dedup();
        assert_eq!(nums, [0, 1, 4, 5]);
    }

    #[test]
    fn lab_a4_builtin_dispatch_and_paths_with_spaces() {
        let m = parse_manifest(GOOD).unwrap();
        let dir = crate::tmp::TempDir::with_space("cases");
        let called = std::cell::RefCell::new(String::new());
        let case = m.find("LAB-C5").unwrap();
        let out = run_case(dir.path(), case, Some("x86_64"), &|name, arch| {
            *called.borrow_mut() = format!("{name}/{}", arch.unwrap_or("-"));
            Outcome::Pass { ran: 1 }
        });
        assert_eq!(out, Outcome::Pass { ran: 1 });
        assert_eq!(*called.borrow(), "lab-c5/x86_64");
    }

    #[test]
    fn lab_a4_script_case_runs_from_a_spaced_directory() {
        let dir = crate::tmp::TempDir::with_space("script");
        std::fs::write(dir.path().join("ok.ps1"), "exit 0\n").unwrap();
        std::fs::write(dir.path().join("bad.ps1"), "exit 3\n").unwrap();
        if Command::new("powershell")
            .arg("-Command")
            .arg("exit 0")
            .status()
            .is_err()
        {
            return; // No PowerShell on this runner.
        }
        assert_eq!(
            run_script(dir.path(), "ok.ps1", &[]),
            Outcome::Pass { ran: 1 }
        );
        assert!(matches!(
            run_script(dir.path(), "bad.ps1", &[]),
            Outcome::Fail(_)
        ));
    }

    /// Harness self-test used by `--case FIXTURE-PASS`.
    #[test]
    fn fixture_passing() {}

    /// Deliberate failure used by `--case FIXTURE-FAIL`. Ignored in normal runs.
    #[test]
    #[ignore = "deliberate failure; run only through `--case FIXTURE-FAIL`"]
    fn fixture_failing() {
        panic!("intentional fixture failure");
    }
}
