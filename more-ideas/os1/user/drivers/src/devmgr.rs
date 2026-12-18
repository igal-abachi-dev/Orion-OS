//! Device manager: enumerates PCI, sets up interrupts, and starts one isolated
//! driver process per device with just that device's capabilities.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use ostd::{BootFs, Event, Handle, Irq, Mapping, Mem, Notif, Ports, Proc, Resource, Result, Server, Spawn, cache, env, println, rights, time};
use proto::reg::Registry;

ostd::entry!(main);

/// PCI configuration space, memory mapped (PCIe) or through the legacy ports.
enum Config {
    Ecam { hw: Handle, base: u64, first: u8, last: u8, bus: Option<(u8, Mapping)> },
    Ports(Ports),
}
#[derive(Clone, Copy)]
struct Addr {
    bus: u8,
    dev: u8,
    fun: u8,
}

impl Config {
    fn new(hw: &Resource) -> Config {
        let v: Vec<u64> = env::arg("ecam").unwrap_or("").split(',').map(parse_num).collect();
        match v[..] {
            [base, first, last] if base != 0 => {
                Config::Ecam { hw: hw.0.dup().expect("hw"), base, first: first as u8, last: last as u8, bus: None }
            }
            _ => Config::Ports(hw.ports(0xCF8, 8).expect("PCI ports")),
        }
    }
    fn window(&mut self, a: Addr) -> Option<(&Mapping, usize)> {
        let Config::Ecam { hw, base, first, last, bus } = self else { return None };
        if a.bus < *first || a.bus > *last {
            return None;
        }
        if bus.as_ref().is_none_or(|b| b.0 != a.bus) {
            let r = Resource(hw.dup().ok()?);
            let m = r.phys(*base + ((a.bus - *first) as u64) * (1 << 20), 1 << 20, cache::UC).ok()?;
            *bus = Some((a.bus, m.map().ok()?));
        }
        bus.as_ref().map(|b| (&b.1, (a.dev as usize) << 15 | (a.fun as usize) << 12))
    }
    fn r32(&mut self, a: Addr, off: u16) -> u32 {
        if let Config::Ports(p) = self {
            p.w32(0, 1 << 31 | (a.bus as u32) << 16 | (a.dev as u32) << 11 | (a.fun as u32) << 8 | (off & 0xFC) as u32);
            return p.r32(4);
        }
        self.window(a).map_or(!0, |(m, o)| m.r32(o + off as usize))
    }
    fn w32(&mut self, a: Addr, off: u16, v: u32) {
        if let Config::Ports(p) = self {
            p.w32(0, 1 << 31 | (a.bus as u32) << 16 | (a.dev as u32) << 11 | (a.fun as u32) << 8 | (off & 0xFC) as u32);
            return p.w32(4, v);
        }
        if let Some((m, o)) = self.window(a) {
            m.w32(o + off as usize, v)
        }
    }
    /// Offset of a capability with the given id.
    fn find_cap(&mut self, a: Addr, id: u8) -> Option<u16> {
        if self.r32(a, 4) >> 20 & 1 == 0 {
            return None;
        }
        let mut at = (self.r32(a, 0x34) & 0xFC) as u16;
        for _ in 0..48 {
            if at == 0 {
                break;
            }
            let v = self.r32(a, at);
            if v as u8 == id {
                return Some(at);
            }
            at = (v >> 8 & 0xFC) as u16;
        }
        None
    }
    /// Base and size of a memory BAR.
    fn bar(&mut self, a: Addr, n: u16) -> Option<(u64, u64)> {
        let off = 0x10 + n * 4;
        let lo = self.r32(a, off);
        if lo & 1 != 0 {
            return None;
        }
        let wide = lo >> 1 & 3 == 2;
        let hi = if wide { self.r32(a, off + 4) } else { 0 };
        let cmd = self.r32(a, 4) & 0xFFFF;
        self.w32(a, 4, cmd & !3); // stop decoding while probing
        self.w32(a, off, !0);
        let mut mask = (self.r32(a, off) & !0xF) as u64 | 0xFFFF_FFFF << 32;
        self.w32(a, off, lo);
        if wide {
            self.w32(a, off + 4, !0);
            mask = mask & 0xFFFF_FFFF | (self.r32(a, off + 4) as u64) << 32;
            self.w32(a, off + 4, hi);
        }
        self.w32(a, 4, cmd);
        let base = (lo & !0xF) as u64 | (hi as u64) << 32;
        (base != 0 && mask as u32 != 0).then(|| (base, (!mask).wrapping_add(1)))
    }
}

