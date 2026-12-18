//! LAB-C3: keep the example projects' working behaviours visible.
//!
//! The runner copies each example (without caches or outputs) into a temporary
//! directory, runs its own tests offline, and records the result as `reference`
//! evidence. Reference results can never satisfy a Quartz gate.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// One cataloged check.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Stable ID.
    pub id: String,
    /// `os1` or `os2`.
    pub project: String,
    /// Repo-relative project directory.
    pub dir: String,
    /// `cargo` or `python`.
    pub runner: String,
    /// Arguments.
    pub args: Vec<String>,
    /// Number of tests this entry should run.
    pub expect: u32,
    /// Repo-relative paths that must exist, or the entry is unavailable.
    pub needs: Vec<String>,
    /// Optional repo-relative CARGO_HOME for offline registries.
    pub cargo_home: Option<String>,
}

/// Result of one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Ran with the expected count.
    Passed(u32),
    /// Ran and failed or counted differently.
    Failed(String),
    /// Could not run, with the reason.
    Unavailable(String),
}

/// Parse the catalog.
pub fn parse_catalog(text: &str) -> Result<Vec<Entry>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("catalog: {e}"))?;
    let strs = |x: &Value| -> Vec<String> {
        x.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut out: Vec<Entry> = vec![];
    for e in v["entries"].as_array().ok_or("catalog: missing entries")? {
        let id = e["id"].as_str().ok_or("entry without id")?.to_string();
        if out.iter().any(|o| o.id == id) {
            return Err(format!("catalog: duplicate {id}"));
        }
        out.push(Entry {
            id,
            project: e["project"].as_str().ok_or("entry without project")?.into(),
            dir: e["dir"].as_str().ok_or("entry without dir")?.into(),
            runner: e["runner"].as_str().ok_or("entry without runner")?.into(),
            args: strs(&e["args"]),
            expect: e["expect"].as_u64().ok_or("entry without expect")? as u32,
            needs: strs(&e["needs"]),
            cargo_home: e["cargo_home"].as_str().map(str::to_string),
        });
    }
    Ok(out)
}

/// Load from the repository.
pub fn load(root: &Path) -> Result<Vec<Entry>, String> {
    parse_catalog(
        &fs::read_to_string(root.join("tests/reference/catalog.json"))
            .map_err(|e| e.to_string())?,
    )
}

/// Sum expected test counts for a project.
pub fn expected_total(entries: &[Entry], project: &str, runner: Option<&str>) -> u32 {
    entries
        .iter()
        .filter(|e| e.project == project && runner.is_none_or(|r| e.runner == r))
        .map(|e| e.expect)
        .sum()
}

const SKIP: &[&str] = &[
    "target",
    ".cache",
    "out",
    "build",
    ".git",
    "__pycache__",
    "sysroot",
];

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    copy_filtered(from, to, SKIP)
}

fn copy_registry(from: &Path, to: &Path) -> std::io::Result<()> {
    // Cargo updates its locks and index even in offline mode. Preserve sparse index .cache files.
    copy_filtered(&from.join("registry"), &to.join("registry"), &[])
}

fn copy_filtered(from: &Path, to: &Path, skip: &[&str]) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let name = e.file_name();
        if skip.contains(&name.to_string_lossy().as_ref()) {
            continue;
        }
        let (src, dst) = (e.path(), to.join(&name));
        if src.is_dir() {
            copy_filtered(&src, &dst, skip)?;
        } else {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// Count tests in cargo or unittest output.
pub fn count_output(runner: &str, text: &str) -> u32 {
    if runner == "python" {
        text.lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix("Ran ")?
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()
            })
            .unwrap_or(0)
    } else {
        crate::cases::count_tests(text).0
    }
}

