//! LAB-A3: keep Quartz safe, portable and `no_std`, and track unsafe crates apart.
//!
//! Every workspace member must be classified in `profiles/lab/layering.json`:
//!
//! * `safe-leaf`: `#![no_std]`, `#![forbid(unsafe_code)]`, no `std`, no `unsafe`, and
//!   dependencies only on other safe leaves or allow-listed external crates.
//! * `audited-unsafe`: `#![no_std]`; each `unsafe` block needs a `SAFETY:` comment.
//!   Counted and listed separately so reviewers see the whole unsafe surface.
//! * `host`: ordinary `std` tooling such as this crate.
//!
//! External crates are further restricted for Ring 0: see [`kernel_dependencies`].

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// These crates take no external dependency, directly or through another crate.
/// Deliberately not configurable in the policy file.
const ZERO_EXTERNAL: [&str; 2] = ["quartz-abi", "quartz-core"];

/// A crate's layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Portable, safe, `no_std`.
    SafeLeaf,
    /// Boundary crate that may use `unsafe` with justification.
    AuditedUnsafe,
    /// Host tooling.
    Host,
}

impl Class {
    fn parse(s: &str) -> Option<Class> {
        match s {
            "safe-leaf" => Some(Class::SafeLeaf),
            "audited-unsafe" => Some(Class::AuditedUnsafe),
            "host" => Some(Class::Host),
            _ => None,
        }
    }
}

/// One declared dependency, including its target filter.
#[derive(Clone, Debug)]
pub struct Dep {
    /// Dependency crate name.
    pub name: String,
    /// `cfg(...)` or triple restricting the dependency, if any.
    pub target: Option<String>,
}

/// A workspace crate as seen by the checker.
#[derive(Clone, Debug)]
pub struct CrateInfo {
    /// Package name.
    pub name: String,
    /// Directory holding `Cargo.toml`.
    pub dir: PathBuf,
    /// Declared layer.
    pub class: Class,
    /// Declared (not resolved) dependencies on every target.
    pub deps: Vec<Dep>,
}

/// Parsed policy file.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    /// Package name to layer.
    pub classes: BTreeMap<String, Class>,
    /// External crates allowed in Ring 3 crates.
    pub allowed_external: Vec<String>,
    /// Per-crate exceptions for crates linked into the kernel.
    pub ring0_external: BTreeMap<String, Vec<String>>,
}

/// Parse `profiles/lab/layering.json`.
pub fn parse_policy(text: &str) -> Result<Policy, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("layering policy: {e}"))?;
    let mut p = Policy::default();
    for (name, class) in v["crates"]
        .as_object()
        .ok_or("layering policy: missing `crates`")?
    {
        let c = class
            .as_str()
            .and_then(Class::parse)
            .ok_or_else(|| format!("layering policy: bad class for {name}"))?;
        p.classes.insert(name.clone(), c);
    }
    for e in v["allowed_external"]
        .as_array()
        .ok_or("layering policy: missing `allowed_external`")?
    {
        p.allowed_external.push(
            e.as_str()
                .ok_or("allowed_external entries must be strings")?
                .to_string(),
        );
    }
    for (name, list) in v["ring0_external"]
        .as_object()
        .ok_or("layering policy: missing `ring0_external`")?
    {
        let externals = list
            .as_array()
            .ok_or("ring0_external values must be arrays")?
            .iter()
            .map(|e| e.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or("ring0_external entries must be strings")?;
        p.ring0_external.insert(name.clone(), externals);
    }
    Ok(p)
}

