//! The gateway to language models.
//!
//! `llmd` is the only process that ever sees an API key, and right after start
//! it trades its network capability for one that can reach nothing but the
//! configured providers. Applications that use the models hold a capability to
//! `llmd`; they can spend tokens, but cannot read keys or open connections.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

mod claude;
mod codex;
mod http;
mod tls;

use alloc::{boxed::Box, collections::BTreeMap, format, string::String, sync::Arc, vec, vec::Vec};
use http::Base;
use ostd::{Client, Error, Event, Mem, Notif, Request, Server, env, println, time};
use proto::llm::{CLASS_CHAT, CLASS_SETTINGS, Event as Out, Prompt, Provider, ProviderStatus, Req, from_mem};
use proto::net::{Net, Tcp};
use proto::reg::{Registry, class_of};
use proto::fs::Fs;
use serde::{Deserialize, Serialize};

ostd::entry!(main);

/// Randomness for the cryptography crates.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(dest: *mut u8, len: usize) -> Result<(), getrandom::Error> {
    let mut b = [0; 256];
    for at in (0..len).step_by(256) {
        let n = (len - at).min(256);
        ostd::random(&mut b[..n]);
        // SAFETY: the caller provides `len` writable bytes at `dest`.
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), dest.add(at), n) };
    }
    Ok(())
}

pub fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Turns a provider's stream events into ours.
pub trait Decoder {
    fn event(&mut self, data: &str, out: &mut Vec<Out>);
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct Account {
    key: String,
    model: String,
}

struct Endpoint {
    provider: Provider,
    base: Base,
    account: Account,
}

const SETTINGS: &str = "accounts";
const ATTEMPTS: u32 = 3;
const SILENCE: u64 = 300 * time::SEC;

struct Stream {
    owner: u64,
    wake: Notif,
    provider: Provider,
    request: Vec<u8>,
    link: Option<Link>,
    decoder: Box<dyn Decoder>,
    out: Vec<Out>,
    started: bool,
    finished: bool,
    attempt: u32,
    retry_at: u64,
    heard: u64,
}
struct Link {
    tcp: Tcp,
    tls: Option<tls::Tls>,
    wire: Vec<u8>,
    http: http::Response,
    sse: http::Sse,
    error: Vec<u8>,
}

struct Llmd {
    srv: Server,
    net: Net,
    fs: Option<Fs>,
    tls: Arc<rustls::ClientConfig>,
    ends: Vec<Endpoint>,
    streams: BTreeMap<u32, Stream>,
    next: u32,
}

fn main() {
    let reg = Registry::get();
    let cfg = read_config();
    let get = |k: &str| cfg.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let net = Net(reg.open("net").expect("network service"));
    let fs = reg.open("fs-llmd").ok().map(Fs);
    let saved: Vec<(Provider, Account)> =
        fs.as_ref().and_then(|f| f.read(SETTINGS).ok()).and_then(|b| postcard::from_bytes(&b).ok()).unwrap_or_default();

    let ends: Vec<Endpoint> = Provider::ALL
        .into_iter()
        .map(|provider| {
            let (name, url, model) = match provider {
                Provider::Claude => ("anthropic", claude::DEFAULT_BASE, claude::DEFAULT_MODEL),
                Provider::Codex => ("openai", codex::DEFAULT_BASE, codex::DEFAULT_MODEL),
            };
            let url = get(&format!("{name}_base_url")).unwrap_or(url.into());
            let base = Base::parse(&url).unwrap_or_else(|| panic!("bad {name}_base_url"));
            let mut account = saved.iter().find(|s| s.0 == provider).map(|s| s.1.clone()).unwrap_or_default();
            if let Some(k) = get(&format!("{name}_api_key")) {
                account.key = k;
            }
            if let Some(m) = get(&format!("{name}_model")) {
                account.model = m;
            }
            if account.model.is_empty() {
                account.model = model.into();
            }
            Endpoint { provider, base, account }
        })
        .collect();

    // From here on this process can talk to the providers and nobody else.
    let rules: Vec<String> = ends.iter().map(|e| e.base.rule()).collect();
    let rules: Vec<&str> = rules.iter().map(|r| r.as_str()).collect();
    let net = match net.derive(&rules) {
        Ok(h) => Net(Client::new(h)),
        Err(_) => net, // no network card: everything fails anyway
    };
    let srv = Server::new().expect("endpoint");
    reg.publish("llm", CLASS_CHAT, srv.client(0).expect("client")).expect("publish");
    reg.publish("llm-settings", CLASS_SETTINGS, srv.client(0).expect("client")).expect("publish");
    let ready: Vec<&str> = ends.iter().filter(|e| !e.account.key.is_empty()).map(|e| e.provider.name()).collect();
    println!("ready; reachable: {rules:?}; keys for: {ready:?}");
    Llmd { srv, net, fs, tls: tls::config(), ends, streams: BTreeMap::new(), next: 1 }.run()
}

/// `key = value` lines from ORION.CFG on the boot partition.
fn read_config() -> Vec<(String, String)> {
    let Ok(m) = env::take("config").and_then(|h| Mem(h).map_ro()) else { return Vec::new() };
    let mut b = vec![0; m.len()];
    m.read(0, &mut b);
    let t = String::from_utf8_lossy(&b);
    t.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().into(), v.trim_matches(['\0', ' ', '\r', '\t']).into()))
        .collect()
}

