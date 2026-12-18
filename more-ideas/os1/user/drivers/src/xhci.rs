//! USB 3 host controller (xHCI) with keyboards, mice and tablets.
//!
//! Devices are used through the HID report protocol: the report descriptor is
//! parsed for the few fields we care about, so wheels, extra buttons and
//! absolute pointers work without special cases. Hubs are not supported yet;
//! devices must be plugged into the computer itself.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{collections::BTreeMap, rc::Rc, vec, vec::Vec};
use drivers::{Device, Dma, Service, read_vec, wait_until};
use ostd::{Client, Error, Mapping, Notif, Resource, Result, println, time};
use proto::input::Event;

ostd::entry!(main);

const RING: usize = 256; // transfer request blocks per page
const LINK: u32 = 6;

/// A producer ring of transfer request blocks, one page long.
struct Ring {
    d: Dma,
    at: usize,
    cycle: u32,
}
impl Ring {
    fn new(hw: &Resource) -> Ring {
        Ring { d: Dma::new(hw, 4096), at: 0, cycle: 1 }
    }
    /// Queue a block; returns its physical address.
    fn push(&mut self, param: u64, status: u32, control: u32) -> u64 {
        if self.at == RING - 1 {
            let o = self.at * 16;
            self.d.m.w64(o, self.d.pa);
            self.d.m.w32(o + 8, 0);
            self.d.m.w32(o + 12, LINK << 10 | 1 << 1 | self.cycle); // toggle cycle
            (self.at, self.cycle) = (0, self.cycle ^ 1);
        }
        let o = self.at * 16;
        self.d.m.w64(o, param);
        self.d.m.w32(o + 8, status);
        self.d.m.w32(o + 12, control | self.cycle); // hands it to the controller
        self.at += 1;
        self.d.pa + o as u64
    }
}

/// Where to find values inside a device's input reports.
#[derive(Default, Debug, Clone)]
struct Field {
    report: u8,
    bit: usize,
    size: usize,
    relative: bool,
    min: i32,
    max: i32,
}
#[derive(Default, Debug)]
struct Layout {
    ids: bool,
    x: Option<Field>,
    y: Option<Field>,
    wheel: Option<Field>,
    buttons: Vec<Field>,
    /// Modifier bits (one bit each) and key arrays (one byte each).
    modifiers: Vec<(u8, Field)>,
    keys: Vec<Field>,
}

/// One interrupt endpoint that delivers reports. A wireless receiver has
/// several: typically a keyboard and a mouse.
struct Input {
    /// Device context index of the endpoint.
    dci: usize,
    ring: Ring,
    buf: Dma,
    len: usize,
    layout: Layout,
    held: Vec<u8>,
    buttons: u8,
}

struct Usb {
    ctx: Dma,
    control: Ring,
    inputs: Vec<Input>,
}

struct Xhci {
    r: Mapping,
    dma: Rc<Resource>,
    irq: Notif,
    op: usize,
    rt: usize,
    db: usize,
    ports: usize,
    stride: usize,
    dcbaa: Dma,
    _scratch: Vec<Dma>,
    cmd: Ring,
    evt: Dma,
    evt_at: usize,
    evt_cycle: u32,
    /// Transfer events that arrived while waiting for something else.
    pending: Vec<(u64, u32, u32)>,
    devs: BTreeMap<u8, Usb>,
    by_port: BTreeMap<usize, u8>,
    changed: bool,
}

fn main() {
    let (hw, svc) = Device::take();
    let irq = Notif::new().expect("notification");
    hw.irq.bind(&irq, 1).expect("irq");
    match Xhci::start(hw.regs, hw.dma, irq) {
        Ok(x) => run(x, &svc),
        Err(e) => println!("controller did not start: {e:?}"),
    }
}

fn run(mut x: Xhci, svc: &Service) {
    time::sleep(120 * time::MS); // let connected devices announce themselves
    x.scan();
    println!("{} ports, {} input device(s)", x.ports, x.devs.len());
    svc.ready();
    let out = svc.reg.open("input").expect("input service");
    loop {
        let _ = x.irq.wait(time::after(time::SEC));
        x.events();
        for (_, status, control) in core::mem::take(&mut x.pending) {
            x.report(&out, (control >> 24) as u8, (control >> 16 & 31) as usize, status);
        }
        if core::mem::take(&mut x.changed) {
            time::sleep(100 * time::MS); // debounce
            x.events();
            x.scan();
        }
    }
}

