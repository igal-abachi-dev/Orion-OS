//! LAB-B2: resolve QEMU and firmware identities from a reviewed manifest.
//!
//! Resolution order for every item: explicit environment override, the Windows
//! install location from the plan, then (x86 vars only) the documented local
//! exception. Nothing is downloaded and builds are never mixed: a code image and a
//! vars template must belong to the same reviewed pair.

use crate::hashing::sha256_file;
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A reviewed firmware artifact.
#[derive(Clone, Debug)]
pub struct Artifact {
    /// Manifest ID.
    pub id: String,
    /// `x86_64` or `aarch64`.
    pub arch: String,
    /// `code` or `vars`.
    pub role: String,
    /// Secure Boot capable image.
    pub secure: bool,
    /// Canonical file name in the QEMU share directory.
    pub file: String,
    /// Exact size in bytes.
    pub size: u64,
    /// Lower-case SHA-256.
    pub sha256: String,
    /// Review state, see docs/decisions/inputs.md.
    pub review: String,
    /// Repo-relative fallback location, for the documented local exception.
    pub local_fallback: Option<String>,
}

/// A reviewed code + vars pair.
#[derive(Clone, Debug)]
pub struct Pair {
    /// Pair ID.
    pub id: String,
    /// Architecture.
    pub arch: String,
    /// Artifact ID of the code image.
    pub code: String,
    /// Artifact ID of the vars template.
    pub vars: String,
}

/// The reviewed-inputs manifest.
#[derive(Clone, Debug)]
pub struct InputManifest {
    /// QEMU versions accepted for lab runs.
    pub accepted_qemu: Vec<String>,
    /// Default Windows QEMU directory.
    pub qemu_dir: PathBuf,
    /// Firmware artifacts.
    pub artifacts: Vec<Artifact>,
    /// Reviewed pairs.
    pub pairs: Vec<Pair>,
}

impl InputManifest {
    /// Parse `profiles/lab/inputs.json`.
    pub fn parse(text: &str) -> Result<InputManifest, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("inputs.json: {e}"))?;
        let st = |v: &Value, k: &str| {
            v[k].as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("inputs.json: missing `{k}`"))
        };
        let mut artifacts = vec![];
        for a in v["firmware"]
            .as_array()
            .ok_or("inputs.json: missing `firmware`")?
        {
            let sha = st(a, "sha256")?;
            if sha.len() != 64
                || !sha
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            {
                return Err(format!("inputs.json: bad sha256 for {}", st(a, "id")?));
            }
            artifacts.push(Artifact {
                id: st(a, "id")?,
                arch: st(a, "arch")?,
                role: st(a, "role")?,
                secure: a["secure"].as_bool().unwrap_or(false),
                file: st(a, "file")?,
                size: a["size"].as_u64().ok_or("inputs.json: missing size")?,
                sha256: sha,
                review: st(a, "review")?,
                local_fallback: a["local_fallback"].as_str().map(str::to_string),
            });
        }
        let mut pairs = vec![];
        for p in v["pairs"]
            .as_array()
            .ok_or("inputs.json: missing `pairs`")?
        {
            let pair = Pair {
                id: st(p, "id")?,
                arch: st(p, "arch")?,
                code: st(p, "code")?,
                vars: st(p, "vars")?,
            };
            for id in [&pair.code, &pair.vars] {
                if !artifacts.iter().any(|a| &a.id == id) {
                    return Err(format!(
                        "inputs.json: pair {} names unknown artifact {id}",
                        pair.id
                    ));
                }
            }
            pairs.push(pair);
        }
        Ok(InputManifest {
            accepted_qemu: v["qemu"]["accepted_versions"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            qemu_dir: PathBuf::from(
                v["qemu"]["windows_dir"]
                    .as_str()
                    .unwrap_or("C:\\Program Files\\qemu"),
            ),
            artifacts,
            pairs,
        })
    }

    /// Load from the repository.
    pub fn load(root: &Path) -> Result<InputManifest, String> {
        let text = std::fs::read_to_string(root.join("profiles/lab/inputs.json"))
            .map_err(|e| format!("cannot read profiles/lab/inputs.json: {e}"))?;
        InputManifest::parse(&text)
    }

    fn artifact(&self, id: &str) -> Option<&Artifact> {
        self.artifacts.iter().find(|a| a.id == id)
    }

    fn pair(&self, id: &str) -> Option<&Pair> {
        self.pairs.iter().find(|p| p.id == id)
    }
}

/// Environment lookup, injectable for tests.
pub type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// Where to look, in order, for one file.
#[derive(Clone, Debug)]
pub struct Search {
    /// What is being looked for, for messages.
    pub what: String,
    /// Environment variable that overrides.
    pub env_var: &'static str,
    /// Candidate paths in priority order.
    pub candidates: Vec<PathBuf>,
}