impl Llmd {
    fn run(&mut self) -> ! {
        loop {
            let soonest = self.streams.values().filter(|s| !s.finished).map(|s| s.retry_at.max(1)).min();
            let deadline = match soonest {
                None => time::FOREVER,
                Some(t) if t > time::now() => t,
                Some(_) => time::after(5 * time::SEC),
            };
            match self.srv.next(deadline) {
                Event::Request(r) => self.request(r),
                Event::Closed(b) => self.streams.retain(|_, s| s.owner != b),
                _ => {}
            }
            for s in self.streams.values_mut().filter(|s| !s.finished && time::now() >= s.retry_at) {
                let before = s.out.len();
                if let Some(end) = self.ends.iter().find(|e| e.provider == s.provider) {
                    s.advance(&self.net, end, &self.tls, &self.srv.notif);
                }
                if s.out.len() > before {
                    s.wake.signal(4);
                }
            }
        }
    }

    fn request(&mut self, mut r: Request) {
        let settings = class_of(r.badge) == CLASS_SETTINGS;
        match r.decode::<Req>() {
            Ok(Req::Status) => {
                let l: Vec<ProviderStatus> = self
                    .ends
                    .iter()
                    .map(|e| ProviderStatus {
                        provider: e.provider,
                        model: e.account.model.clone(),
                        has_key: !e.account.key.is_empty(),
                    })
                    .collect();
                r.reply.ok(&l)
            }
            Ok(Req::Configure { provider, key, model }) if settings => {
                if let Some(e) = self.ends.iter_mut().find(|e| e.provider == provider) {
                    if let Some(k) = key {
                        e.account.key = k.trim().into();
                    }
                    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
                        e.account.model = m.trim().into();
                    }
                }
                r.reply.result(self.save())
            }
            Ok(Req::Start { len }) => {
                let badge = r.badge;
                let got = r.take_mem().and_then(|m| Ok((from_mem::<Prompt>(&m, len)?, r.take_notif()?)));
                match got {
                    Ok((p, wake)) => {
                        let s = self.start(badge, p, wake);
                        let id = self.next;
                        self.next += 1;
                        self.streams.insert(id, s);
                        r.reply.ok(&id)
                    }
                    Err(e) => r.reply.err(e),
                }
            }
            Ok(Req::Poll { stream }) => match self.streams.get_mut(&stream).filter(|s| s.owner == r.badge) {
                Some(s) => {
                    let out = core::mem::take(&mut s.out);
                    if s.finished {
                        self.streams.remove(&stream);
                    }
                    r.reply.ok(&out)
                }
                None => r.reply.err(Error::NotFound),
            },
            Ok(Req::Cancel { stream }) => {
                if self.streams.get(&stream).is_some_and(|s| s.owner == r.badge) {
                    self.streams.remove(&stream); // closes the connection
                }
                r.reply.ok(&())
            }
            Ok(_) => r.reply.err(Error::Denied),
            Err(e) => r.reply.err(e),
        }
    }

    fn save(&self) -> Result<(), Error> {
        let all: Vec<(Provider, Account)> = self.ends.iter().map(|e| (e.provider, e.account.clone())).collect();
        let bytes = postcard::to_allocvec(&all).map_err(|_| Error::Protocol)?;
        let fs = self.fs.as_ref().ok_or(Error::NotFound)?;
        fs.write("accounts.new", &bytes)?;
        fs.rename("accounts.new", SETTINGS)?;
        fs.sync()
    }

    fn start(&mut self, owner: u64, p: Prompt, wake: Notif) -> Stream {
        let mut s = Stream {
            owner,
            wake,
            provider: p.provider,
            request: Vec::new(),
            link: None,
            decoder: match p.provider {
                Provider::Claude => Box::new(claude::Stream::default()),
                Provider::Codex => Box::new(codex::Stream::default()),
            },
            out: Vec::new(),
            started: false,
            finished: false,
            attempt: 0,
            retry_at: 0,
            heard: time::now(),
        };
        match self.ends.iter().find(|e| e.provider == p.provider) {
            Some(e) if !e.account.key.is_empty() => {
                let (k, m) = (&e.account.key, &e.account.model);
                s.request = match p.provider {
                    Provider::Claude => claude::request(&e.base, k, m, &p),
                    Provider::Codex => codex::request(&e.base, k, m, &p),
                };
            }
            _ => s.fail(format!("No API key for {} yet. Add one in Settings.", p.provider.name())),
        }
        s
    }
}