impl Xhci {
    fn start(r: Mapping, dma: Rc<Resource>, irq: Notif) -> Result<Xhci> {
        let cap = r.r32(0);
        let (op, hcs1, hcs2, hcc) = ((cap & 0xFF) as usize, r.r32(4), r.r32(8), r.r32(0x10));
        let (db, rt) = ((r.r32(0x14) & !3) as usize, (r.r32(0x18) & !0x1F) as usize);

        // Take over from the firmware, which may be emulating a PS/2 keyboard
        // with this controller: otherwise both would drive the hardware.
        let mut at = (hcc >> 16) as usize * 4;
        while at != 0 && at + 8 <= r.len() {
            let c = r.r32(at);
            if c as u8 == 1 {
                r.w32(at, c | 1 << 24);
                if !wait_until(1000, || r.r32(at) & 1 << 16 == 0) {
                    println!("firmware does not release the controller");
                }
                r.w32(at + 4, r.r32(at + 4) & 0x000E_1FEE | 0xE000_0000); // no more SMIs
            }
            let next = (c >> 8 & 0xFF) as usize * 4;
            at = if next == 0 { 0 } else { at + next };
        }

        r.w32(op, r.r32(op) & !1);
        wait_until(100, || r.r32(op + 4) & 1 != 0);
        r.w32(op, 2); // reset
        if !wait_until(2000, || r.r32(op) & 2 == 0 && r.r32(op + 4) & 1 << 11 == 0) {
            return Err(Error::TimedOut);
        }
        let slots = (hcs1 & 0xFF).min(64);
        r.w32(op + 0x38, slots);
        let dcbaa = Dma::new(&dma, 4096);
        // Working memory the controller may ask for.
        let n = ((hcs2 >> 21 & 0x1F) << 5 | hcs2 >> 27) as usize;
        let mut scratch = Vec::new();
        if n > 0 {
            let list = Dma::new(&dma, (n * 8).next_multiple_of(4096));
            for i in 0..n {
                let p = Dma::new(&dma, 4096);
                list.m.w64(i * 8, p.pa);
                scratch.push(p);
            }
            dcbaa.m.w64(0, list.pa);
            scratch.push(list);
        }
        r.w64(op + 0x30, dcbaa.pa);
        let cmd = Ring::new(&dma);
        r.w64(op + 0x18, cmd.d.pa | 1);
        // One event ring of one segment; its table sits in a second page.
        let evt = Dma::new(&dma, 8192);
        evt.m.w64(4096, evt.pa);
        evt.m.w32(4096 + 8, RING as u32);
        let ir = rt + 0x20;
        r.w32(ir + 8, 1);
        r.w64(ir + 0x18, evt.pa | 1 << 3);
        r.w64(ir + 0x10, evt.pa + 4096);
        r.w32(ir + 4, 1000); // at most one interrupt per 250 us
        r.w32(ir, 3);
        r.w32(op, 1 | 1 << 2); // run, interrupts on
        if !wait_until(100, || r.r32(op + 4) & 1 == 0) {
            return Err(Error::Io);
        }
        Ok(Xhci {
            stride: if hcc & 1 << 2 != 0 { 64 } else { 32 },
            ports: (hcs1 >> 24) as usize,
            r,
            dma,
            irq,
            op,
            rt,
            db,
            dcbaa,
            _scratch: scratch,
            cmd,
            evt,
            evt_at: 0,
            evt_cycle: 1,
            pending: Vec::new(),
            devs: BTreeMap::new(),
            by_port: BTreeMap::new(),
            changed: false,
        })
    }

    // ----- events ---------------------------------------------------------------

    /// Drain the event ring. Returns (pointer, status, control) of command
    /// completions; transfer events go to `pending`.
    fn events(&mut self) -> Vec<(u64, u32, u32)> {
        let mut done = Vec::new();
        self.r.w32(self.op + 4, 1 << 3); // acknowledge, then look
        self.r.w32(self.rt + 0x20, self.r.r32(self.rt + 0x20) | 1);
        loop {
            let o = self.evt_at * 16;
            let control = self.evt.m.r32(o + 12);
            if control & 1 != self.evt_cycle {
                break;
            }
            let e = (self.evt.m.r64(o), self.evt.m.r32(o + 8), control);
            match control >> 10 & 0x3F {
                32 => self.pending.push(e),
                33 => done.push(e),
                34 => self.changed = true,
                _ => {}
            }
            self.evt_at += 1;
            if self.evt_at == RING {
                (self.evt_at, self.evt_cycle) = (0, self.evt_cycle ^ 1);
            }
        }
        let p = self.evt.pa + self.evt_at as u64 * 16;
        self.r.w64(self.rt + 0x38, p | 1 << 3);
        done
    }