/// A verified file.
#[derive(Clone, Debug)]
pub struct Verified {
    /// Resolved path.
    pub path: PathBuf,
    /// Manifest ID it matched.
    pub id: String,
    /// SHA-256.
    pub sha256: String,
    /// Size in bytes.
    pub size: u64,
}

/// Firmware selected for one boot profile.
#[derive(Clone, Debug)]
pub struct Firmware {
    /// Reviewed pair ID.
    pub pair: String,
    /// Read-only code image.
    pub code: Verified,
    /// Template copied per run; never attached directly.
    pub vars: Verified,
}

fn env_var_names(arch: &str) -> (&'static str, &'static str) {
    if arch == "x86_64" {
        ("OVMF_CODE", "OVMF_VARS")
    } else {
        ("AAVMF_CODE", "AAVMF_VARS")
    }
}

fn share_dir(m: &InputManifest, env: Env<'_>) -> PathBuf {
    env("ORION_QEMU_SHARE")
        .map(PathBuf::from)
        .unwrap_or_else(|| m.qemu_dir.join("share"))
}

/// Candidate list for one artifact.
pub fn search_for(m: &InputManifest, a: &Artifact, root: &Path, env: Env<'_>) -> Search {
    let (code_var, vars_var) = env_var_names(&a.arch);
    let var = if a.role == "code" { code_var } else { vars_var };
    let var = if a.secure { "OVMF_CODE_SECURE" } else { var };
    let mut candidates = vec![];
    if let Some(p) = env(var) {
        candidates.push(PathBuf::from(p));
    }
    candidates.push(share_dir(m, env).join(&a.file));
    if let Some(f) = &a.local_fallback {
        candidates.push(root.join(f));
    }
    Search {
        what: format!("{} {} ({})", a.arch, a.role, a.file),
        env_var: var,
        candidates,
    }
}

/// Resolve and verify one artifact. Errors name exact files.
pub fn resolve_artifact(
    m: &InputManifest,
    a: &Artifact,
    root: &Path,
    env: Env<'_>,
) -> Result<Verified, String> {
    let search = search_for(m, a, root, env);
    let explicit = env(search.env_var).map(PathBuf::from);
    let found = if let Some(p) = &explicit {
        // An explicit override never silently falls through to another file.
        p.is_file().then(|| p.clone())
    } else {
        search.candidates.iter().find(|p| p.is_file()).cloned()
    };
    let Some(path) = found else {
        let looked: Vec<String> = match &explicit {
            Some(p) => vec![format!("{} (from {})", p.display(), search.env_var)],
            None => search
                .candidates
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
        };
        return Err(format!(
            "missing {}: looked for {}. Set {} to a verified file.",
            search.what,
            looked.join(", "),
            search.env_var
        ));
    };
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    let actual = sha256_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if actual == a.sha256 && size == a.size {
        return Ok(Verified {
            path,
            id: a.id.clone(),
            sha256: actual,
            size,
        });
    }
    if let Some(other) = m
        .artifacts
        .iter()
        .find(|o| o.sha256 == actual && o.id != a.id)
    {
        return Err(format!(
            "{} is {} ({} {}) but {} is required here. Wrong architecture or role.",
            path.display(),
            other.file,
            other.arch,
            other.role,
            a.file
        ));
    }
    if size != a.size {
        return Err(format!(
            "{} has size {size} but reviewed {} is {} bytes (substituted or truncated)",
            path.display(),
            a.file,
            a.size
        ));
    }
    Err(format!(
        "{} sha256 is {actual} but reviewed {} is {} (substituted build)",
        path.display(),
        a.file,
        a.sha256
    ))
}

/// Resolve the code and vars for a reviewed pair and confirm they belong together.
pub fn resolve_pair(
    m: &InputManifest,
    pair_id: &str,
    root: &Path,
    env: Env<'_>,
) -> Result<Firmware, String> {
    let pair = m
        .pair(pair_id)
        .ok_or_else(|| format!("unknown firmware pair {pair_id}"))?;
    let code_a = m.artifact(&pair.code).ok_or("manifest inconsistency")?;
    let vars_a = m.artifact(&pair.vars).ok_or("manifest inconsistency")?;
    let code = resolve_artifact(m, code_a, root, env)?;
    let vars = resolve_artifact(m, vars_a, root, env)?;
    // Both halves matched reviewed hashes for this very pair, so builds are not mixed.
    Ok(Firmware {
        pair: pair.id.clone(),
        code,
        vars,
    })
}