/// Load workspace crates through `cargo metadata` (all targets, locked, offline-safe).
pub fn load_workspace(
    root: &Path,
    policy: &Policy,
) -> Result<(PathBuf, Vec<CrateInfo>, Vec<String>), String> {
    let out = Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--no-deps", "--locked"])
        .output()
        .map_err(|e| format!("cannot run cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let mut crates = vec![];
    let mut unclassified = vec![];
    for pkg in v["packages"].as_array().ok_or("metadata has no packages")? {
        let name = pkg["name"].as_str().unwrap_or_default().to_string();
        let manifest = PathBuf::from(pkg["manifest_path"].as_str().unwrap_or_default());
        let deps = pkg["dependencies"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|d| Dep {
                        name: d["name"].as_str().unwrap_or_default().to_string(),
                        target: d["target"].as_str().map(str::to_string),
                    })
                    .collect()
            })
            .unwrap_or_default();
        match policy.classes.get(&name) {
            Some(class) => crates.push(CrateInfo {
                name,
                dir: manifest.parent().map(Path::to_path_buf).unwrap_or_default(),
                class: *class,
                deps,
            }),
            None => unclassified.push(name),
        }
    }
    // Cargo reports absolute paths for both the manifests and workspace
    // even when ORION_ROOT is relative. Compare paths from the same source.
    let workspace = PathBuf::from(
        v["workspace_root"]
            .as_str()
            .ok_or("missing workspace root")?,
    );
    if !workspace.is_absolute() {
        return Err("invalid workspace root".into());
    }
    Ok((workspace, crates, unclassified))
}