impl Stream {
    fn fail(&mut self, why: String) {
        println!("request failed: {why}");
        self.out.push(Out::Failed(why));
        self.finished = true;
        self.link = None;
        self.wake.signal(4);
    }
    /// Try again later, unless part of an answer was already shown.
    fn retry(&mut self, why: String, after: Option<u64>) {
        self.link = None;
        if self.started || self.attempt >= ATTEMPTS {
            return self.fail(why);
        }
        let wait = after.unwrap_or(1 << self.attempt).min(60);
        println!("{why} Trying again in {wait} s.");
        self.retry_at = time::after(wait * time::SEC);
    }

    fn advance(&mut self, net: &Net, end: &Endpoint, cfg: &Arc<rustls::ClientConfig>, wake: &Notif) {
        if self.link.is_none() {
            self.attempt += 1;
            self.heard = time::now();
            let tcp = match net.connect(&end.base.host, end.base.port, Some(wake)) {
                Ok(t) => t,
                Err(e) => return self.retry(format!("Cannot connect to {} ({e:?}).", end.base.host), None),
            };
            let (mut tls, mut wire) = (None, Vec::new());
            if end.base.tls {
                match tls::Tls::new(cfg.clone(), &end.base.host, self.request.clone()) {
                    Ok(t) => tls = Some(t),
                    Err(e) => return self.fail(e),
                }
            } else {
                wire = self.request.clone();
            }
            let (http, sse) = Default::default();
            self.link = Some(Link { tcp, tls, wire, http, sse, error: Vec::new() });
        }
        match self.pump(end) {
            Ok(()) if time::now() - self.heard > SILENCE => self.fail("The service stopped responding.".into()),
            Ok(()) => {}
            Err((why, true, after)) => self.retry(why, after),
            Err((why, false, _)) => self.fail(why),
        }
    }

    /// Move bytes through TCP, TLS, HTTP and the event decoder. An error
    /// carries whether retrying makes sense and how long to wait.
    fn pump(&mut self, end: &Endpoint) -> Result<(), (String, bool, Option<u64>)> {
        let Some(l) = &mut self.link else { return Ok(()) };
        let broken = |e| (e, true, None);
        loop {
            let (data, closed) = match l.tcp.recv() {
                Ok(d) => (d, false),
                Err(_) => (Vec::new(), true),
            };
            if !data.is_empty() {
                self.heard = time::now();
            }
            let mut plain = Vec::new();
            match &mut l.tls {
                Some(t) => t
                    .advance(&data, &mut l.wire, &mut plain)
                    .map_err(|e| (format!("Secure connection to {} failed: {e}.", end.base.host), false, None))?,
                None => plain = data.clone(),
            }
            while !l.wire.is_empty() {
                match l.tcp.send(&l.wire) {
                    Ok(0) => break, // woken again when there is room
                    Ok(n) => drop(l.wire.drain(..n)),
                    Err(_) if closed => break,
                    Err(_) => return Err(broken("The connection was lost.".into())),
                }
            }
            let body = l.http.feed(&plain).map_err(|e| broken(format!("Bad answer from the service: {e}.")))?;
            if l.http.status == 200 {
                for d in l.sse.feed(&body) {
                    self.decoder.event(&d, &mut self.out);
                }
                self.started |= !self.out.is_empty();
            } else {
                l.error.extend(&body);
            }
            if matches!(self.out.last(), Some(Out::Done { .. } | Out::Failed(_))) {
                self.finished = true;
                self.link = None;
                return Ok(());
            }
            if closed || l.http.done() {
                if l.http.status == 200 {
                    return Err(broken("The answer was cut off.".into()));
                }
                if l.http.status == 0 || !l.http.may_close() && l.error.is_empty() {
                    return Err(broken("The connection was closed early.".into()));
                }
                let text = String::from_utf8_lossy(&l.error);
                let detail = match end.provider {
                    Provider::Claude => claude::error(&text),
                    Provider::Codex => codex::error(&text),
                };
                let detail = detail.unwrap_or_else(|| text.chars().take(200).collect());
                let status = l.http.status;
                let transient = matches!(status, 408 | 409 | 429 | 500..=599);
                return Err((format!("{} answered {status}: {detail}", end.provider.name()), transient, l.http.retry_after));
            }
            if data.is_empty() {
                return Ok(());
            }
        }
    }
}