/// Which QEMU executable serves `arch`.
pub fn qemu_exe(m: &InputManifest, arch: &str, env: Env<'_>) -> Result<PathBuf, String> {
    let (var, name) = match arch {
        "x86_64" => ("ORION_QEMU_X86_64", "qemu-system-x86_64.exe"),
        "aarch64" => ("ORION_QEMU_AARCH64", "qemu-system-aarch64.exe"),
        other => return Err(format!("unsupported architecture {other}")),
    };
    let path = env(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| m.qemu_dir.join(name));
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "missing QEMU executable {} (override with {var})",
            path.display()
        ))
    }
}

/// Parse `QEMU emulator version X.Y.Z (...)`.
pub fn parse_qemu_version(output: &str) -> Option<String> {
    let rest = output.lines().next()?.split("version ").nth(1)?;
    Some(rest.split_whitespace().next()?.to_string())
}

/// Run `exe --version` and return the version string.
pub fn qemu_version(exe: &Path) -> Result<String, String> {
    let out = Command::new(exe)
        .arg("--version")
        .output()
        .map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
    parse_qemu_version(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| {
        format!(
            "{} --version printed no recognizable version",
            exe.display()
        )
    })
}

/// Everything needed to launch one architecture.
#[derive(Clone, Debug)]
pub struct Toolset {
    /// Architecture.
    pub arch: String,
    /// QEMU executable.
    pub qemu: PathBuf,
    /// Reported QEMU version.
    pub qemu_version: String,
    /// SHA-256 of the QEMU executable, recorded as evidence.
    pub qemu_sha256: String,
    /// Verified firmware.
    pub firmware: Firmware,
}

/// Resolve and verify everything for `arch` with the standard (non-secure) pair.
pub fn resolve_toolset(
    m: &InputManifest,
    arch: &str,
    root: &Path,
    env: Env<'_>,
    secure: bool,
) -> Result<Toolset, String> {
    let qemu = qemu_exe(m, arch, env)?;
    let version = qemu_version(&qemu)?;
    if !m.accepted_qemu.contains(&version) && env("ORION_ACCEPT_QEMU_VERSION").is_none() {
        return Err(format!(
            "{} reports QEMU {version}; reviewed versions are {}. Review the build, then add it to profiles/lab/inputs.json or set ORION_ACCEPT_QEMU_VERSION=1 for a one-off.",
            qemu.display(),
            m.accepted_qemu.join(", ")
        ));
    }
    let pair = match (arch, secure) {
        ("x86_64", false) => "x86_64-q35",
        ("x86_64", true) => "x86_64-q35-secure",
        ("aarch64", false) => "aarch64-virt",
        _ => {
            return Err(format!(
                "no reviewed firmware pair for {arch} secure={secure}"
            ));
        }
    };
    let firmware = resolve_pair(m, pair, root, env)?;
    let qemu_sha256 = sha256_file(&qemu).map_err(|e| e.to_string())?;
    Ok(Toolset {
        arch: arch.to_string(),
        qemu,
        qemu_version: version,
        qemu_sha256,
        firmware,
    })
}