    /// Run a command; returns the slot id from its completion.
    fn command(&mut self, param: u64, control: u32) -> Result<u8> {
        let at = self.cmd.push(param, 0, control);
        self.r.w32(self.db, 0);
        let end = time::after(2 * time::SEC);
        while time::now() < end {
            for (p, status, control) in self.events() {
                if p == at {
                    return if status >> 24 == 1 { Ok((control >> 24) as u8) } else { Err(Error::Io) };
                }
            }
            let _ = self.irq.wait(time::after(2 * time::MS));
        }
        Err(Error::TimedOut)
    }

    /// Control transfer on endpoint 0. With `buf` of nonzero length, data
    /// flows from the device.
    fn control(&mut self, slot: u8, req: u8, what: u8, value: u16, index: u16, buf: &Dma, len: usize) -> Result<()> {
        let dev = self.devs.get_mut(&slot).ok_or(Error::NotFound)?;
        let setup = req as u64 | (what as u64) << 8 | (value as u64) << 16 | (index as u64) << 32 | (len as u64) << 48;
        let input = len > 0;
        dev.control.push(setup, 8, 2 << 10 | 1 << 6 | if input { 3 << 16 } else { 0 });
        if input {
            dev.control.push(buf.pa, len as u32, 3 << 10 | 1 << 16);
        }
        // The status stage runs against the data direction; only it reports.
        let last = dev.control.push(0, 0, 4 << 10 | 1 << 5 | if input { 0 } else { 1 << 16 });
        self.r.w32(self.db + slot as usize * 4, 1);
        let end = time::after(time::SEC);
        while time::now() < end {
            self.events();
            let mine = |e: &(u64, u32, u32)| (e.2 >> 24) as u8 == slot && e.2 >> 16 & 0x1F == 1;
            if let Some(i) = self.pending.iter().position(mine) {
                let (p, status, _) = self.pending.remove(i);
                return match status >> 24 {
                    1 if p == last => Ok(()),
                    13 => continue, // short packet: the status stage follows
                    _ => Err(Error::Io),
                };
            }
            let _ = self.irq.wait(time::after(2 * time::MS));
        }
        Err(Error::TimedOut)
    }

    // ----- devices ------------------------------------------------------------------

    fn scan(&mut self) {
        for p in 0..self.ports {
            let reg = self.op + 0x400 + p * 0x10;
            let v = self.r.r32(reg);
            // Change bits are cleared by writing ones; the enable bit must be
            // written as zero or the port would be disabled.
            self.r.w32(reg, v & 0x0E00_C3E0 | v & 0x00FE_0000);
            let (there, known) = (v & 1 != 0, self.by_port.contains_key(&p));
            if !there && known {
                if let Some(slot) = self.by_port.remove(&p) {
                    println!("port {}: unplugged", p + 1);
                    let _ = self.command(0, 10 << 10 | (slot as u32) << 24);
                    self.devs.remove(&slot);
                    self.dcbaa.m.w64(slot as usize * 8, 0);
                }
            } else if there && !known {
                match self.attach(p, reg) {
                    Ok(slot) => drop(self.by_port.insert(p, slot)),
                    Err(e) => println!("port {}: device ignored ({e:?})", p + 1),
                }
            }
        }
    }

    fn attach(&mut self, port: usize, reg: usize) -> Result<u8> {
        if self.r.r32(reg) & 2 == 0 {
            // USB 2 ports need a reset before they are enabled.
            self.r.w32(reg, self.r.r32(reg) & 0x0E00_C3E0 | 1 << 4);
            if !wait_until(500, || self.r.r32(reg) & 1 << 21 != 0) {
                return Err(Error::TimedOut);
            }
            self.r.w32(reg, self.r.r32(reg) & 0x0E00_C3E0 | 1 << 21);
            time::sleep(20 * time::MS);
        }
        let speed = self.r.r32(reg) >> 10 & 15;
        let slot = self.command(0, 9 << 10)?;
        match self.enumerate(slot, port, speed) {
            Ok(()) => Ok(slot),
            Err(e) => {
                let _ = self.command(0, 10 << 10 | (slot as u32) << 24);
                self.devs.remove(&slot);
                self.dcbaa.m.w64(slot as usize * 8, 0);
                Err(e)
            }
        }
    }