fn parse_num(s: &str) -> u64 {
    match s.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).unwrap_or(0),
        None => s.parse().unwrap_or(0),
    }
}

/// Which driver handles a device, and what it publishes.
fn driver_for(vendor: u16, device: u16, class: u32) -> Option<(&'static str, &'static str)> {
    match (class >> 8, vendor, device) {
        (0x010802, ..) => Some(("nvme", "block/nvme")),
        (0x010601, ..) => Some(("ahci", "block/sata")),
        (0x0C0330, ..) => Some(("xhci", "")),
        // 82574L, 82579, I217, I218, I219 and the later on-board variants.
        (0x020000, 0x8086, 0x10D3 | 0x10EA | 0x1502 | 0x1503 | 0x153A | 0x153B | 0x155A | 0x1559 | 0x15A0..=0x15A3)
        | (0x020000, 0x8086, 0x156F | 0x1570 | 0x15B7..=0x15BE | 0x15D6..=0x15D8 | 0x15DF..=0x15E3)
        | (0x020000, 0x8086, 0x0D4C..=0x0D4F | 0x0D53 | 0x0D55 | 0x0DC5..=0x0DC8 | 0x15F4 | 0x15F5 | 0x15F9..=0x15FC)
        | (0x020000, 0x8086, 0x1A1C..=0x1A1F | 0x550A..=0x5511 | 0x57A0 | 0x57A1 | 0x57B3..=0x57BA) => Some(("e1000e", "nic")),
        _ => None,
    }
}

struct Manager {
    hw: Resource,
    cfg: Config,
    bootfs: BootFs<'static>,
    reg: Registry,
    started: Vec<Proc>,
    ready: Notif,
    units: [u32; 8],
}

fn main() {
    let hw = env::resource("hw").expect("hardware capability");
    let bootfs = Mem(env::take("bootfs").expect("bootfs")).map_ro().expect("bootfs").leak_immutable();
    let mut m = Manager {
        cfg: Config::new(&hw),
        hw,
        bootfs: BootFs::new(bootfs).expect("bootfs"),
        reg: Registry::get(),
        started: Vec::new(),
        ready: Notif::new().expect("notification"),
        units: [0; 8],
    };
    if let Err(e) = m.ps2() {
        println!("no PS/2 controller: {e:?}");
    }
    m.scan(0, 0);
    // Wait for every driver to finish probing, so that services which depend
    // on "all disks" do not have to guess. A dead or stuck driver cannot hold
    // the system up for long.
    let all = (1u64 << m.started.len()) - 1;
    let (mut seen, end) = (0, time::after(8 * time::SEC));
    while seen & all != all {
        match m.ready.wait(end) {
            Ok(b) => seen |= b,
            Err(_) => {
                println!("some drivers did not become ready (mask {:#x} of {all:#x})", seen);
                break;
            }
        }
    }
    let mut srv = Server::new().expect("endpoint");
    m.reg.publish("devices", 0, srv.client(0).expect("client")).expect("publish");
    println!("{} drivers running", m.started.iter().filter(|p| p.exit_code().is_none()).count());
    loop {
        if let Event::Request(r) = srv.next(time::FOREVER) {
            r.reply.ok(&());
        }
    }
}

impl Manager {
    fn scan(&mut self, bus: u8, depth: u32) {
        for dev in 0..32 {
            let mut funs = 1;
            let mut fun = 0;
            while fun < funs {
                let a = Addr { bus, dev, fun };
                fun += 1;
                let id = self.cfg.r32(a, 0);
                if id as u16 == 0xFFFF {
                    continue;
                }
                let kind = self.cfg.r32(a, 0x0C) >> 16;
                if a.fun == 0 && kind & 0x80 != 0 {
                    funs = 8;
                }
                if kind & 0x7F == 1 {
                    let next = (self.cfg.r32(a, 0x18) >> 8) as u8;
                    if next > bus && depth < 16 {
                        self.scan(next, depth + 1);
                    }
                    continue;
                }
                self.device(a, id as u16, (id >> 16) as u16);
            }
        }
    }

    fn device(&mut self, a: Addr, vendor: u16, device: u16) {
        let class = self.cfg.r32(a, 8);
        let what = format!("pci {:02x}:{:02x}.{} {vendor:04x}:{device:04x} class {:06x}", a.bus, a.dev, a.fun, class >> 8);
        let Some((driver, publish)) = driver_for(vendor, device, class) else {
            return println!("{what}");
        };
        match self.start(a, driver, publish, device) {
            Ok(()) => println!("{what} -> {driver}"),
            Err(e) => println!("{what} -> {driver} failed: {e:?}"),
        }
    }

