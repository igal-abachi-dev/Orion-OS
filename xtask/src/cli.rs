//! Command-line front end for `cargo xtask`.

use crate::cases::{self, Kind, Outcome};
use crate::exit::Exit;
use crate::{doctor, layering, repo, toolchain};
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const HELP: &str = "\
cargo xtask <command> [options]

Commands:
  help                         Show this text.
  doctor                       Report toolchain, QEMU and firmware inputs with exact paths.
  layering                     Check safe/unsafe/host crate layering (LAB-A3).
  image --arch x86_64 --profile live
                               Build and verify a disposable read-only Q35 disk.
  build --package P [--target T] [--profile dev|release] [--out DIR]
                               Build one workspace package in its own target directory.
  test-host [--case ID]        Run host checks. With no --case, run the whole unit suite.
  test-boot --arch x86_64|aarch64|all --case ID
                               Boot a case under QEMU in a disposable run directory.
  cases                        List every case in tests/cases.json.
  qdbg BUILD LOG               Decode a bounded lab log with a matching 16-digit build tag.
  secret-scan PATH             Fail if PATH holds private keys or credential-shaped strings.
  repro-check                  Build the host tool twice and compare the outputs.
  reference [--run]            Catalog (or run) the os1/os2 reference baseline; never a Quartz gate.
  ci                           Run the locked host and guest checks and write a job record.

Examples:
  cargo xtask doctor
  cargo xtask test-host --case LAB-B2
  cargo xtask test-boot --arch all --case LAB-C5
  cargo xtask build --package xtask --profile release --out out/build

Exit status: 0 pass, 1 failed, 2 usage, 3 unknown case, 4 empty selection,
5 blocked by the environment, 6 malformed manifest.
";

/// Parsed options: `--key value` pairs, bare flags and positionals.
#[derive(Debug, Default)]
pub struct Args {
    /// Positional arguments.
    pub positional: Vec<String>,
    opts: Vec<(String, Option<String>)>,
}

impl Args {
    /// Parse, accepting only `allowed_values` (take a value) and `allowed_flags`.
    pub fn parse(
        args: &[String],
        allowed_values: &[&str],
        allowed_flags: &[&str],
    ) -> Result<Args, String> {
        let mut out = Args::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                if allowed_flags.contains(&name) {
                    out.opts.push((name.to_string(), None));
                } else if allowed_values.contains(&name) {
                    let v = it.next().ok_or_else(|| format!("--{name} needs a value"))?;
                    out.opts.push((name.to_string(), Some(v.clone())));
                } else {
                    return Err(format!("unknown option --{name}"));
                }
            } else {
                out.positional.push(a.clone());
            }
        }
        Ok(out)
    }

    /// Value of `--name`.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.opts
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| v.as_deref())
    }

    /// Whether the flag was given.
    pub fn flag(&self, name: &str) -> bool {
        self.opts.iter().any(|(k, v)| k == name && v.is_none())
    }
}

fn usage_error(msg: &str) -> Exit {
    eprintln!("error: {msg}\n\nRun `cargo xtask help` for usage.");
    Exit::Usage
}

/// Binary entry point.
pub fn main_entry() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run(&args).into()
}

/// Dispatch a command line.
pub fn run(args: &[String]) -> Exit {
    let Some((cmd, rest)) = args.split_first() else {
        print!("{HELP}");
        return Exit::Ok;
    };
    match cmd.as_str() {
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Exit::Ok
        }
        "qdbg" => {
            let [build, path] = rest else {
                return usage_error("qdbg BUILD LOG");
            };
            match crate::qdbg::file(std::path::Path::new(path), build) {
                Ok(lines) => {
                    for line in lines {
                        println!("{line}")
                    }
                    Exit::Ok
                }
                Err(reason) => {
                    eprintln!("qdbg rejected capture ({reason})");
                    Exit::Failed
                }
            }
        }
        "doctor" => cmd_doctor(rest),
        "image" => {
            let Ok(a) = Args::parse(rest, &["arch", "profile"], &[]) else {
                return usage_error("invalid image options");
            };
            if !a.positional.is_empty()
                || a.value("arch") != Some("x86_64")
                || a.value("profile") != Some("live")
            {
                return usage_error("image --arch x86_64 --profile live");
            }
            match crate::image::live::image(&repo::root()) {
                Ok(path) => {
                    println!("{path}");
                    Exit::Ok
                }
                Err(e) => {
                    eprintln!("image: {e}");
                    Exit::Failed
                }
            }
        }
        "layering" => cmd_layering(rest),
        "build" => cmd_build(rest),
        "test-host" => cmd_test(rest, Kind::Host),
        "test-boot" => cmd_test(rest, Kind::Boot),
        "cases" => cmd_cases(rest),
        other => crate::extra::dispatch(other, rest)
            .unwrap_or_else(|| usage_error(&format!("unknown command `{other}`"))),
    }
}