    fn enumerate(&mut self, slot: u8, port: usize, speed: u32) -> Result<()> {
        let s = self.stride;
        let ctx = Dma::new(&self.dma, 4096);
        self.dcbaa.m.w64(slot as usize * 8, ctx.pa);
        let control = Ring::new(&self.dma);
        // Input context: control block, slot context, endpoint 0 context.
        let input = Dma::new(&self.dma, 4096);
        input.m.w32(4, 3);
        input.m.w32(s, 1 << 27 | speed << 20);
        input.m.w32(s + 4, (port as u32 + 1) << 16);
        let packet: u32 = match speed {
            2 => 8,
            1 | 3 => 64,
            _ => 512,
        };
        input.m.w32(2 * s + 4, 3 << 1 | 4 << 3 | packet << 16);
        input.m.w64(2 * s + 8, control.d.pa | 1);
        input.m.w32(2 * s + 16, 8);
        self.devs.insert(slot, Usb { ctx, control, inputs: Vec::new() });
        self.command(input.pa, 11 << 10 | (slot as u32) << 24)?;

        let buf = Dma::new(&self.dma, 4096);
        self.control(slot, 0x80, 6, 0x0100, 0, &buf, 8)?;
        let real = buf.m.r8(7) as u32;
        if speed == 1 && real != packet && matches!(real, 8 | 16 | 32) {
            // Full-speed devices may use a smaller packet than assumed.
            input.m.w32(4, 2);
            input.m.w32(2 * s + 4, 3 << 1 | 4 << 3 | real << 16);
            self.command(input.pa, 13 << 10 | (slot as u32) << 24)?;
        }
        self.control(slot, 0x80, 6, 0x0100, 0, &buf, 18)?;
        let d = read_vec(&buf.m, 0, 18);
        let (vendor, product, class) = (u16::from_le_bytes([d[8], d[9]]), u16::from_le_bytes([d[10], d[11]]), d[4]);
        self.control(slot, 0x80, 6, 0x0200, 0, &buf, 9)?;
        let total = (buf.m.r16(2) as usize).min(4096);
        self.control(slot, 0x80, 6, 0x0200, 0, &buf, total)?;
        let cfg = read_vec(&buf.m, 0, total);
        let found = find_hid(&cfg);
        if found.is_empty() {
            println!("port {}: {vendor:04x}:{product:04x} class {class:#x}, no driver", port + 1);
            return Err(Error::NotFound);
        }

        // Add the interrupt endpoints to the device's context.
        let dci = |h: &Hid| h.endpoint as usize * 2 + 1;
        let top = found.iter().map(dci).max().unwrap_or(1);
        input.m.zero(0, 4096);
        input.m.w32(4, found.iter().fold(1, |a, h| a | 1 << dci(h)));
        for i in 0..4 {
            input.m.w32(s + i * 4, self.devs[&slot].ctx.m.r32(i * 4));
        }
        input.m.w32(s, input.m.r32(s) & !(31 << 27) | (top as u32) << 27);
        let mut inputs = Vec::new();
        for h in &found {
            let (e, ring, packet) = ((dci(h) + 1) * s, Ring::new(&self.dma), h.packet as u32);
            // Interval as a power of two of 125 us.
            let interval = match speed {
                1 | 2 => (h.interval.max(1) as u32 * 8).ilog2(),
                _ => (h.interval as u32).clamp(1, 16) - 1,
            };
            input.m.w32(e, interval << 16);
            input.m.w32(e + 4, 3 << 1 | 7 << 3 | packet << 16);
            input.m.w64(e + 8, ring.d.pa | 1);
            input.m.w32(e + 16, packet << 16 | packet);
            inputs.push(ring);
        }
        self.command(input.pa, 12 << 10 | (slot as u32) << 24)?;

        self.control(slot, 0x00, 9, cfg[5] as u16, 0, &buf, 0)?;
        for (h, ring) in found.iter().zip(inputs) {
            let len = h.report_len.min(4096);
            self.control(slot, 0x81, 6, 0x2200, h.interface as u16, &buf, len)?;
            let layout = parse_report(&read_vec(&buf.m, 0, len));
            let kind = match &layout {
                l if !l.keys.is_empty() => "keyboard",
                l if l.x.as_ref().is_some_and(|x| !x.relative) => "tablet",
                l if l.x.is_some() => "mouse",
                _ => continue,
            };
            println!("port {}: {kind} {vendor:04x}:{product:04x}", port + 1);
            let buf = Dma::new(&self.dma, 4096);
            let i = Input { dci: dci(h), ring, buf, len: h.packet, layout, held: Vec::new(), buttons: 0 };
            if let Some(u) = self.devs.get_mut(&slot) {
                u.inputs.push(i);
            }
        }
        if self.devs[&slot].inputs.is_empty() {
            return Err(Error::NotFound);
        }
        // Report only on change. Devices may refuse this, which stalls the
        // control endpoint, so it is the last thing we use it for.
        let _ = self.control(slot, 0x21, 10, 0, found[0].interface as u16, &buf, 0);
        for i in 0..self.devs[&slot].inputs.len() {
            self.arm(slot, i);
        }
        Ok(())
    }

