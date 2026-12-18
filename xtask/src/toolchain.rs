//! LAB-A2: the pinned compiler and target matrix, and a preflight over them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What `rust-toolchain.toml` pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// Toolchain channel, e.g. `1.100.0`.
    pub channel: String,
    /// Required `rustup component`s.
    pub components: Vec<String>,
    /// Required compilation targets.
    pub targets: Vec<String>,
}

/// Targets Orion needs. Host first. Kept in code too so a deleted pin cannot hide a gap.
pub const REQUIRED_TARGETS: &[&str] = &[
    "x86_64-unknown-none",
    "x86_64-unknown-uefi",
    "aarch64-unknown-none-softfloat",
    "aarch64-unknown-uefi",
];

/// Parse the subset of TOML used by `rust-toolchain.toml`.
pub fn parse_pin(text: &str) -> Result<Pin, String> {
    let mut pin = Pin {
        channel: String::new(),
        components: vec![],
        targets: vec![],
    };
    let mut current: Option<&'static str> = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() || (line.starts_with('[') && !line.contains('=') && current.is_none()) {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            current = match key {
                "channel" => {
                    pin.channel = quoted(value)
                        .into_iter()
                        .next()
                        .ok_or("channel is not a string")?;
                    None
                }
                "components" => Some("components"),
                "targets" => Some("targets"),
                _ => None,
            };
            if let Some(which) = current {
                push(&mut pin, which, value);
                if value.contains(']') {
                    current = None;
                }
            }
        } else if let Some(which) = current {
            push(&mut pin, which, line);
            if line.contains(']') {
                current = None;
            }
        }
    }
    if pin.channel.is_empty() {
        return Err("rust-toolchain.toml has no channel".into());
    }
    Ok(pin)
}

fn push(pin: &mut Pin, which: &str, text: &str) {
    let items = quoted(text);
    match which {
        "components" => pin.components.extend(items),
        _ => pin.targets.extend(items),
    }
}

fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

/// A preflight result: blocking problems and informational lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Findings that make a build unsafe or unreproducible.
    pub problems: Vec<String>,
    /// Human-readable facts such as the active compiler.
    pub facts: Vec<String>,
}

