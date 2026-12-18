//! Files. A file-system capability is rooted at a directory: paths are always
//! relative to it, `..` does not exist, and narrower capabilities can be
//! derived but never widened.
use alloc::{string::String, vec, vec::Vec};
use ostd::{Client, Error, Handle, Result};
use serde::{Deserialize, Serialize};

pub const CHUNK: usize = 32 * 1024;

#[derive(Serialize, Deserialize)]
pub enum Req {
    Stat { path: String },
    List { path: String },
    Read { path: String, offset: u64, len: u32 },
    Write { path: String, offset: u64, data: Vec<u8>, truncate: bool },
    Mkdir { path: String },
    /// Directories are removed with everything in them.
    Remove { path: String },
    Rename { from: String, to: String },
    /// Make everything written so far durable.
    Sync,
    Info,
    /// Replies with a capability rooted at `path`.
    Derive { path: String, read_only: bool },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Stat {
    pub dir: bool,
    pub size: u64,
    /// Unix seconds.
    pub modified: u64,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub stat: Stat,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Info {
    pub total_kib: u64,
    pub free_kib: u64,
    /// Device the volume lives on, or "memory" for a live session.
    pub device: String,
    pub live: bool,
}

pub struct Fs(pub Client);
impl Fs {
    pub fn stat(&self, path: &str) -> Result<Stat> {
        self.0.call(&Req::Stat { path: path.into() })
    }
    pub fn exists(&self, path: &str) -> bool {
        self.stat(path).is_ok()
    }
    pub fn list(&self, path: &str) -> Result<Vec<Entry>> {
        self.0.call(&Req::List { path: path.into() })
    }
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let r = Req::Read { path: path.into(), offset: out.len() as u64, len: CHUNK as u32 };
            let b: Vec<u8> = self.0.call(&r)?;
            out.extend_from_slice(&b);
            if b.len() < CHUNK {
                return Ok(out);
            }
        }
    }
    pub fn read_text(&self, path: &str) -> Result<String> {
        String::from_utf8(self.read(path)?).map_err(|_| Error::Protocol)
    }
    /// Replace a file's content.
    pub fn write(&self, path: &str, data: &[u8]) -> Result<()> {
        let mut first = true;
        let mut at = 0;
        while first || at < data.len() {
            let c = &data[at..(at + CHUNK).min(data.len())];
            let r = Req::Write { path: path.into(), offset: at as u64, data: c.into(), truncate: first };
            self.0.call::<_, ()>(&r)?;
            (first, at) = (false, at + c.len());
        }
        Ok(())
    }
    pub fn mkdir(&self, path: &str) -> Result<()> {
        self.0.call(&Req::Mkdir { path: path.into() })
    }
    pub fn remove(&self, path: &str) -> Result<()> {
        self.0.call(&Req::Remove { path: path.into() })
    }
    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.0.call(&Req::Rename { from: from.into(), to: to.into() })
    }
    pub fn sync(&self) -> Result<()> {
        self.0.call(&Req::Sync)
    }
    pub fn info(&self) -> Result<Info> {
        self.0.call(&Req::Info)
    }
    pub fn derive(&self, path: &str, read_only: bool) -> Result<Handle> {
        let ((), mut h) = self.0.call_with(&Req::Derive { path: path.into(), read_only }, vec![])?;
        h.pop().ok_or(Error::Protocol)
    }
}