    /// Ask for the next report.
    fn arm(&mut self, slot: u8, i: usize) {
        if let Some(i) = self.devs.get_mut(&slot).and_then(|u| u.inputs.get_mut(i)) {
            i.ring.push(i.buf.pa, i.len as u32, 1 << 10 | 1 << 5 | 1 << 2);
            self.r.w32(self.db + slot as usize * 4, i.dci as u32);
        }
    }

    fn report(&mut self, out: &Client, slot: u8, dci: usize, status: u32) {
        let Some(u) = self.devs.get_mut(&slot) else { return };
        let Some(n) = u.inputs.iter().position(|i| i.dci == dci) else { return };
        let i = &mut u.inputs[n];
        if !matches!(status >> 24, 1 | 13) {
            return println!("slot {slot}: transfer error {}", status >> 24);
        }
        let len = i.len.saturating_sub((status & 0xFF_FFFF) as usize);
        let data = read_vec(&i.buf.m, 0, len);
        let ev = decode(&i.layout, &data, &mut i.held, &mut i.buttons);
        if !ev.is_empty() {
            let _ = out.call::<Vec<Event>, ()>(&ev);
        }
        self.arm(slot, n);
    }
}

// ----- descriptors ------------------------------------------------------------------

struct Hid {
    interface: u8,
    endpoint: u8,
    packet: usize,
    interval: u8,
    report_len: usize,
}

/// Every HID interface with an interrupt input endpoint.
fn find_hid(cfg: &[u8]) -> Vec<Hid> {
    let (mut at, mut cur, mut out) = (0, None::<Hid>, Vec::new());
    while let Some(&[len, kind]) = cfg.get(at..at + 2) {
        let Some(d) = cfg.get(at..at + len as usize).filter(|d| d.len() >= 2) else { break };
        match kind {
            4 if d.len() >= 9 => {
                cur = (d[5] == 3).then_some(Hid { interface: d[2], endpoint: 0, packet: 0, interval: 0, report_len: 0 })
            }
            0x21 if d.len() >= 9 => {
                if let Some(h) = &mut cur {
                    h.report_len = u16::from_le_bytes([d[7], d[8]]) as usize;
                }
            }
            5 if d.len() >= 7 && d[2] & 0x80 != 0 && d[3] & 3 == 3 => {
                if let Some(mut h) = cur.take().filter(|h| h.report_len > 0) {
                    h.endpoint = d[2] & 15;
                    h.packet = (u16::from_le_bytes([d[4], d[5]]) & 0x7FF) as usize;
                    h.interval = d[6];
                    out.push(h);
                }
            }
            _ => {}
        }
        at += len as usize;
    }
    out
}