    fn start(&mut self, a: Addr, driver: &'static str, publish: &str, device: u16) -> Result<()> {
        let unit = {
            let k = ["nvme", "ahci", "xhci", "e1000e"].iter().position(|d| *d == driver).unwrap_or(7);
            self.units[k] += 1;
            self.units[k] - 1
        };
        // AHCI's registers are behind BAR 5, everything else uses BAR 0.
        let n = if driver == "ahci" { 5 } else { 0 };
        let (base, size) = self.cfg.bar(a, n).ok_or(ostd::Error::NotFound)?;
        if let Some(pm) = self.cfg.find_cap(a, 1) {
            let v = self.cfg.r32(a, pm + 4);
            if v & 3 != 0 {
                self.cfg.w32(a, pm + 4, v & !3); // wake from D3
                time::sleep(20 * time::MS);
            }
        }
        // Memory decoding and bus mastering on, legacy interrupt line off.
        let cmd = self.cfg.r32(a, 4) & 0xFFFF;
        self.cfg.w32(a, 4, cmd | 0x406);
        let irq = self.message_interrupt(a)?;
        let bar = self.hw.phys(base, size, cache::UC)?;
        let bit = self.started.len();
        let dma = self.hw.0.mint(rights::RES_DMA | rights::GRANT, 0)?;
        let name = format!("{publish}{}", if publish.starts_with("block/") { format!("{unit}*") } else { String::new() });
        let reg = if publish.is_empty() { self.reg.derive(&[], &["input"])? } else { self.reg.derive(&[&name], &[])? };
        self.spawn(driver, Vec::from([("bar", bar.0), ("irq", irq.0), ("dma", dma), ("reg", reg)]), &format!("unit={unit} device={device} bit={bit}"))
    }

    fn spawn(&mut self, driver: &str, caps: Vec<(&str, Handle)>, args: &str) -> Result<()> {
        let image = self.bootfs.find(driver).ok_or(ostd::Error::NotFound)?;
        let mut p = Spawn::new(driver, image).priority(2).memory_limit(32 << 20).args(args);
        for (n, h) in caps {
            p = p.cap(n, h);
        }
        if let Some(l) = env::share_log() {
            p = p.cap("log", l);
        }
        let proc = p.cap("ready", self.ready.sender()?).start()?;
        proc.watch(&self.ready, 1 << self.started.len())?; // a dead driver counts as done
        self.started.push(proc);
        Ok(())
    }

    /// Route the device's MSI (preferred: one vector, no table) or MSI-X
    /// interrupt to a fresh capability.
    fn message_interrupt(&mut self, a: Addr) -> Result<Irq> {
        let (irq, addr, data) = self.hw.msi()?;
        if let Some(c) = self.cfg.find_cap(a, 5) {
            let ctl = self.cfg.r32(a, c);
            self.cfg.w32(a, c + 4, addr);
            if ctl >> 23 & 1 != 0 {
                self.cfg.w32(a, c + 8, 0);
                self.cfg.w32(a, c + 12, data);
            } else {
                self.cfg.w32(a, c + 8, data);
            }
            self.cfg.w32(a, c, ctl & !(7 << 20) | 1 << 16);
            return Ok(irq);
        }
        let c = self.cfg.find_cap(a, 0x11).ok_or(ostd::Error::NotFound)?;
        let t = self.cfg.r32(a, c + 4);
        let (base, _) = self.cfg.bar(a, (t & 7) as u16).ok_or(ostd::Error::NotFound)?;
        let at = base + (t & !7) as u64;
        let page = at & !0xFFF;
        let m = self.hw.phys(page, 4096, cache::UC)?.map()?;
        let o = (at - page) as usize;
        let ctl = self.cfg.r32(a, c);
        self.cfg.w32(a, c, ctl | 1 << 31);
        for (i, v) in [addr, 0, data, 0].into_iter().enumerate() {
            m.w32(o + i * 4, v);
        }
        self.cfg.w32(a, c, (ctl | 1 << 31) & !(1 << 30));
        Ok(irq)
    }

    fn ps2(&mut self) -> Result<()> {
        let caps = Vec::from([
            ("data", self.hw.ports(0x60, 1)?.0),
            ("command", self.hw.ports(0x64, 1)?.0),
            ("irq-key", self.hw.irq(1, abi::irqflag::ISA)?.0),
            ("irq-mouse", self.hw.irq(12, abi::irqflag::ISA)?.0),
            ("reg", self.reg.derive(&[], &["input"])?),
        ]);
        let bit = self.started.len();
        self.spawn("ps2", caps, &format!("bit={bit}"))
    }
}
