//! The root task. It is the only process the kernel starts, and the only one
//! that ever holds the full `resource` capability. Its three jobs:
//!
//! 1. start every service with an explicit, minimal list of capabilities;
//! 2. run the service registry, enforcing who may publish or open which name;
//! 3. answer system-information and power requests.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use abi::{ProcStat, power, stat};
use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};
use ostd::{BootFs, Error, Event, Handle, Mem, Proc, Request, Resource, Result, Server, Spawn, env, println, rights, time};
use proto::{reg, sys};

ostd::entry!(main);

/// What a service is allowed to do, decided here and nowhere else.
struct Service {
    name: &'static str,
    publish: &'static [&'static str],
    open: &'static [&'static str],
    /// Extra capabilities from [`Init::grant`].
    caps: &'static [&'static str],
    prio: u64,
    mem_mib: u64,
}

const SERVICES: &[Service] = &[
    Service { name: "windowd", publish: &["win", "win-shell", "input"], open: &[], caps: &["framebuffer", "fonts"], prio: 2, mem_mib: 512 },
    Service { name: "devmgr", publish: &["devices", "block/*", "nic", "ready/*"], open: &["input"], caps: &["hw", "bootfs"], prio: 2, mem_mib: 256 },
    Service { name: "fsd", publish: &["fs", "fs-llmd"], open: &["devices", "block/*"], caps: &[], prio: 3, mem_mib: 1024 },
    Service { name: "authd", publish: &["auth"], open: &["fs"], caps: &[], prio: 3, mem_mib: 128 },
    Service { name: "netd", publish: &["net"], open: &["devices", "nic"], caps: &[], prio: 3, mem_mib: 128 },
    Service { name: "llmd", publish: &["llm", "llm-settings"], open: &["net", "fs-llmd"], caps: &["config"], prio: 3, mem_mib: 256 },
    Service {
        name: "shell",
        publish: &[],
        open: &["win", "win-shell", "auth", "sys", "sys-power", "net", "llm", "llm-settings", "block/*"],
        caps: &["bootfs"],
        prio: 4,
        mem_mib: u64::MAX >> 20,
    },
];

const REG: u64 = 1; // badge space for registry clients starts here
const SYS_INFO: u64 = 1 << 40;
const SYS_POWER: u64 = 1 << 41;

struct Policy {
    publish: Vec<String>,
    open: Vec<String>,
}
impl Policy {
    fn allows(list: &[String], name: &str) -> bool {
        list.iter().any(|p| match p.strip_suffix('*') {
            Some(prefix) => name.starts_with(prefix),
            None => p == name,
        })
    }
}

struct Running {
    proc: Proc,
    restarts: u32,
    started: u64,
}

struct Init {
    /// Arguments passed to every service: hardware facts and boot options.
    args: String,
    res: Resource,
    bootfs_mem: Mem,
    bootfs: BootFs<'static>,
    config: Option<Mem>,
    fonts: Option<Mem>,
    framebuffer: Mem,
    srv: Server,
    policies: BTreeMap<u64, Policy>,
    next_badge: u64,
    next_client: u64,
    names: BTreeMap<String, (u16, Handle)>,
    waiting: Vec<(String, Request)>,
    running: Vec<Option<Running>>,
}

fn main() {
    let bootfs_mem = Mem(env::take("bootfs").expect("bootfs"));
    let bytes = bootfs_mem.map_ro().expect("mapping the boot archive").leak_immutable();
    let config = env::take("config").ok().map(Mem);
    let mut init = Init {
        args: format!("{}{}", env::args(), options(config.as_ref())),
        res: env::resource("resource").expect("resource"),
        bootfs: BootFs::new(bytes).expect("boot archive"),
        bootfs_mem,
        config,
        fonts: None,
        framebuffer: Mem(env::take("framebuffer").expect("framebuffer")),
        srv: Server::new().expect("registry endpoint"),
        policies: BTreeMap::new(),
        next_badge: REG,
        next_client: 1,
        names: BTreeMap::new(),
        waiting: Vec::new(),
        running: Vec::new(),
    };
    init.fonts = init.bootfs.find("fonts").and_then(|f| {
        let m = Mem::new(f.len() as u64).ok()?;
        m.map().ok()?.write(0, f);
        Some(m)
    });
    // init itself provides the `sys` service, in two strengths.
    for (name, badge) in [("sys", SYS_INFO), ("sys-power", SYS_POWER)] {
        let h = init.srv.client(badge).expect("sys");
        init.names.insert(name.into(), (u16::MAX, h));
    }
    for i in 0..SERVICES.len() {
        let r = init.start(i, 0).map_err(|e| println!("cannot start {}: {e:?}", SERVICES[i].name)).ok();
        init.running.push(r);
    }
    // `fault_inject=<service>` kills that service a few seconds after boot, to
    // prove that the rest of the system survives and recovers.
    let mut victim = init.args.split(' ').find_map(|a| a.strip_prefix("fault_inject=")).map(String::from);
    let strike = time::after(6 * time::SEC);
    loop {
        if let Some(v) = victim.take_if(|_| time::now() >= strike)
            && let Some(i) = SERVICES.iter().position(|s| s.name == v)
            && let Some(r) = &init.running[i]
        {
            println!("injecting a fault: killing {v}");
            r.proc.kill();
        }
        match init.srv.next(if victim.is_some() { strike } else { time::FOREVER }) {
            Event::Request(r) if r.badge >= SYS_INFO => init.sys(r),
            Event::Request(r) => init.registry(r),
            Event::Notify(bits) => (0..SERVICES.len()).filter(|i| bits >> i & 1 != 0).for_each(|i| init.died(i)),
            Event::Closed(b) => drop(init.policies.remove(&b)),
            Event::Timeout => {}
        }
    }
}