/// Replace comments, strings and char literals with spaces, keeping line structure.
pub fn strip_non_code(src: &str) -> String {
    let b: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < b.len() && b[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < b.len() {
                if b[i] == '/' && b.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if b[i] == '*' && b.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(b[i]));
                    i += 1;
                }
            }
        } else if c == 'r'
            && matches!(next, Some('"') | Some('#'))
            && raw_string_len(&b, i).is_some()
        {
            let n = raw_string_len(&b, i).unwrap_or(1);
            for k in 0..n {
                out.push(blank(b[i + k]));
            }
            i += n;
        } else if c == '"' {
            out.push(' ');
            i += 1;
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' && i + 1 < b.len() {
                    out.push(' ');
                    i += 1;
                }
                out.push(blank(b[i]));
                i += 1;
            }
            out.push(' ');
            i += 1;
        } else if c == '\'' {
            // Char literal ('a', '\n', '\u{..}') versus lifetime ('a).
            let close = if next == Some('\\') {
                (i + 2..b.len().min(i + 12)).find(|&k| b[k] == '\'')
            } else if b.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match close {
                Some(k) => {
                    for _ in i..=k {
                        out.push(' ');
                    }
                    i = k + 1;
                }
                None => {
                    out.push(c);
                    i += 1;
                }
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn raw_string_len(b: &[char], start: usize) -> Option<usize> {
    let mut i = start + 1;
    let mut hashes = 0;
    while b.get(i) == Some(&'#') {
        hashes += 1;
        i += 1;
    }
    if b.get(i) != Some(&'"') {
        return None;
    }
    i += 1;
    while i < b.len() {
        if b[i] == '"' && (0..hashes).all(|k| b.get(i + 1 + k) == Some(&'#')) {
            return Some(i + 1 + hashes - start);
        }
        i += 1;
    }
    Some(b.len() - start)
}

/// 1-based line numbers where `word` occurs as a whole identifier in `code`.
pub fn word_lines(code: &str, word: &str) -> Vec<usize> {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut hits = vec![];
    for (n, line) in code.lines().enumerate() {
        let mut from = 0;
        while let Some(pos) = line[from..].find(word) {
            let s = from + pos;
            let e = s + word.len();
            let before = line[..s].chars().next_back();
            let after = line[e..].chars().next();
            if !before.is_some_and(ident) && !after.is_some_and(ident) {
                hits.push(n + 1);
            }
            from = e;
        }
    }
    hits
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Per-crate unsafe accounting for the report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnsafeInventory {
    /// Crate name to number of `unsafe` occurrences.
    pub per_crate: BTreeMap<String, usize>,
}

/// Findings plus the unsafe inventory.
#[derive(Clone, Debug, Default)]
pub struct LayerReport {
    /// Violations. Empty means the layering holds.
    pub violations: Vec<String>,
    /// Unsafe occurrences in audited crates.
    pub inventory: UnsafeInventory,
}

/// Check one crate's sources and dependencies against its class.
pub fn check_crate(c: &CrateInfo, all: &[CrateInfo], policy: &Policy, report: &mut LayerReport) {
    let mut files = vec![];
    rust_files(&c.dir.join("src"), &mut files);
    let manifest = fs::read_to_string(c.dir.join("Cargo.toml")).unwrap_or_default();
    let name = &c.name;

    if c.class != Class::Host {
        if !manifest.contains("[lints]") || !manifest.contains("workspace = true") {
            report.violations.push(format!(
                "{name}: Cargo.toml must opt in with `[lints] workspace = true`"
            ));
        }
        for d in &c.deps {
            let internal = all.iter().find(|o| o.name == d.name);
            let ok = match internal {
                Some(o) => match c.class {
                    Class::SafeLeaf => o.class == Class::SafeLeaf,
                    _ => o.class != Class::Host,
                },
                None => {
                    policy.allowed_external.contains(&d.name)
                        || policy
                            .ring0_external
                            .get(name)
                            .is_some_and(|l| l.contains(&d.name))
                }
            };
            if !ok {
                let target = d
                    .target
                    .as_deref()
                    .map(|t| format!(" (target {t})"))
                    .unwrap_or_default();
                report.violations.push(format!(
                    "{name}: dependency `{}`{target} is not allowed for a {:?} crate",
                    d.name, c.class
                ));
            }
        }
        let root_file = ["lib.rs", "main.rs"]
            .iter()
            .map(|f| c.dir.join("src").join(f))
            .find(|p| p.is_file());
        match root_file.and_then(|p| fs::read_to_string(p).ok()) {
            Some(text) => {
                let code = strip_non_code(&text);
                if !code.contains("#![no_std]") {
                    report
                        .violations
                        .push(format!("{name}: crate root must declare #![no_std]"));
                }
                if c.class == Class::SafeLeaf && !code.contains("#![forbid(unsafe_code)]") {
                    report.violations.push(format!(
                        "{name}: safe leaf must declare #![forbid(unsafe_code)]"
                    ));
                }
            }
            None => report
                .violations
                .push(format!("{name}: no src/lib.rs or src/main.rs")),
        }
    }

    let mut unsafe_count = 0;
    for f in &files {
        let Ok(text) = fs::read_to_string(f) else {
            continue;
        };
        let code = strip_non_code(&text);
        let rel = f
            .strip_prefix(&c.dir)
            .unwrap_or(f)
            .display()
            .to_string()
            .replace('\\', "/");
        if c.class != Class::Host {
            for line in word_lines(&code, "std") {
                let l = code.lines().nth(line - 1).unwrap_or("");
                if l.contains("std::") || l.contains("extern crate std") {
                    report.violations.push(format!(
                        "{name}: {rel}:{line} uses `std`; Quartz crates are no_std"
                    ));
                }
            }
        }
        let hits = word_lines(&code, "unsafe");
        match c.class {
            Class::SafeLeaf => {
                // `forbid(unsafe_code)` is an attribute argument (`unsafe_code`), not the keyword.
                for line in hits {
                    report.violations.push(format!(
                        "{name}: {rel}:{line} uses `unsafe` in a safe leaf crate"
                    ));
                }
            }
            Class::AuditedUnsafe => {
                unsafe_count += hits.len();
                let original: Vec<&str> = text.lines().collect();
                for line in hits {
                    let code_line = code.lines().nth(line - 1).unwrap_or("");
                    if !code_line.contains("unsafe {") && !code_line.contains("unsafe impl") {
                        continue; // `unsafe fn` and `unsafe extern` declare contracts, not blocks.
                    }
                    let lo = line.saturating_sub(4);
                    let justified = original[lo..line.min(original.len())]
                        .iter()
                        .any(|l| l.contains("SAFETY:"));
                    if !justified {
                        report.violations.push(format!(
                            "{name}: {rel}:{line} unsafe block without a `SAFETY:` comment"
                        ));
                    }
                }
            }
            Class::Host => {}
        }
    }
    if c.class == Class::AuditedUnsafe {
        report
            .inventory
            .per_crate
            .insert(name.clone(), unsafe_count);
    }
}

/// Check a set of crates. Pure over the supplied data, so fixtures can exercise it.
pub fn check_all(crates: &[CrateInfo], policy: &Policy) -> LayerReport {
    let mut report = LayerReport::default();
    for c in crates {
        check_crate(c, crates, policy, &mut report);
    }
    report
}

// Check all declared workspace edges, including optional and target-only
// dependencies. A library cannot indirectly reintroduce kernel internals.
fn user_dependencies(root: &Path, crates: &[CrateInfo]) -> Vec<String> {
    let mut errors = Vec::new();
    let user = root.join("user");
    let kernel = root.join("kernel");
    for app in crates.iter().filter(|c| c.dir.starts_with(&user)) {
        let mut pending = vec![app];
        let mut visited = std::collections::BTreeSet::new();
        while let Some(c) = pending.pop() {
            if !visited.insert(&c.name) {
                continue;
            }
            for dep in &c.deps {
                if let Some(next) = crates.iter().find(|n| n.name == dep.name) {
                    if next.dir.starts_with(&kernel) || next.name == "quartz-core" {
                        errors.push(format!(
                            "{}: forbidden kernel dependency {} via {}",
                            app.name, next.name, c.name
                        ));
                    } else {
                        pending.push(next);
                    }
                }
            }
        }
    }
    errors
}
// Walk every declared edge (normal, build, dev, optional and target-only) from
// `start`, calling `found` with each external dependency and the crate naming it.
fn external_closure<'a>(
    start: Vec<&'a CrateInfo>,
    crates: &'a [CrateInfo],
    mut found: impl FnMut(&'a CrateInfo, &'a Dep),
) {
    let mut pending = start;
    let mut visited = std::collections::BTreeSet::new();
    while let Some(c) = pending.pop() {
        if !visited.insert(&c.name) {
            continue;
        }
        for dep in &c.deps {
            match crates.iter().find(|n| n.name == dep.name) {
                Some(next) => pending.push(next),
                None => found(c, dep),
            }
        }
    }
}

/// Ring 0 dependency rules. Everything under `kernel/`, and everything it links,
/// may use an external crate only through a named `ring0_external` exception.
/// `quartz-core` and `quartz-abi` may use none at all. Ring 3 crates are covered
/// by `allowed_external` alone.
pub fn kernel_dependencies(root: &Path, crates: &[CrateInfo], policy: &Policy) -> Vec<String> {
    let mut errors = Vec::new();
    let kernel = root.join("kernel");
    for c in crates
        .iter()
        .filter(|c| ZERO_EXTERNAL.contains(&c.name.as_str()))
    {
        external_closure(vec![c], crates, |via, dep| {
            errors.push(format!(
                "{}: must have no external dependency, found `{}` via {}",
                c.name, dep.name, via.name
            ));
        });
    }
    let linked = crates
        .iter()
        .filter(|c| c.dir.starts_with(&kernel) || ZERO_EXTERNAL.contains(&c.name.as_str()))
        .collect();
    external_closure(linked, crates, |via, dep| {
        let excused = policy
            .ring0_external
            .get(&via.name)
            .is_some_and(|l| l.contains(&dep.name));
        if !excused && !ZERO_EXTERNAL.contains(&via.name.as_str()) {
            errors.push(format!(
                "{}: external dependency `{}` would be linked into the kernel",
                via.name, dep.name
            ));
        }
    });
    errors
}

/// Run the check for the real workspace, including unclassified members.
pub fn check_workspace(root: &Path) -> Result<LayerReport, String> {
    let text = fs::read_to_string(root.join("profiles/lab/layering.json"))
        .map_err(|e| format!("cannot read profiles/lab/layering.json: {e}"))?;
    let policy = parse_policy(&text)?;
    let (workspace, crates, unclassified) = load_workspace(root, &policy)?;
    let mut report = check_all(&crates, &policy);
    report
        .violations
        .extend(user_dependencies(&workspace, &crates));
    report
        .violations
        .extend(kernel_dependencies(&workspace, &crates, &policy));
    for u in unclassified {
        report.violations.push(format!(
            "{u}: workspace member is not classified in profiles/lab/layering.json"
        ));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(
        tag: &str,
        class: Class,
        lib: &str,
        deps: &[&str],
    ) -> (crate::tmp::TempDir, CrateInfo) {
        let dir = crate::tmp::TempDir::new(tag);
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname=\"x\"\n[lints]\nworkspace = true\n",
        )
        .unwrap();
        fs::write(dir.path().join("src/lib.rs"), lib).unwrap();
        let c = CrateInfo {
            name: tag.into(),
            dir: dir.path().to_path_buf(),
            class,
            deps: deps
                .iter()
                .map(|d| Dep {
                    name: d.to_string(),
                    target: None,
                })
                .collect(),
        };
        (dir, c)
    }

    const GOOD_LEAF: &str = "#![no_std]\n#![forbid(unsafe_code)]\npub fn f() -> u8 { 1 }\n";

    fn policy() -> Policy {
        Policy {
            classes: BTreeMap::new(),
            allowed_external: vec!["bitflags".into()],
            ring0_external: BTreeMap::new(),
        }
    }

    #[test]
    fn lab_a3_clean_leaf_passes() {
        let (_d, c) = fixture("leaf-ok", Class::SafeLeaf, GOOD_LEAF, &["bitflags"]);
        let r = check_all(&[c], &policy());
        assert!(r.violations.is_empty(), "{:?}", r.violations);
    }

    #[test]
    fn lab_a3_std_import_in_safe_leaf_fails() {
        let (_d, c) = fixture(
            "leaf-std",
            Class::SafeLeaf,
            "#![no_std]\n#![forbid(unsafe_code)]\nuse std::vec::Vec;\n",
            &[],
        );
        let r = check_all(&[c], &policy());
        assert!(
            r.violations.iter().any(|v| v.contains("uses `std`")),
            "{:?}",
            r.violations
        );
    }

    #[test]
    fn lab_a3_unsafe_in_safe_leaf_fails() {
        let src =
            "#![no_std]\n#![forbid(unsafe_code)]\npub fn f(p: *const u8) -> u8 { unsafe { *p } }\n";
        let (_d, c) = fixture("leaf-unsafe", Class::SafeLeaf, src, &[]);
        let r = check_all(&[c], &policy());
        assert!(
            r.violations.iter().any(|v| v.contains("uses `unsafe`")),
            "{:?}",
            r.violations
        );
    }

    #[test]
    fn lab_a3_missing_attributes_fail() {
        let (_d, c) = fixture("leaf-bare", Class::SafeLeaf, "pub fn f() {}\n", &[]);
        let r = check_all(&[c], &policy());
        assert!(r.violations.iter().any(|v| v.contains("#![no_std]")));
        assert!(
            r.violations
                .iter()
                .any(|v| v.contains("forbid(unsafe_code)"))
        );
    }

    #[test]
    fn lab_a3_comments_and_strings_do_not_trip_the_scanner() {
        let src = "#![no_std]\n#![forbid(unsafe_code)]\n// unsafe std::\n/* unsafe { } */\npub const S: &str = \"unsafe std::x\";\npub const R: &str = r#\"unsafe\"#;\npub fn f<'a>(x: &'a u8) -> char { let _ = x; 'u' }\n";
        let (_d, c) = fixture("leaf-text", Class::SafeLeaf, src, &[]);
        let r = check_all(&[c], &policy());
        assert!(r.violations.is_empty(), "{:?}", r.violations);
    }

    #[test]
    fn lab_a3_audited_hal_fixture_passes_and_is_inventoried() {
        let src = "#![no_std]\npub fn f(p: *const u8) -> u8 {\n    // SAFETY: caller guarantees p is valid.\n    unsafe { *p }\n}\n";
        let (_d, c) = fixture("hal-ok", Class::AuditedUnsafe, src, &[]);
        let r = check_all(&[c], &policy());
        assert!(r.violations.is_empty(), "{:?}", r.violations);
        assert_eq!(r.inventory.per_crate.get("hal-ok"), Some(&1));
    }

    #[test]
    fn lab_a3_unjustified_unsafe_in_hal_fails() {
        let src = "#![no_std]\npub fn f(p: *const u8) -> u8 { unsafe { *p } }\n";
        let (_d, c) = fixture("hal-bad", Class::AuditedUnsafe, src, &[]);
        let r = check_all(&[c], &policy());
        assert!(
            r.violations.iter().any(|v| v.contains("SAFETY")),
            "{:?}",
            r.violations
        );
    }

    #[test]
    fn user_f2_kernel_dependencies_are_forbidden_even_through_a_library() {
        let root = Path::new("workspace");
        let (_a, mut app) = fixture("renamed-app", Class::AuditedUnsafe, GOOD_LEAF, &["adapter"]);
        app.dir = root.join("user/services/future");
        let (_b, mut adapter) = fixture("adapter", Class::SafeLeaf, GOOD_LEAF, &["quartz-core"]);
        let (_c, mut core) = fixture("quartz-core", Class::SafeLeaf, GOOD_LEAF, &[]);
        core.dir = root.join("kernel/core");
        let mut crates = vec![app, adapter.clone(), core];
        assert_eq!(user_dependencies(root, &crates).len(), 1);
        adapter.deps.clear();
        crates[1] = adapter;
        assert!(user_dependencies(root, &crates).is_empty());
        crates[0].deps.push(Dep {
            name: "quartz-core".into(),
            target: Some("cfg(target_arch = \"aarch64\")".into()),
        });
        assert_eq!(user_dependencies(root, &crates).len(), 1);
        let report = check_workspace(&crate::repo::root()).unwrap();
        assert!(report.violations.is_empty(), "{:?}", report.violations);
    }
    #[test]
    fn lab_a3_user_f4_image_delegates_to_audited_x86_hal() {
        let p = parse_policy(include_str!("../../profiles/lab/layering.json")).unwrap();
        let (root, crates, _) = load_workspace(&crate::repo::root(), &p).unwrap();
        let package = |name: &str| crates.iter().find(|c| c.name == name).unwrap();
        let hal = package("quartz-x86");
        assert_eq!(hal.class, Class::AuditedUnsafe);
        assert_eq!(hal.dir, root.join("kernel/hal/x86_64"));
        assert!(hal.deps.iter().any(|d| d.name == "quartz-core"));
        let image = package("quartz-image");
        assert!(image.deps.iter().any(|d| d.name == hal.name));
        assert!(!image.deps.iter().any(|d| d.name == "quartz-core"));
        assert_eq!(package("quartz-core").class, Class::SafeLeaf);
    }
    #[test]
    fn user_f2_relative_cargo_root_still_checks_real_users() {
        let p = parse_policy(include_str!("../../profiles/lab/layering.json")).unwrap();
        let (root, mut crates, _) = load_workspace(Path::new("."), &p).unwrap();
        let app = crates.iter_mut().find(|c| c.name == "orion-init").unwrap();
        app.deps.push(Dep {
            name: "quartz-core".into(),
            target: None,
        });
        assert!(
            user_dependencies(&root, &crates)
                .iter()
                .any(|v| v.contains("orion-init"))
        );
    }
    #[test]
    fn lab_a3_dependency_direction_is_enforced() {
        let (_d1, hal) = fixture("hal", Class::AuditedUnsafe, "#![no_std]\n", &[]);
        let (_d2, core) = fixture("core", Class::SafeLeaf, GOOD_LEAF, &["hal"]);
        let r = check_all(&[hal, core], &policy());
        assert!(
            r.violations.iter().any(|v| v.contains("dependency `hal`")),
            "{:?}",
            r.violations
        );
    }

    #[test]
    fn lab_a3_unknown_external_dependency_fails_even_when_target_specific() {
        let (_d, mut c) = fixture("leaf-dep", Class::SafeLeaf, GOOD_LEAF, &[]);
        c.deps.push(Dep {
            name: "serde_json".into(),
            target: Some("cfg(unix)".into()),
        });
        let r = check_all(&[c], &policy());
        assert!(
            r.violations
                .iter()
                .any(|v| v.contains("serde_json") && v.contains("cfg(unix)")),
            "{:?}",
            r.violations
        );
    }

    #[test]
    fn lab_a3_core_and_abi_never_take_external_crates() {
        let root = Path::new("workspace");
        let mut p = policy();
        p.ring0_external
            .insert("quartz-core".into(), vec!["bitflags".into()]);
        p.ring0_external
            .insert("helper".into(), vec!["bitflags".into()]);
        let (_a, mut core) = fixture("quartz-core", Class::SafeLeaf, GOOD_LEAF, &["bitflags"]);
        core.dir = root.join("kernel/core");
        // Neither the allow list nor an exception in the policy file can excuse it.
        assert!(
            kernel_dependencies(root, &[core.clone()], &p)
                .iter()
                .any(|v| v.contains("quartz-core") && v.contains("bitflags"))
        );
        // Nor can it arrive through another crate.
        let (_b, mut abi) = fixture("quartz-abi", Class::SafeLeaf, GOOD_LEAF, &["helper"]);
        abi.dir = root.join("os-abi");
        let (_c, helper) = fixture("helper", Class::SafeLeaf, GOOD_LEAF, &["bitflags"]);
        assert!(
            kernel_dependencies(root, &[abi, helper], &p)
                .iter()
                .any(|v| v.contains("quartz-abi") && v.contains("via helper"))
        );
    }

    #[test]
    fn lab_a3_kernel_linked_crates_need_a_named_exception() {
        let root = Path::new("workspace");
        let mut p = policy(); // `bitflags` is allowed in Ring 3.
        let (_a, mut image) = fixture("image", Class::AuditedUnsafe, GOOD_LEAF, &["shared"]);
        image.dir = root.join("kernel/image");
        let (_b, mut shared) = fixture("shared", Class::SafeLeaf, GOOD_LEAF, &["bitflags"]);
        shared.dir = root.join("lib/shared");
        let (_c, mut app) = fixture("app", Class::AuditedUnsafe, GOOD_LEAF, &["bitflags"]);
        app.dir = root.join("user/app");
        let crates = [image, shared, app];
        let errors = kernel_dependencies(root, &crates, &p);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("shared") && errors[0].contains("bitflags"));
        p.ring0_external
            .insert("shared".into(), vec!["bitflags".into()]);
        assert!(kernel_dependencies(root, &crates, &p).is_empty());
    }

    #[test]
    fn lab_a3_template_passes_the_checker() {
        let root = crate::repo::root();
        let tmpl = root.join("templates/safe-leaf");
        let dir = crate::tmp::TempDir::new("template");
        fs::create_dir_all(dir.path().join("src")).unwrap();
        let manifest = fs::read_to_string(tmpl.join("Cargo.toml.tmpl"))
            .unwrap()
            .replace("{{name}}", "demo-leaf");
        fs::write(dir.path().join("Cargo.toml"), manifest).unwrap();
        fs::copy(tmpl.join("src/lib.rs.tmpl"), dir.path().join("src/lib.rs")).unwrap();
        let c = CrateInfo {
            name: "demo-leaf".into(),
            dir: dir.path().to_path_buf(),
            class: Class::SafeLeaf,
            deps: vec![],
        };
        let r = check_all(&[c], &policy());
        assert!(r.violations.is_empty(), "{:?}", r.violations);
    }

    #[test]
    fn lab_a3_real_workspace_is_clean() {
        let r = check_workspace(&crate::repo::root()).unwrap();
        assert!(r.violations.is_empty(), "{:?}", r.violations);
    }
}