impl Report {
    /// True when nothing blocks a build.
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Pure check of a pin against what is installed. Separate from I/O for testing.
pub fn check(pin: &Pin, active_release: &str, installed_targets: &[String]) -> Report {
    let mut r = Report::default();
    r.facts.push(format!("pinned toolchain {}", pin.channel));
    r.facts.push(format!("active rustc {active_release}"));
    if pin.channel != active_release {
        r.problems.push(format!(
            "active compiler is {active_release} but rust-toolchain.toml pins {}. \
             Run `rustup toolchain install {}` and invoke cargo from the repository root.",
            pin.channel, pin.channel
        ));
    }
    let mut wanted: Vec<&str> = REQUIRED_TARGETS.to_vec();
    for t in &pin.targets {
        if !wanted.contains(&t.as_str()) {
            wanted.push(t);
        }
    }
    for t in REQUIRED_TARGETS {
        if !pin.targets.iter().any(|p| p == t) {
            r.problems.push(format!(
                "rust-toolchain.toml does not list required target {t}"
            ));
        }
    }
    for t in wanted {
        if installed_targets.iter().any(|i| i == t) {
            r.facts.push(format!("target {t}: installed"));
        } else {
            r.problems.push(format!(
                "target {t} is not installed for toolchain {}. \
                 Run: rustup target add {t} --toolchain {}",
                pin.channel, pin.channel
            ));
        }
    }
    r
}

/// Targets whose standard library directory exists under `sysroot`.
pub fn installed_targets(sysroot: &Path) -> Vec<String> {
    let mut out = vec![];
    if let Ok(entries) = fs::read_dir(sysroot.join("lib").join("rustlib")) {
        for e in entries.flatten() {
            if e.path().join("lib").is_dir() {
                out.push(e.file_name().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

/// Ask the compiler cargo would use from `root` (honours rust-toolchain.toml).
pub fn probe(root: &Path) -> Result<(String, PathBuf), String> {
    let run = |args: &[&str]| -> Result<String, String> {
        let out = Command::new("rustc")
            .current_dir(root)
            .args(args)
            .output()
            .map_err(|e| format!("cannot run rustc: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let version = run(&["-vV"])?;
    let release = version
        .lines()
        .find_map(|l| l.strip_prefix("release: "))
        .ok_or("rustc -vV has no release line")?
        .trim()
        .to_string();
    let sysroot = PathBuf::from(run(&["--print", "sysroot"])?.trim());
    Ok((release, sysroot))
}

/// Full preflight for the repository at `root`.
pub fn preflight(root: &Path) -> Report {
    let text = match fs::read_to_string(root.join("rust-toolchain.toml")) {
        Ok(t) => t,
        Err(e) => {
            return Report {
                problems: vec![format!("cannot read rust-toolchain.toml: {e}")],
                facts: vec![],
            };
        }
    };
    let pin = match parse_pin(&text) {
        Ok(p) => p,
        Err(e) => {
            return Report {
                problems: vec![e],
                facts: vec![],
            };
        }
    };
    match probe(root) {
        Ok((release, sysroot)) => check(&pin, &release, &installed_targets(&sysroot)),
        Err(e) => Report {
            problems: vec![format!("rustc probe failed: {e}")],
            facts: vec![],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = r#"
[toolchain]
channel = "1.100.0"
profile = "minimal"
components = ["rustfmt", "clippy"]
targets = [
  "x86_64-unknown-none",   # kernel
  "x86_64-unknown-uefi",
  "aarch64-unknown-none-softfloat",
  "aarch64-unknown-uefi",
]
"#;

    fn all() -> Vec<String> {
        REQUIRED_TARGETS.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn lab_a2_parses_pin() {
        let p = parse_pin(PIN).unwrap();
        assert_eq!(p.channel, "1.100.0");
        assert_eq!(p.components, ["rustfmt", "clippy"]);
        assert_eq!(p.targets.len(), 4);
    }

    #[test]
    fn lab_a2_clean_environment_reports_pin_and_targets() {
        let r = check(&parse_pin(PIN).unwrap(), "1.100.0", &all());
        assert!(r.ok(), "{:?}", r.problems);
        assert!(
            r.facts
                .iter()
                .any(|f| f.contains("pinned toolchain 1.100.0"))
        );
        assert!(
            r.facts
                .iter()
                .any(|f| f.contains("aarch64-unknown-none-softfloat: installed"))
        );
    }

    #[test]
    fn lab_a2_missing_arm_library_is_actionable() {
        let mut have = all();
        have.retain(|t| t != "aarch64-unknown-none-softfloat");
        let r = check(&parse_pin(PIN).unwrap(), "1.100.0", &have);
        assert!(!r.ok());
        assert!(
            r.problems.iter().any(|p| p
                .contains("rustup target add aarch64-unknown-none-softfloat --toolchain 1.100.0")),
            "{:?}",
            r.problems
        );
    }

    #[test]
    fn lab_a2_wrong_compiler_is_rejected() {
        let r = check(&parse_pin(PIN).unwrap(), "1.99.1", &all());
        assert!(r.problems.iter().any(|p| p.contains("pins 1.100.0")));
    }

    #[test]
    fn lab_a2_pin_missing_a_required_target_is_rejected() {
        let mut p = parse_pin(PIN).unwrap();
        p.targets.retain(|t| t != "aarch64-unknown-uefi");
        let r = check(&p, "1.100.0", &all());
        assert!(
            r.problems
                .iter()
                .any(|m| m.contains("does not list required target aarch64-unknown-uefi"))
        );
    }

    #[test]
    fn lab_a2_the_checked_in_pin_matches_the_plan() {
        let text =
            std::fs::read_to_string(crate::repo::root().join("rust-toolchain.toml")).unwrap();
        let p = parse_pin(&text).unwrap();
        assert_eq!(p.channel, "1.100.0");
        for t in REQUIRED_TARGETS {
            assert!(p.targets.iter().any(|x| x == t), "{t}");
        }
    }
}
