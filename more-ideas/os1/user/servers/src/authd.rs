//! Accounts. Passwords are checked here and only here; what the shell gets
//! back from a successful login is a file-system capability for that user's
//! home directory, not a claim about who somebody is.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, string::String, vec, vec::Vec};
use ostd::{Error, Event, Handle, Result, Server, env, println, time};
use proto::auth::{LIVE_USER, Req, Status, USERS, User, decode_users, encode_users};
use proto::{fs::Fs, reg::Registry};

ostd::entry!(main);

struct Authd {
    fs: Fs,
    users: Vec<User>,
    live: bool,
}

fn main() {
    let reg = Registry::get();
    let fs = Fs(reg.open("fs").expect("file system"));
    let live = fs.info().is_ok_and(|i| i.live);
    let users = match fs.read(USERS) {
        Ok(b) => decode_users(&b).expect("the account file is damaged"),
        Err(_) => Vec::new(),
    };
    let mut a = Authd { fs, users, live };
    let mut srv = Server::new().expect("endpoint");
    reg.publish("auth", 0, srv.client(0).expect("client")).expect("publish");
    loop {
        let Event::Request(r) = srv.next(time::FOREVER) else { continue };
        match r.decode::<Req>() {
            Ok(Req::Status) => r.reply.ok(&Status {
                users: a.users.iter().map(|u| u.name.clone()).collect(),
                hostname: env::arg("hostname").unwrap_or("orion").into(),
                live: a.live,
            }),
            Ok(Req::Login { user, password }) => match a.login(&user, &password) {
                Ok(h) => {
                    println!("{user} signed in");
                    r.reply.ok_with(&(), vec![h])
                }
                Err(e) => {
                    println!("failed sign-in for {user}");
                    time::sleep(800 * time::MS); // slow down guessing
                    r.reply.err(e)
                }
            },
            Ok(Req::CreateUser { user, password, admin }) => r.reply.result(a.create(&user, &password, admin)),
            Err(e) => r.reply.err(e),
        }
    }
}

impl Authd {
    fn check(&self, user: &str, password: &str) -> bool {
        match self.users.iter().find(|u| u.name == user) {
            Some(u) => u.check(password),
            None => self.live && user == LIVE_USER,
        }
    }
    fn login(&self, user: &str, password: &str) -> Result<Handle> {
        if !self.check(user, password) {
            return Err(Error::Denied);
        }
        let home = format!("/home/{user}");
        if !self.fs.exists(&home) {
            self.fs.mkdir(&home)?;
        }
        self.fs.derive(&home, false)
    }
    fn create(&mut self, user: &str, password: &str, admin: Option<(String, String)>) -> Result<()> {
        let allowed = self.users.is_empty() || admin.is_some_and(|(u, p)| self.check(&u, &p));
        if !allowed {
            return Err(Error::Denied);
        }
        if self.users.iter().any(|u| u.name == user) || user == LIVE_USER {
            return Err(Error::Exists);
        }
        let u = User::new(user, password)?;
        let mut all = self.users.clone();
        all.push(u);
        let tmp = format!("{USERS}.new");
        self.fs.write(&tmp, &encode_users(&all))?;
        self.fs.rename(&tmp, USERS)?;
        self.fs.sync()?;
        self.users = all;
        Ok(())
    }
}