/// Settings from ORION.CFG that are safe for every service to see. API keys
/// also live in that file, so it is never passed on wholesale.
fn options(config: Option<&Mem>) -> String {
    let Some(m) = config.and_then(|c| c.map_ro().ok()) else { return String::new() };
    let mut b = vec![0; m.len()];
    m.read(0, &mut b);
    let text = String::from_utf8_lossy(&b);
    let mut out = String::new();
    for l in text.lines() {
        if let Some((k, v)) = l.split_once('=')
            && matches!(k.trim(), "root" | "hostname" | "fault_inject")
            && !v.trim().contains(' ')
        {
            out += &format!(" {}={}", k.trim(), v.trim());
        }
    }
    out
}

impl Init {
    fn grant(&self, what: &str) -> Result<Option<Handle>> {
        use rights::*;
        let ro = |m: &Mem| m.0.mint(READ | DUP | GRANT, 0).map(Some);
        match what {
            "framebuffer" => self.framebuffer.0.mint(READ | WRITE | GRANT, 0).map(Some),
            "bootfs" => ro(&self.bootfs_mem),
            "config" => self.config.as_ref().map_or(Ok(None), ro),
            "fonts" => self.fonts.as_ref().map_or(Ok(None), ro),
            "hw" => self.res.0.mint(RES_IRQ | RES_MMIO | RES_PORT | RES_DMA | DUP | GRANT, 0).map(Some),
            _ => Err(Error::NotFound),
        }
    }

    fn registry_client(&mut self, publish: Vec<String>, open: Vec<String>) -> Result<Handle> {
        let badge = self.next_badge;
        self.next_badge += 1;
        self.policies.insert(badge, Policy { publish, open });
        self.srv.client(badge)
    }

    fn start(&mut self, i: usize, restarts: u32) -> Result<Running> {
        let s = &SERVICES[i];
        let image = self.bootfs.find(s.name).ok_or(Error::NotFound)?;
        let own = |l: &[&str]| l.iter().map(|s| String::from(*s)).collect::<Vec<_>>();
        let reg = self.registry_client(own(s.publish), own(s.open))?;
        let log = self.res.0.mint(rights::RES_LOG | rights::DUP | rights::GRANT, 0)?;
        let mut p = Spawn::new(s.name, image).cap("reg", reg).cap("log", log).priority(s.prio).args(&self.args);
        if s.mem_mib < 1 << 40 {
            p = p.memory_limit(s.mem_mib << 20);
        }
        for c in s.caps {
            if let Some(h) = self.grant(c)? {
                p = p.cap(c, h);
            }
        }
        let proc = p.start()?;
        proc.watch(&self.srv.notif, 1 << i)?;
        Ok(Running { proc, restarts, started: time::now() })
    }

    /// Drivers and services are ordinary processes: when one dies, start a
    /// fresh copy. Give up on anything that keeps crashing right away.
    fn died(&mut self, i: usize) {
        let Some(old) = self.running[i].take() else { return };
        let (name, code) = (SERVICES[i].name, old.proc.exit_code());
        let stable = time::now() - old.started > 30 * time::SEC;
        let restarts = if stable { 0 } else { old.restarts + 1 };
        println!("{name} exited with {code:?}");
        if restarts > 3 {
            println!("{name} keeps failing; giving up on it");
            return;
        }
        self.running[i] = self.start(i, restarts).map_err(|e| println!("restarting {name}: {e:?}")).ok();
    }

