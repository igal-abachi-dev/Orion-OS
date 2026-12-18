//! A small self-cleaning temporary directory, used by tests and scratch work.

use std::path::{Path, PathBuf};

/// Directory removed (recursively) on drop.
pub struct TempDir {
    root: PathBuf,
    path: PathBuf,
}

impl TempDir {
    fn make(tag: &str, sub: Option<&str>) -> TempDir {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).expect("system randomness");
        let root = std::env::temp_dir().join(format!(
            "orion-xtask-{tag}-{}-{:x}",
            std::process::id(),
            u64::from_le_bytes(b)
        ));
        let path = match sub {
            Some(s) => root.join(s),
            None => root.clone(),
        };
        std::fs::create_dir_all(&path).expect("create temp dir");
        TempDir { root, path }
    }

    /// Create a unique directory under the system temp dir. `tag` aids debugging.
    pub fn new(tag: &str) -> TempDir {
        TempDir::make(tag, None)
    }

    /// Like [`TempDir::new`] but the usable directory has a space in its name.
    pub fn with_space(tag: &str) -> TempDir {
        TempDir::make(tag, Some("with space"))
    }

    /// The directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