fn cmd_doctor(rest: &[String]) -> Exit {
    if let Err(e) = Args::parse(rest, &[], &[]) {
        return usage_error(&e);
    }
    let d = doctor::report(&repo::root());
    print!("{}", d.text);
    if d.ok { Exit::Ok } else { Exit::Failed }
}

fn cmd_layering(rest: &[String]) -> Exit {
    if let Err(e) = Args::parse(rest, &[], &[]) {
        return usage_error(&e);
    }
    match layering::check_workspace(&repo::root()) {
        Err(e) => {
            eprintln!("layering: {e}");
            Exit::Failed
        }
        Ok(r) => {
            for (name, n) in &r.inventory.per_crate {
                println!("unsafe inventory: {name}: {n} occurrence(s)");
            }
            for v in &r.violations {
                eprintln!("layering violation: {v}");
            }
            if r.violations.is_empty() {
                println!("layering: ok");
                Exit::Ok
            } else {
                Exit::Failed
            }
        }
    }
}

/// Targets the build command accepts, in addition to the host.
pub fn is_known_target(t: &str) -> bool {
    toolchain::REQUIRED_TARGETS.contains(&t)
}

fn cmd_build(rest: &[String]) -> Exit {
    let a = match Args::parse(rest, &["package", "target", "profile", "out"], &[]) {
        Ok(a) => a,
        Err(e) => return usage_error(&e),
    };
    let Some(package) = a.value("package") else {
        return usage_error("build needs --package");
    };
    let profile = a.value("profile").unwrap_or("dev");
    if !matches!(profile, "dev" | "release") {
        return usage_error("--profile must be dev or release");
    }
    let root = repo::root();
    let target = a.value("target");
    if let Some(t) = target {
        if !is_known_target(t) {
            return usage_error(&format!(
                "unknown target `{t}`; expected one of {}",
                toolchain::REQUIRED_TARGETS.join(", ")
            ));
        }
    }
    let out: PathBuf = a
        .value("out")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo::out_dir(&root).join("build"));
    let out = if out.is_absolute() {
        out
    } else {
        root.join(out)
    };
    // Host and each guest target get their own target directory.
    let kind = target.unwrap_or("host");
    let target_dir = out.join("cargo").join(kind);
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&root)
        .args([
            "build",
            "--locked",
            "--package",
            package,
            "--profile",
            profile,
        ])
        .arg("--target-dir")
        .arg(&target_dir);
    if let Some(t) = target {
        cmd.args(["--target", t]);
    }
    println!(
        "build: {package} ({kind}, {profile}) -> {}",
        target_dir.display()
    );
    match cmd.status() {
        Ok(s) if s.success() => Exit::Ok,
        Ok(_) => Exit::Failed,
        Err(e) => {
            eprintln!("cannot run cargo: {e}");
            Exit::Blocked
        }
    }
}

fn cmd_cases(rest: &[String]) -> Exit {
    if let Err(e) = Args::parse(rest, &[], &[]) {
        return usage_error(&e);
    }
    let root = repo::root();
    match cases::load(&root) {
        Err(e) => {
            eprintln!("{e}");
            Exit::Manifest
        }
        Ok(m) => {
            for c in &m.cases {
                let how = match &c.run {
                    cases::Run::CargoTest { filter, .. } => format!("cargo test {filter}"),
                    cases::Run::Script { path, .. } => format!("script {path}"),
                    cases::Run::Builtin { name } => format!("builtin {name}"),
                };
                println!(
                    "{:<14} {:<5} {}{}",
                    c.id,
                    if c.kind == Kind::Host { "host" } else { "boot" },
                    how,
                    if c.fixture { "  [fixture]" } else { "" }
                );
            }
            Exit::Ok
        }
    }
}

