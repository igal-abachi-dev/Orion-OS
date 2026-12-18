//! User accounts. A successful login yields capabilities, not an identity:
//! a file-system capability rooted at the user's home directory.
use alloc::{string::String, vec, vec::Vec};
use ostd::{Client, Error, Handle, Result};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub enum Req {
    Status,
    Login { user: String, password: String },
    /// Allowed while no account exists, afterwards only with an existing
    /// account's password.
    CreateUser { user: String, password: String, admin: Option<(String, String)> },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Status {
    pub users: Vec<String>,
    pub hostname: String,
    /// Running from installation media with a memory-backed disk.
    pub live: bool,
}

pub struct Auth(pub Client);
impl Auth {
    pub fn status(&self) -> Result<Status> {
        self.0.call(&Req::Status)
    }
    pub fn login(&self, user: &str, password: &str) -> Result<Handle> {
        let ((), mut h) = self.0.call_with(&Req::Login { user: user.into(), password: password.into() }, vec![])?;
        h.pop().ok_or(Error::Protocol)
    }
    pub fn create_user(&self, user: &str, password: &str, admin: Option<(String, String)>) -> Result<()> {
        self.0.call(&Req::CreateUser { user: user.into(), password: password.into(), admin })
    }
}

/// Where accounts are stored on the system volume.
pub const USERS: &str = "/system/users.db";
/// The account of a live session; it has no password.
pub const LIVE_USER: &str = "live";

#[derive(Serialize, Deserialize, Clone)]
pub struct User {
    pub name: String,
    salt: [u8; 16],
    hash: [u8; 32],
}

/// Argon2id with the OWASP-recommended cost (19 MiB, two passes).
fn derive(password: &str, salt: &[u8; 16]) -> Result<[u8; 32]> {
    let params = argon2::Params::new(19 * 1024, 2, 1, Some(32)).map_err(|_| Error::BadArg)?;
    let mut out = [0; 32];
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|_| Error::NoMemory)?;
    Ok(out)
}

impl User {
    pub fn new(name: &str, password: &str) -> Result<User> {
        if !valid_name(name) {
            return Err(Error::BadArg);
        }
        let mut salt = [0; 16];
        ostd::random(&mut salt);
        Ok(User { name: name.into(), hash: derive(password, &salt)?, salt })
    }
    pub fn check(&self, password: &str) -> bool {
        let Ok(h) = derive(password, &self.salt) else { return false };
        // Compare without an early exit.
        h.iter().zip(&self.hash).fold(0, |a, (x, y)| a | (x ^ y)) == 0
    }
}

pub fn valid_name(n: &str) -> bool {
    (1..=32).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
pub fn encode_users(u: &[User]) -> Vec<u8> {
    postcard::to_allocvec(u).unwrap_or_default()
}
pub fn decode_users(b: &[u8]) -> Result<Vec<User>> {
    postcard::from_bytes(b).map_err(|_| Error::Protocol)
}