/// Extract pointer, button and key fields from a HID report descriptor.
fn parse_report(d: &[u8]) -> Layout {
    #[derive(Clone, Default)]
    struct Global {
        page: u32,
        min: i32,
        max: i32,
        size: usize,
        count: usize,
        id: u8,
    }
    let mut l = Layout::default();
    let (mut g, mut stack) = (Global::default(), Vec::new());
    let (mut usages, mut range): (Vec<u32>, (u32, u32)) = (Vec::new(), (0, 0));
    let mut bits: BTreeMap<u8, usize> = BTreeMap::new();
    let mut at = 0;
    while at < d.len() {
        let h = d[at];
        let n = [0, 1, 2, 4][(h & 3) as usize];
        let Some(raw) = d.get(at + 1..at + 1 + n) else { break };
        let u = raw.iter().rev().fold(0u32, |a, b| a << 8 | *b as u32);
        let s = if n == 0 { 0 } else { (u << (32 - 8 * n)) as i32 >> (32 - 8 * n) };
        at += 1 + n;
        let paged = |u: u32, page: u32| if n == 4 { u } else { page << 16 | u };
        match h & 0xFC {
            0x04 => g.page = u,
            0x14 => g.min = s,
            0x24 => g.max = s,
            0x74 => g.size = u.min(32) as usize,
            0x94 => g.count = u.min(1024) as usize,
            0x84 => (g.id, l.ids) = (u as u8, true),
            0xA4 => stack.push(g.clone()),
            0xB4 => g = stack.pop().unwrap_or_default(),
            0x08 => usages.push(paged(u, g.page)),
            0x18 => range.0 = paged(u, g.page),
            0x28 => range.1 = paged(u, g.page),
            0x80 => {
                let start = bits.entry(g.id).or_insert(0);
                for i in 0..g.count {
                    let f = Field {
                        report: g.id,
                        bit: *start + i * g.size,
                        size: g.size,
                        relative: u & 4 != 0,
                        min: g.min,
                        max: g.max,
                    };
                    let (constant, variable) = (u & 1 != 0, u & 2 != 0);
                    let usage = match usages.get(i).or(usages.last()) {
                        Some(x) => *x,
                        None => (range.0 + i as u32).min(range.1.max(range.0)),
                    };
                    match (usage >> 16, usage & 0xFFFF) {
                        _ if constant => {}
                        (1, 0x30) if variable => l.x = l.x.take().or(Some(f)),
                        (1, 0x31) if variable => l.y = l.y.take().or(Some(f)),
                        (1, 0x38) if variable => l.wheel = l.wheel.take().or(Some(f)),
                        (9, b @ 1..=3) if variable && l.buttons.len() + 1 == b as usize => l.buttons.push(f),
                        (7, k) if variable => l.modifiers.push((k as u8, f)),
                        (7, _) => l.keys.push(f),
                        _ => {}
                    }
                }
                *start += g.count * g.size;
            }
            _ => {}
        }
        if h >> 2 & 3 == 0 {
            (usages, range) = (Vec::new(), (0, 0)); // main items end local state
        }
    }
    l
}

impl Field {
    fn get(&self, ids: bool, data: &[u8]) -> Option<i32> {
        if ids && data.first() != Some(&self.report) {
            return None;
        }
        let bit = self.bit + if ids { 8 } else { 0 };
        let mut v = 0u32;
        for i in 0..self.size {
            let b = data.get((bit + i) / 8)? >> ((bit + i) % 8) & 1;
            v |= (b as u32) << i;
        }
        let sh = 32 - self.size.clamp(1, 32) as u32;
        Some(if self.min < 0 { (v << sh) as i32 >> sh } else { v as i32 })
    }
}

/// Compare a report with the previous state and describe what changed.
fn decode(l: &Layout, data: &[u8], held: &mut Vec<u8>, buttons: &mut u8) -> Vec<Event> {
    let mut ev = Vec::new();
    let get = |f: &Field| f.get(l.ids, data);
    if let (Some(fx), Some(fy)) = (&l.x, &l.y)
        && let (Some(x), Some(y)) = (get(fx), get(fy))
    {
        if fx.relative {
            if (x, y) != (0, 0) {
                ev.push(Event::Move { dx: x, dy: y });
            }
        } else {
            let scale = |v: i32, f: &Field| ((v - f.min) as i64 * 32767 / (f.max - f.min).max(1) as i64) as u16;
            ev.push(Event::Abs { x: scale(x, fx), y: scale(y, fy) });
        }
        let now = l.buttons.iter().enumerate().fold(0, |a, (i, f)| a | (get(f).unwrap_or(0) as u8 & 1) << i);
        if now != *buttons {
            *buttons = now;
            ev.push(Event::Buttons(now));
        }
        if let Some(w) = l.wheel.as_ref().and_then(get).filter(|w| *w != 0) {
            ev.push(Event::Wheel(-w));
        }
    }
    if !l.keys.is_empty() {
        let mut now = vec![];
        let codes: Vec<i32> = l.keys.iter().filter_map(get).collect();
        if codes.is_empty() || codes.contains(&1) {
            return ev; // another report id, or too many keys at once
        }
        now.extend(l.modifiers.iter().filter(|(_, f)| get(f) == Some(1)).map(|(k, _)| *k));
        now.extend(codes.iter().filter(|c| **c > 3).map(|c| *c as u8));
        ev.extend(held.iter().filter(|k| !now.contains(k)).map(|&code| Event::Key { code, down: false }));
        ev.extend(now.iter().filter(|k| !held.contains(k)).map(|&code| Event::Key { code, down: true }));
        *held = now;
    }
    ev
}