fn cmd_test(rest: &[String], kind: Kind) -> Exit {
    let allowed: &[&str] = if kind == Kind::Boot {
        &["arch", "case"]
    } else {
        &["case"]
    };
    let a = match Args::parse(rest, allowed, &[]) {
        Ok(a) => a,
        Err(e) => return usage_error(&e),
    };
    if !a.positional.is_empty() {
        return usage_error(&format!("unexpected argument `{}`", a.positional[0]));
    }
    let root = repo::root();
    let manifest = match cases::load(&root) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return Exit::Manifest;
        }
    };
    let backlog = std::fs::read_to_string(root.join("backlog.md")).unwrap_or_default();
    let problems = cases::validate(&manifest, &backlog, &root);
    if !problems.is_empty() {
        for p in &problems {
            eprintln!("manifest: {p}");
        }
        return Exit::Manifest;
    }
    let Some(id) = a.value("case") else {
        if kind == Kind::Boot {
            return usage_error("test-boot needs --case");
        }
        return run_whole_suite(&root);
    };
    let Some(case) = manifest.find(id) else {
        eprintln!("unknown case `{id}`. Known cases: run `cargo xtask cases`.");
        return Exit::UnknownCase;
    };
    if case.kind != kind {
        return usage_error(&format!(
            "case {id} is a {} case; use {}",
            if case.kind == Kind::Host {
                "host"
            } else {
                "boot"
            },
            if case.kind == Kind::Host {
                "test-host"
            } else {
                "test-boot"
            }
        ));
    }
    let archs: Vec<String> = if kind == Kind::Boot {
        match a.value("arch") {
            None => return usage_error("test-boot needs --arch x86_64|aarch64|all"),
            Some("all") => case.archs.clone(),
            Some(x) if case.archs.iter().any(|c| c == x) => vec![x.to_string()],
            Some(x) => {
                return usage_error(&format!(
                    "case {id} does not support arch `{x}` (supports {})",
                    case.archs.join(", ")
                ));
            }
        }
    } else {
        vec![]
    };
    let builtin = |name: &str, arch: Option<&str>| crate::extra::run_builtin(name, arch);
    let mut worst = Exit::Ok;
    let runs: Vec<Option<&str>> = if archs.is_empty() {
        vec![None]
    } else {
        archs.iter().map(|s| Some(s.as_str())).collect()
    };
    for arch in runs {
        let label = arch
            .map(|a| format!("{id} [{a}]"))
            .unwrap_or_else(|| id.to_string());
        let outcome = cases::run_case(&root, case, arch, &builtin);
        let exit = outcome.exit();
        match &outcome {
            Outcome::Pass { ran } => println!("PASS    {label} ({ran} test(s))"),
            Outcome::Fail(why) => println!("FAIL    {label}\n{why}"),
            Outcome::Empty => {
                println!("EMPTY   {label}: the selection ran no tests; an empty run is not a pass")
            }
            Outcome::Blocked(why) => println!("BLOCKED {label}: {why}"),
        }
        if exit != Exit::Ok && (worst == Exit::Ok || exit == Exit::Failed) {
            worst = exit;
        }
    }
    worst
}

fn run_whole_suite(root: &std::path::Path) -> Exit {
    let status = Command::new("cargo")
        .current_dir(root)
        .args(["test", "--locked", "--workspace", "--target-dir"])
        .arg(cases::nested_target_dir(root))
        .status();
    match status {
        Ok(s) if s.success() => Exit::Ok,
        Ok(_) => Exit::Failed,
        Err(e) => {
            eprintln!("cannot run cargo: {e}");
            Exit::Blocked
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn lab_a1_help_and_no_args_succeed_without_qemu() {
        assert_eq!(run(&s(&["help"])), Exit::Ok);
        assert_eq!(run(&[]), Exit::Ok);
    }

    #[test]
    fn lab_a1_metadata_lists_only_production_members() {
        let out = Command::new("cargo")
            .current_dir(repo::root())
            .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let mut names: Vec<&str> = v["packages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "orion-elf",
                "orion-init",
                "orion-rt",
                "quartz-abi",
                "quartz-boot",
                "quartz-core",
                "quartz-image",
                "quartz-x86",
                "stardust-ipc",
                "xtask"
            ]
        );
        assert_eq!(
            v["workspace_default_members"],
            serde_json::json!([v["packages"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == "xtask")
                .unwrap()["id"]])
        );
    }

    #[test]
    fn lab_a1_unknown_command_is_nonzero() {
        assert_eq!(run(&s(&["frobnicate"])), Exit::Usage);
        assert_ne!(Exit::Usage.code(), 0);
    }

    #[test]
    fn lab_a4_option_parser_rejects_unknown_and_valueless() {
        assert!(Args::parse(&s(&["--nope"]), &["case"], &[]).is_err());
        assert!(
            Args::parse(&s(&["--case"]), &["case"], &[])
                .unwrap_err()
                .contains("needs a value")
        );
        let a = Args::parse(&s(&["--case", "LAB-A1", "--run"]), &["case"], &["run"]).unwrap();
        assert_eq!(a.value("case"), Some("LAB-A1"));
        assert!(a.flag("run"));
    }

    #[test]
    fn lab_a4_unknown_case_and_wrong_kind_have_distinct_results() {
        assert_eq!(
            run(&s(&["test-host", "--case", "LAB-Z9"])),
            Exit::UnknownCase
        );
        assert_eq!(
            run(&s(&["test-boot", "--arch", "x86_64", "--case", "LAB-A4"])),
            Exit::Usage
        );
        assert_eq!(run(&s(&["test-boot", "--case", "LAB-A4"])), Exit::Usage);
        assert_eq!(run(&s(&["test-host", "--bogus"])), Exit::Usage);
    }

    #[test]
    fn lab_a4_known_targets() {
        assert!(is_known_target("aarch64-unknown-none-softfloat"));
        assert!(!is_known_target("riscv64gc-unknown-none-elf"));
        assert_eq!(
            run(&s(&["build", "--package", "xtask", "--target", "bogus"])),
            Exit::Usage
        );
        assert_eq!(run(&s(&["build"])), Exit::Usage);
    }
}
