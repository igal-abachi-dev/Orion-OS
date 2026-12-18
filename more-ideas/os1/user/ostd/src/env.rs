//! What the parent gave this process: named capabilities and arguments.
use crate::{Client, Handle, Lock, Resource, sys};
use abi::{Error, Result, Startup};

static TAKEN: Lock<u64> = Lock::new(0);

fn block() -> Startup<'static> {
    Startup(sys::startup_page())
}

/// Take ownership of a named capability. Each can be taken once.
pub fn take(name: &str) -> Result<Handle> {
    let (i, (_, h)) = block().caps().enumerate().find(|(_, (n, _))| *n == name).ok_or(Error::NotFound)?;
    TAKEN.with(|t| {
        if *t & 1 << i != 0 {
            return Err(Error::NotFound);
        }
        *t |= 1 << i;
        Ok(Handle::from_raw(h))
    })
}

pub fn client(name: &str) -> Result<Client> {
    take(name).map(Client::new)
}
pub fn resource(name: &str) -> Result<Resource> {
    take(name).map(Resource)
}

/// Names of every capability this process started with.
pub fn cap_names() -> impl Iterator<Item = &'static str> {
    block().caps().map(|c| c.0).collect::<alloc::vec::Vec<_>>().into_iter()
}

pub fn args() -> &'static str {
    block().args()
}
/// Value of a `key=value` argument.
pub fn arg(key: &str) -> Option<&'static str> {
    args().split(' ').find_map(|a| a.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}
pub fn name() -> &'static str {
    arg("self").unwrap_or("init")
}

pub(crate) fn log_handle() -> u32 {
    let find = |n| block().caps().find(|(m, _)| *m == n).map(|c| c.1);
    find("log").or_else(|| find("resource")).unwrap_or(0)
}

/// A copy of our logging capability, for a child process.
pub fn share_log() -> Option<Handle> {
    let own = Handle::from_raw(log_handle());
    let copy = own.dup().ok();
    own.into_raw(); // still ours: do not close it
    copy
}