/// Real process environment.
pub fn process_env(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hashing::sha256_hex;
    use crate::tmp::TempDir;
    use std::collections::HashMap;
    use std::fs;

    struct Rig {
        dir: TempDir,
        manifest: InputManifest,
    }

    fn rig() -> Rig {
        let dir = TempDir::with_space("inputs");
        let share = dir.path().join("share");
        fs::create_dir_all(&share).unwrap();
        let files = [
            (
                "x-code",
                "x86_64",
                "code",
                "x86-code.fd",
                b"x86 code image".as_slice(),
            ),
            (
                "x-vars",
                "x86_64",
                "vars",
                "x86-vars.fd",
                b"x86 vars template".as_slice(),
            ),
            (
                "a-code",
                "aarch64",
                "code",
                "arm-code.fd",
                b"arm code image".as_slice(),
            ),
            (
                "a-vars",
                "aarch64",
                "vars",
                "arm-vars.fd",
                b"arm vars template".as_slice(),
            ),
        ];
        let mut artifacts = vec![];
        for (id, arch, role, file, bytes) in files {
            fs::write(share.join(file), bytes).unwrap();
            artifacts.push(Artifact {
                id: id.into(),
                arch: arch.into(),
                role: role.into(),
                secure: false,
                file: file.into(),
                size: bytes.len() as u64,
                sha256: sha256_hex(bytes),
                review: "approved-tool".into(),
                local_fallback: (id == "x-vars").then(|| "local/x86-vars.fd".to_string()),
            });
        }
        let manifest = InputManifest {
            accepted_qemu: vec!["1.0".into()],
            qemu_dir: dir.path().to_path_buf(),
            artifacts,
            pairs: vec![
                Pair {
                    id: "x".into(),
                    arch: "x86_64".into(),
                    code: "x-code".into(),
                    vars: "x-vars".into(),
                },
                Pair {
                    id: "a".into(),
                    arch: "aarch64".into(),
                    code: "a-code".into(),
                    vars: "a-vars".into(),
                },
            ],
        };
        Rig { dir, manifest }
    }

    fn env_of(pairs: &[(&str, PathBuf)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone().into_os_string()))
            .collect();
        move |k: &str| map.get(k).cloned()
    }

    #[test]
    fn lab_b2_resolves_reviewed_pair_from_share() {
        let r = rig();
        let env = env_of(&[]);
        let fw = resolve_pair(&r.manifest, "x", r.dir.path(), &env).unwrap();
        assert!(fw.code.path.ends_with("x86-code.fd"));
        assert_eq!(fw.vars.id, "x-vars");
    }

    #[test]
    fn lab_b2_substituted_code_fails_with_exact_filename() {
        let r = rig();
        let evil = r.dir.path().join("evil.fd");
        fs::write(&evil, b"x86 code imagE").unwrap(); // same size, different bytes
        let env = env_of(&[("OVMF_CODE", evil.clone())]);
        let err = resolve_pair(&r.manifest, "x", r.dir.path(), &env).unwrap_err();
        assert!(
            err.contains("evil.fd") && err.contains("substituted build"),
            "{err}"
        );
        let short = r.dir.path().join("short.fd");
        fs::write(&short, b"x").unwrap();
        let env = env_of(&[("OVMF_CODE", short)]);
        assert!(
            resolve_pair(&r.manifest, "x", r.dir.path(), &env)
                .unwrap_err()
                .contains("short.fd")
        );
    }

    #[test]
    fn lab_b2_absent_vars_fail_and_name_every_place_looked() {
        let r = rig();
        fs::remove_file(r.dir.path().join("share/x86-vars.fd")).unwrap();
        let err = resolve_pair(&r.manifest, "x", r.dir.path(), &env_of(&[])).unwrap_err();
        assert!(err.contains("missing x86_64 vars"), "{err}");
        assert!(
            err.contains("x86-vars.fd") && err.contains("OVMF_VARS"),
            "{err}"
        );
        assert!(err.contains("local"), "{err}");
    }

    #[test]
    fn lab_b2_documented_local_exception_is_used_when_share_lacks_vars() {
        let r = rig();
        fs::remove_file(r.dir.path().join("share/x86-vars.fd")).unwrap();
        fs::create_dir_all(r.dir.path().join("local")).unwrap();
        fs::write(r.dir.path().join("local/x86-vars.fd"), b"x86 vars template").unwrap();
        let fw = resolve_pair(&r.manifest, "x", r.dir.path(), &env_of(&[])).unwrap();
        assert!(
            fw.vars.path.ends_with("local/x86-vars.fd")
                || fw.vars.path.ends_with("local\\x86-vars.fd")
        );
    }

    #[test]
    fn lab_b2_mismatched_architecture_fails_naming_both_files() {
        let r = rig();
        let arm = r.dir.path().join("share/arm-code.fd");
        let env = env_of(&[("OVMF_CODE", arm)]);
        let err = resolve_pair(&r.manifest, "x", r.dir.path(), &env).unwrap_err();
        assert!(
            err.contains("arm-code.fd")
                && err.contains("x86-code.fd")
                && err.contains("Wrong architecture"),
            "{err}"
        );
    }

    #[test]
    fn lab_b2_explicit_override_never_falls_through() {
        let r = rig();
        let missing = r.dir.path().join("nope.fd");
        let err = resolve_pair(
            &r.manifest,
            "x",
            r.dir.path(),
            &env_of(&[("OVMF_VARS", missing)]),
        )
        .unwrap_err();
        assert!(
            err.contains("nope.fd") && err.contains("from OVMF_VARS"),
            "{err}"
        );
    }

    #[test]
    fn lab_b2_qemu_version_parsing() {
        assert_eq!(
            parse_qemu_version("QEMU emulator version 11.1.94 (v11.2.0-rc4)\nCopyright").as_deref(),
            Some("11.1.94")
        );
        assert_eq!(parse_qemu_version("garbage"), None);
    }

    #[test]
    fn lab_b2_checked_in_manifest_is_consistent() {
        let m = InputManifest::load(&crate::repo::root()).unwrap();
        assert_eq!(m.pairs.len(), 3);
        assert!(
            m.artifacts
                .iter()
                .any(|a| a.review == "local-exception" && a.local_fallback.is_some())
        );
    }
}