    fn registry(&mut self, mut r: Request) {
        let Some(p) = self.policies.get(&r.badge) else { return r.reply.err(Error::Denied) };
        match r.decode::<reg::Req>() {
            Ok(reg::Req::Publish { name, class }) => {
                if !Policy::allows(&p.publish, &name) {
                    println!("denied: publishing {name}");
                    return r.reply.err(Error::Denied);
                }
                match r.take_handle() {
                    Ok(h) => {
                        self.names.insert(name.clone(), (class, h));
                        r.reply.ok(&());
                        let (ready, rest) = core::mem::take(&mut self.waiting).into_iter().partition(|w| w.0 == name);
                        self.waiting = rest;
                        for (name, r) in ready as Vec<(String, Request)> {
                            self.connect(&name, r);
                        }
                    }
                    Err(e) => r.reply.err(e),
                }
            }
            Ok(reg::Req::Open { name }) => {
                if !Policy::allows(&p.open, &name) {
                    println!("denied: opening {name}");
                    return r.reply.err(Error::Denied);
                }
                self.connect(&name, r)
            }
            Ok(reg::Req::List { prefix }) => {
                let l: Vec<&String> =
                    self.names.keys().filter(|n| n.starts_with(&prefix) && Policy::allows(&p.open, n)).collect();
                r.reply.ok(&l)
            }
            Ok(reg::Req::Derive { publish, open }) => {
                // Every requested pattern must already be covered by ours.
                let covered = |want: &[String], have: &[String]| want.iter().all(|w| Policy::allows(have, w));
                if !covered(&publish, &p.publish) || !covered(&open, &p.open) {
                    return r.reply.err(Error::Denied);
                }
                match self.registry_client(publish, open) {
                    Ok(h) => r.reply.ok_with(&(), vec![h]),
                    Err(e) => r.reply.err(e),
                }
            }
            Err(e) => r.reply.err(e),
        }
    }

    fn connect(&mut self, name: &str, r: Request) {
        let Some((class, h)) = self.names.get(name) else {
            return self.waiting.push((name.into(), r)); // answered when published
        };
        let h = if *class == u16::MAX {
            h.dup()
        } else {
            self.next_client += 1;
            h.mint(rights::ALL, 1 << 63 | (*class as u64) << 48 | self.next_client)
        };
        match h {
            Ok(h) => r.reply.ok_with(&(), vec![h]),
            Err(e) => r.reply.err(e),
        }
    }

    fn sys(&mut self, r: Request) {
        match r.decode::<sys::Req>() {
            Ok(sys::Req::Procs) => {
                let mut b = vec![0; 64 * 1024];
                let n = self.res.stat(stat::PROCS, &mut b).unwrap_or(0);
                let l: Vec<sys::ProcInfo> = b[..n]
                    .chunks_exact(ProcStat::SIZE)
                    .filter_map(ProcStat::from_bytes)
                    .map(|p| sys::ProcInfo {
                        id: p.id,
                        name: p.name().into(),
                        prio: p.prio,
                        kib: p.pages * 4,
                        handles: p.handles,
                        cpu_ns: p.cpu_ns,
                    })
                    .collect();
                r.reply.ok(&l)
            }
            Ok(sys::Req::Memory) => {
                let mut b = [0; 32];
                let _ = self.res.stat(stat::MEMORY, &mut b);
                let q = |i: usize| b[i * 8..i * 8 + 8].iter().rev().fold(0u64, |a, x| a << 8 | *x as u64);
                r.reply.ok(&sys::Memory { total_kib: q(0) * 4, free_kib: q(1) * 4, uptime_ns: q(2), idle_ns: q(3) })
            }
            Ok(sys::Req::Log) => {
                let mut b = vec![0; 32 * 1024];
                let n = self.res.stat(stat::KLOG, &mut b).unwrap_or(0);
                r.reply.ok(&format!("{}", String::from_utf8_lossy(&b[..n])))
            }
            Ok(sys::Req::Power { reboot }) if r.badge == SYS_POWER => {
                println!("{}", if reboot { "rebooting" } else { "powering off" });
                r.reply.ok(&());
                let _ = self.res.power(if reboot { power::REBOOT } else { power::OFF });
            }
            Ok(_) => r.reply.err(Error::Denied),
            Err(e) => r.reply.err(e),
        }
    }
}
