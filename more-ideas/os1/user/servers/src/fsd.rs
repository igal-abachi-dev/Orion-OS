//! The file server. It finds the system volume named by the loader, or sets up
//! a volume in memory for a live session, and serves path-based requests
//! confined to each client's root directory.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{boxed::Box, collections::BTreeMap, format, string::String, vec, vec::Vec};
use ofs::{BLOCK, Block, Fs, Kind};
use ostd::{Error, Event, Request, Result, Server, env, println, time};
use proto::blk::{Disk, Volume};
use proto::fs::{CHUNK, Entry, Info, Req, Stat};
use proto::reg::{Registry, class_of};

ostd::entry!(main);

const CLASS_FULL: u16 = 1;
const CLASS_LLMD: u16 = 2;
const RAM_BLOCKS: u64 = 64 << 20 >> 12;
const COMMIT_DELAY: u64 = time::SEC;

/// Sparse memory disk for live sessions.
struct Ram(BTreeMap<u64, Box<Block>>);

enum Store {
    Disk(Box<Volume>),
    Ram(Ram),
}
impl ofs::Disk for Store {
    fn blocks(&self) -> u64 {
        match self {
            Store::Disk(v) => v.blocks(),
            Store::Ram(_) => RAM_BLOCKS,
        }
    }
    fn read(&mut self, b: u64, buf: &mut [u8]) -> ofs::Result<()> {
        match self {
            Store::Disk(v) => v.read(b, buf)?,
            Store::Ram(r) => {
                for (i, c) in buf.chunks_exact_mut(BLOCK).enumerate() {
                    match r.0.get(&(b + i as u64)) {
                        Some(d) => c.copy_from_slice(&d[..]),
                        None => c.fill(0),
                    }
                }
            }
        }
        Ok(())
    }
    fn write(&mut self, b: u64, buf: &[u8]) -> ofs::Result<()> {
        match self {
            Store::Disk(v) => v.write(b, buf)?,
            Store::Ram(r) => {
                for (i, c) in buf.chunks_exact(BLOCK).enumerate() {
                    r.0.entry(b + i as u64).or_insert_with(|| Box::new([0; BLOCK])).copy_from_slice(c);
                }
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> ofs::Result<()> {
        if let Store::Disk(v) = self { v.flush() } else { Ok(()) }
    }
}

fn error(e: ofs::Error) -> Error {
    use ofs::Error as E;
    match e {
        E::NotFound => Error::NotFound,
        E::Exists => Error::Exists,
        E::NoSpace => Error::Quota,
        E::BadName => Error::BadArg,
        E::IsDir | E::NotDir => Error::WrongKind,
        E::Io | E::Corrupt | E::NotFormatted => Error::Io,
    }
}

fn now() -> u64 {
    time::unix_ns() / time::SEC
}

/// The partition whose unique id (32 hex digits) matches `root=`.
fn find_root(reg: &Registry, id: &str) -> Result<(String, Volume)> {
    for name in reg.list("block/")? {
        let Ok(mut d) = reg.open(&name).and_then(Disk::attach) else { continue };
        let parts = disk::gpt::read(&mut d).ok().flatten().unwrap_or_default();
        for p in parts.iter().filter(|p| p.kind == disk::gpt::ORION) {
            if p.id.iter().map(|b| format!("{b:02x}")).collect::<String>() == id {
                return Ok((name, Volume { disk: d, first: p.first, len: p.last - p.first + 1 }));
            }
        }
    }
    Err(Error::NotFound)
}

struct Session {
    root: String,
    read_only: bool,
}

struct Fsd {
    srv: Server,
    fs: Fs<Store>,
    device: String,
    live: bool,
    sessions: BTreeMap<u64, Session>,
    next: u64,
}

fn main() {
    let reg = Registry::get();
    let _ = reg.open("devices"); // wait until all disks are known
    let disk = env::arg("root").map(|id| {
        let (name, v) = find_root(&reg, id)?;
        let t = time::now();
        let fs = Fs::mount(Store::Disk(Box::new(v))).map_err(|e| {
            println!("cannot mount {name}: {e:?}");
            error(e)
        })?;
        println!("mounted {:?} from {name} in {} ms", fs.label(), (time::now() - t) / time::MS);
        Ok::<_, Error>((name, fs))
    });
    let (device, fs, live) = match disk {
        Some(Ok((name, fs))) => (name, fs, false),
        other => {
            if let Some(Err(e)) = other {
                println!("system volume unavailable ({e:?}); starting a live session instead");
            }
            let mut fs = Fs::format(Store::Ram(Ram(BTreeMap::new())), "Orion Live", now()).expect("memory volume");
            for d in ["/system", "/system/llm", "/home", "/home/live"] {
                fs.mkdir(d, now()).expect("mkdir");
            }
            (String::from("memory"), fs, true)
        }
    };
    let srv = Server::new().expect("endpoint");
    reg.publish("fs", CLASS_FULL, srv.client(0).expect("client")).expect("publish");
    reg.publish("fs-llmd", CLASS_LLMD, srv.client(0).expect("client")).expect("publish");
    Fsd { srv, fs, device, live, sessions: BTreeMap::new(), next: 1 }.run()
}

impl Fsd {
    fn run(&mut self) -> ! {
        let mut commit_at = time::FOREVER;
        loop {
            match self.srv.next(commit_at) {
                Event::Request(r) => self.request(r),
                Event::Closed(b) => drop(self.sessions.remove(&b)),
                _ => {}
            }
            if !self.fs.is_dirty() {
                commit_at = time::FOREVER;
            } else if commit_at == time::FOREVER {
                commit_at = time::after(COMMIT_DELAY);
            } else if time::now() >= commit_at {
                if let Err(e) = self.fs.commit() {
                    println!("commit failed: {e:?}");
                }
                commit_at = time::FOREVER;
            }
        }
    }

    fn request(&mut self, r: Request) {
        let (root, read_only) = match class_of(r.badge) {
            CLASS_FULL => (String::new(), false),
            CLASS_LLMD => (String::from("/system/llm"), false),
            _ => match self.sessions.get(&r.badge) {
                Some(s) => (s.root.clone(), s.read_only),
                None => return r.reply.err(Error::Denied),
            },
        };
        let Ok(q) = r.decode::<Req>() else { return r.reply.err(Error::Protocol) };
        let full = |p: &str| format!("{root}/{p}");
        let writes = matches!(q, Req::Write { .. } | Req::Mkdir { .. } | Req::Remove { .. } | Req::Rename { .. });
        if writes && read_only {
            return r.reply.err(Error::Denied);
        }
        let fs = &mut self.fs;
        let stat = |s: ofs::Stat| Stat { dir: s.kind == Kind::Dir, size: s.size, modified: s.mtime };
        match q {
            Req::Stat { path } => r.reply.result(fs.stat(&full(&path)).map(stat).map_err(error)),
            Req::List { path } => {
                let l = fs.list(&full(&path)).map(|l| {
                    let mut v: Vec<Entry> = l.into_iter().map(|(name, s)| Entry { name, stat: stat(s) }).collect();
                    v.sort_by(|a, b| b.stat.dir.cmp(&a.stat.dir).then_with(|| a.name.cmp(&b.name)));
                    v
                });
                r.reply.result(l.map_err(error))
            }
            Req::Read { path, offset, len } => {
                let mut b = vec![0; (len as usize).min(CHUNK)];
                let n = fs.read(&full(&path), offset, &mut b);
                r.reply.result(n.map_err(error).map(|n| {
                    b.truncate(n);
                    b
                }))
            }
            Req::Write { path, offset, data, truncate } => {
                r.reply.result(fs.write(&full(&path), offset, &data, truncate, now()).map_err(error))
            }
            Req::Mkdir { path } => r.reply.result(fs.mkdir(&full(&path), now()).map_err(error)),
            Req::Remove { path } if path.trim_matches('/').is_empty() => r.reply.err(Error::Denied),
            Req::Remove { path } => r.reply.result(fs.remove(&full(&path), now()).map_err(error)),
            Req::Rename { from, to } => r.reply.result(fs.rename(&full(&from), &full(&to), now()).map_err(error)),
            Req::Sync => r.reply.result(fs.commit().map_err(error)),
            Req::Info => r.reply.ok(&Info {
                total_kib: fs.total_blocks() * 4,
                free_kib: fs.free_blocks() * 4,
                device: self.device.clone(),
                live: self.live,
            }),
            Req::Derive { path, read_only: ro } => {
                let root = full(&path);
                if fs.stat(&root).map(|s| s.kind) != Ok(Kind::Dir) {
                    return r.reply.err(Error::NotFound);
                }
                self.next += 1;
                match self.srv.client(self.next) {
                    Ok(h) => {
                        self.sessions.insert(self.next, Session { root, read_only: ro || read_only });
                        r.reply.ok_with(&(), vec![h])
                    }
                    Err(e) => r.reply.err(e),
                }
            }
        }
    }
}