/// Run one entry in a temporary copy.
pub fn run_entry(root: &Path, e: &Entry) -> Status {
    for need in &e.needs {
        if !root.join(need).exists() {
            return Status::Unavailable(format!("{need} is missing (untracked cache)"));
        }
    }
    let src = root.join(&e.dir);
    if !src.is_dir() {
        return Status::Unavailable(format!("{} does not exist", e.dir));
    }
    let tmp = crate::tmp::TempDir::new(&format!("ref-{}", e.id));
    let work = tmp.path().join("copy");
    if let Err(err) = copy_tree(&src, &work) {
        return Status::Unavailable(format!("cannot copy {}: {err}", e.dir));
    }
    let mut cmd = Command::new(if e.runner == "python" {
        "python"
    } else {
        "cargo"
    });
    cmd.current_dir(&work).args(&e.args);
    cmd.env("CARGO_TARGET_DIR", tmp.path().join("target"))
        .env("PYTHONDONTWRITEBYTECODE", "1");
    if let Some(h) = &e.cargo_home {
        let private = tmp.path().join("cargo-home");
        if let Err(err) = copy_registry(&root.join(h), &private) {
            return Status::Unavailable(format!("cannot isolate registry: {err}"));
        }
        cmd.env("CARGO_HOME", private);
    }
    let out = match cmd.output() {
        Ok(o) => o,
        Err(err) => return Status::Unavailable(format!("cannot start {}: {err}", e.runner)),
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let n = count_output(&e.runner, &text);
    if !out.status.success() {
        let tail: Vec<&str> = text.lines().rev().take(8).collect();
        return Status::Failed(tail.into_iter().rev().collect::<Vec<_>>().join(" | "));
    }
    if n != e.expect {
        return Status::Failed(format!("ran {n} tests, catalog expects {}", e.expect));
    }
    Status::Passed(n)
}

/// Path of the report written by `reference --run`.
pub fn report_path(root: &Path) -> PathBuf {
    crate::repo::out_dir(root)
        .join("evidence")
        .join("LAB-C3")
        .join("reference.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_c3_reference_cargo_is_locked_and_cache_is_private() {
        let dir = crate::tmp::TempDir::new("registry");
        let from = dir.path().join("original");
        let to = dir.path().join("private");
        fs::create_dir_all(from.join("registry/index/.cache")).unwrap();
        fs::write(from.join("registry/index/.cache/a"), b"a").unwrap();
        copy_registry(&from, &to).unwrap();
        fs::write(to.join("registry/index/.cache/a"), b"b").unwrap();
        assert_eq!(
            fs::read(from.join("registry/index/.cache/a")).unwrap(),
            b"a"
        );
        for entry in load(&crate::repo::root())
            .unwrap()
            .iter()
            .filter(|e| e.runner == "cargo")
        {
            assert!(entry.args.contains(&"--locked".into()));
        }
    }

    #[test]
    fn lab_c3_catalog_records_22_eight_and_four() {
        let c = load(&crate::repo::root()).unwrap();
        assert_eq!(expected_total(&c, "os1", None), 22);
        assert_eq!(expected_total(&c, "os2", Some("cargo")), 8);
        assert_eq!(expected_total(&c, "os2", Some("python")), 4);
    }

    #[test]
    fn lab_c3_catalog_counts_match_the_example_sources() {
        let root = crate::repo::root();
        let count = |dir: &str, needle: &str, ext: &str| -> u32 {
            let mut n = 0;
            let mut stack = vec![root.join(dir)];
            while let Some(d) = stack.pop() {
                for e in fs::read_dir(&d).into_iter().flatten().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else if p.extension().is_some_and(|x| x == ext) {
                        n += fs::read_to_string(&p)
                            .unwrap_or_default()
                            .matches(needle)
                            .count() as u32;
                    }
                }
            }
            n
        };
        if !root.join("more-ideas/os1/crates").is_dir() {
            return; // Examples are optional in a trimmed checkout.
        }
        let c = load(&root).unwrap();
        let os1: u32 = ["bootcore", "disk", "kcore", "ofs"]
            .iter()
            .map(|k| count(&format!("more-ideas/os1/crates/{k}"), "#[test]", "rs"))
            .sum();
        assert_eq!(os1, expected_total(&c, "os1", None));
        assert_eq!(
            count("more-ideas/os2/src", "#[test]", "rs"),
            expected_total(&c, "os2", Some("cargo"))
        );
        assert_eq!(
            count("more-ideas/os2/tests", "    def test_", "py"),
            expected_total(&c, "os2", Some("python"))
        );
    }

    #[test]
    fn lab_c3_missing_prerequisites_are_unavailable_with_a_reason() {
        let d = crate::tmp::TempDir::new("ref-missing");
        let e = Entry {
            id: "x".into(),
            project: "os2".into(),
            dir: "p".into(),
            runner: "cargo".into(),
            args: vec![],
            expect: 1,
            needs: vec!["cache".into()],
            cargo_home: None,
        };
        assert_eq!(
            run_entry(d.path(), &e),
            Status::Unavailable("cache is missing (untracked cache)".into())
        );
        let e2 = Entry { needs: vec![], ..e };
        assert!(
            matches!(run_entry(d.path(), &e2), Status::Unavailable(m) if m.contains("does not exist"))
        );
    }

    #[test]
    fn lab_c3_output_counters() {
        assert_eq!(
            count_output("python", "....\n----\nRan 4 tests in 0.1s\n\nOK\n"),
            4
        );
        assert_eq!(
            count_output("cargo", "test result: ok. 3 passed; 0 failed; 0 ignored\n"),
            3
        );
    }

    #[test]
    fn lab_c3_reference_evidence_cannot_satisfy_a_quartz_gate() {
        use crate::evidence::{Assertion, Mode, Record, Store, aggregate};
        use crate::repo::Revision;
        let d = crate::tmp::TempDir::new("ref-evidence");
        let s = Store::new(d.path());
        let rev = Revision {
            commit: "abc".into(),
            dirty: false,
        };
        let rec = Record {
            case_id: "BOOT-C6".into(),
            subtasks: vec![],
            revision: rev.clone(),
            input_hashes: Default::default(),
            command: vec!["reference".into()],
            seed: 0,
            target: "os2".into(),
            mode: Mode::Reference,
            assertions: vec![Assertion {
                name: "boots".into(),
                required: true,
                passed: true,
                detail: String::new(),
            }],
            run_id: "r".into(),
        };
        s.write(&rec).unwrap();
        assert!(aggregate(&s, "BOOT-C6", &["boots"], &rev, Mode::Qemu).is_err());
    }
}
