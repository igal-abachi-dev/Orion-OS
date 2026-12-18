//! The service registry, run by `init`. Each process gets its own registry
//! capability, and init's policy decides which names it may publish or open.
use alloc::{string::String, vec, vec::Vec};
use ostd::{Client, Handle, Result, time};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub enum Req {
    /// Attach the service's unbadged client capability.
    Publish { name: String, class: u16 },
    /// Blocks until the service exists; replies with a capability.
    Open { name: String },
    List { prefix: String },
    /// Make a weaker registry capability. Patterns may end in `*`.
    Derive { publish: Vec<String>, open: Vec<String> },
}

/// The class a service was published under, recovered from a client's badge.
/// One server can thus publish a full-access and a restricted entrance.
pub fn class_of(badge: u64) -> u16 {
    if badge >> 63 == 1 { (badge >> 48) as u16 & 0x7FFF } else { 0 }
}

pub struct Registry(pub Client);

impl Registry {
    pub fn get() -> Registry {
        Registry(ostd::env::client("reg").expect("no registry capability"))
    }
    pub fn publish(&self, name: &str, class: u16, client: Handle) -> Result<()> {
        self.0.call_with(&Req::Publish { name: name.into(), class }, vec![client]).map(|r| r.0)
    }
    pub fn open_until(&self, name: &str, deadline: u64) -> Result<Client> {
        let ((), mut h) = self.0.call_until(&Req::Open { name: name.into() }, vec![], deadline)?;
        h.pop().map(Client::new).ok_or(ostd::Error::NotFound)
    }
    pub fn open(&self, name: &str) -> Result<Client> {
        self.open_until(name, time::FOREVER)
    }
    pub fn list(&self, prefix: &str) -> Result<Vec<String>> {
        self.0.call(&Req::List { prefix: prefix.into() })
    }
    pub fn derive(&self, publish: &[&str], open: &[&str]) -> Result<Handle> {
        let own = |l: &[&str]| l.iter().map(|s| String::from(*s)).collect();
        let ((), mut h) = self.0.call_with(&Req::Derive { publish: own(publish), open: own(open) }, vec![])?;
        h.pop().ok_or(ostd::Error::NotFound)
    }
}
