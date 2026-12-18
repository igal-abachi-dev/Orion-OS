//! Locating the repository and recording the source revision under test.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Repository root. `ORION_ROOT` overrides; otherwise it is the parent of this crate.
pub fn root() -> PathBuf {
    if let Some(v) = std::env::var_os("ORION_ROOT") {
        return PathBuf::from(v);
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Source revision recorded with every piece of evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    /// Full commit hash, or `unknown` outside a git checkout.
    pub commit: String,
    /// True when tracked files differ from the commit or untracked sources exist.
    pub dirty: bool,
}

impl Revision {
    /// Compact label such as `10ef2cc+dirty`.
    pub fn label(&self) -> String {
        let short: String = self.commit.chars().take(12).collect();
        if self.dirty {
            format!("{short}+dirty")
        } else {
            short
        }
    }
}

/// Query git for the current revision. Never fails: a missing git yields `unknown`.
pub fn revision(root: &Path) -> Revision {
    let run = |args: &[&str]| -> Option<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let commit = run(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty = run(&["status", "--porcelain", "--", ".", ":(exclude)out"])
        .map(|s| !s.is_empty())
        .unwrap_or(true);
    Revision { commit, dirty }
}

/// Directory for generated, ignored files (`out/`).
pub fn out_dir(root: &Path) -> PathBuf {
    root.join("out")
}
