//! TCP connections by host name. A network capability carries an allow-list
//! of `host:port` patterns, so "may talk to api.example.com" is something one
//! process can hand to another.
use alloc::{string::String, vec, vec::Vec};
use ostd::{Client, Error, Handle, Notif, Result};
use serde::{Deserialize, Serialize};

pub const CHUNK: usize = 32 * 1024;

#[derive(Serialize, Deserialize)]
pub enum Req {
    Status,
    /// Replies with a connection capability once established. An optional
    /// notification is signalled (bit 1) whenever the socket's state changes.
    Connect { host: String, port: u16 },
    Resolve { host: String },
    /// Replies with a capability limited to `allow` ("host:port", "*:443").
    Derive { allow: Vec<String> },
    // --- on a connection capability ---
    /// Queue bytes; replies with how many were accepted (0 = try later).
    Send { data: Vec<u8> },
    /// Replies with available bytes, empty if none yet, or an error once the
    /// peer has closed and everything was read.
    Recv,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Status {
    pub present: bool,
    pub mac: [u8; 6],
    pub addr: Option<[u8; 4]>,
    pub gateway: Option<[u8; 4]>,
    pub dns: Option<[u8; 4]>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

pub struct Net(pub Client);
impl Net {
    pub fn status(&self) -> Result<Status> {
        self.0.call(&Req::Status)
    }
    pub fn resolve(&self, host: &str) -> Result<[u8; 4]> {
        self.0.call(&Req::Resolve { host: host.into() })
    }
    pub fn connect(&self, host: &str, port: u16, wake: Option<&Notif>) -> Result<Tcp> {
        let h = wake.map(|n| n.sender()).transpose()?.into_iter().collect();
        let deadline = ostd::time::after(20 * ostd::time::SEC);
        let ((), mut h) = self.0.call_until(&Req::Connect { host: host.into(), port }, h, deadline)?;
        Ok(Tcp(Client::new(h.pop().ok_or(Error::Protocol)?)))
    }
    pub fn derive(&self, allow: &[&str]) -> Result<Handle> {
        let allow = allow.iter().map(|s| String::from(*s)).collect();
        let ((), mut h) = self.0.call_with(&Req::Derive { allow }, vec![])?;
        h.pop().ok_or(Error::Protocol)
    }
}

/// A connection. Dropping it closes the socket.
pub struct Tcp(Client);
impl Tcp {
    pub fn send(&self, data: &[u8]) -> Result<usize> {
        let n: u32 = self.0.call(&Req::Send { data: data[..data.len().min(CHUNK)].into() })?;
        Ok(n as usize)
    }
    pub fn recv(&self) -> Result<Vec<u8>> {
        self.0.call(&Req::Recv)
    }
}
