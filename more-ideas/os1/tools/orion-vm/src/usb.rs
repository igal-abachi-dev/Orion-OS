//! A simulated xHCI controller with one full-speed composite device (keyboard
//! plus absolute pointer) on port 2. It is picky on purpose: contexts, rings
//! and cycle bits that a real controller would reject are reported and fail.
use crate::vm::Machine;
use std::collections::VecDeque;
use std::sync::Arc;

pub const BAR_SIZE: u64 = 0x1_0000;
const OP: u64 = 0x20;
const RT: u64 = 0x2000;
const DB: u64 = 0x1000;
const XECP: u64 = 0x500;
const PORTS: usize = 4;
const CTX: u64 = 64;

const KEYBOARD: &[u8] = &[
    0x05, 1, 0x09, 6, 0xA1, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x95, 1,
    0x75, 8, 0x81, 1, 0x95, 6, 0x75, 8, 0x15, 0, 0x25, 0x65, 0x05, 7, 0x19, 0, 0x29, 0x65, 0x81, 0, 0xC0,
];
const TABLET: &[u8] = &[
    0x05, 1, 0x09, 2, 0xA1, 1, 0x09, 1, 0xA1, 0, 0x05, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x95, 3, 0x75, 1, 0x81, 2,
    0x95, 1, 0x75, 5, 0x81, 1, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 2, 0x81,
    2, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x81, 6, 0xC0, 0xC0,
];
const DEVICE: &[u8] = &[18, 1, 0, 2, 0, 0, 0, 8, 0x4F, 0x52, 1, 0, 0, 1, 0, 0, 0, 1];

fn config() -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, 2, 1, 0, 0xA0, 50];
    for (i, (proto, rep)) in [(1u8, KEYBOARD), (0, TABLET)].iter().enumerate() {
        c.extend([9, 4, i as u8, 0, 1, 3, (*proto != 0) as u8, *proto, 0]);
        c.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, rep.len() as u8, 0]);
        c.extend([7, 5, 0x81 + i as u8, 3, 8, 0, 10]);
    }
    let n = c.len() as u16;
    c[2..4].copy_from_slice(&n.to_le_bytes());
    c
}

#[derive(Clone, Copy, Default)]
struct RingPtr {
    at: u64,
    cycle: u32,
}

pub struct Usb {
    m: Arc<Machine>,
    cmd: u32,
    sts: u32,
    crcr: RingPtr,
    crcr_reg: u64,
    dcbaa: u64,
    slots_on: u32,
    portsc: [u32; PORTS],
    legsup: u32,
    iman: u32,
    erst: u64,
    evt: (u64, u64, u32), // index, size, cycle
    /// Endpoint rings of slot 1, by device context index.
    eps: [Option<RingPtr>; 32],
    slot_used: bool,
    configured: bool,
    queue: [VecDeque<Vec<u8>>; 2],
    keys: Vec<u8>,
    pos: (i32, i32),
    ext: bool,
    pub irq: bool,
}

impl Usb {
    pub fn new(m: Arc<Machine>) -> Usb {
        Usb {
            m,
            cmd: 0,
            sts: 1,
            crcr: RingPtr::default(),
            crcr_reg: 0,
            dcbaa: 0,
            slots_on: 0,
            portsc: [0x2A0, 0x2A0 | 1 << 17 | 1 | 1 << 10, 0x2A0, 0x2A0],
            legsup: 1 | 1 << 16, // owned by the firmware until asked for
            iman: 0,
            erst: 0,
            evt: (0, 0, 1),
            eps: [None; 32],
            slot_used: false,
            configured: false,
            queue: Default::default(),
            keys: vec![],
            pos: (0, 0),
            ext: false,
            irq: false,
        }
    }

    fn complain(&self, what: &str) {
        println!("[vm] xHCI: driver error: {what}");
    }

    pub fn read(&self, off: u64, n: usize) -> u64 {
        if n == 8 {
            return self.read(off, 4) | self.read(off + 4, 4) << 32;
        }
        let v = match off {
            0 => 0x0100_0000 | OP as u32,
            4 => (PORTS as u32) << 24 | 1 << 8 | 8,
            8 => 2 << 27, // wants two scratch pages
            0x10 => ((XECP / 4) as u32) << 16 | 1 << 2 | 1,
            0x14 => DB as u32,
            0x18 => RT as u32,
            OP => self.cmd,
            0x24 => self.sts,
            0x28 => 1,
            0x58 => self.slots_on,
            XECP => self.legsup,
            o if o >= OP + 0x400 && o < OP + 0x400 + 16 * PORTS as u64 && o % 16 == 0 => self.portsc[(o - OP - 0x400) as usize / 16],
            o if o == RT + 0x20 => self.iman,
            _ => 0,
        };
        v as u64
    }

    pub fn write(&mut self, off: u64, n: usize, v: u64) {
        if n == 8 {
            self.write(off, 4, v & 0xFFFF_FFFF);
            return self.write(off + 4, 4, v >> 32);
        }
        let w = v as u32;
        let half = |old: u64, hi: bool| if hi { old & 0xFFFF_FFFF | v << 32 } else { old >> 32 << 32 | v };
        match off {
            OP => {
                if self.legsup >> 24 & 1 == 0 {
                    self.complain("controller touched before the firmware handed it over");
                }
                if w & 2 != 0 {
                    (self.cmd, self.sts, self.evt) = (0, 1, (0, 0, 1));
                } else {
                    self.cmd = w;
                    self.sts = self.sts & !1 | (w & 1 == 0) as u32;
                }
            }
            0x24 => self.sts &= !(w & 0x41C),
            0x38 | 0x3C => {
                self.crcr_reg = half(self.crcr_reg, off == 0x3C);
                self.crcr = RingPtr { at: self.crcr_reg & !0x3F, cycle: self.crcr_reg as u32 & 1 };
            }
            0x50 | 0x54 => self.dcbaa = half(self.dcbaa, off == 0x54),
            0x58 => self.slots_on = w & 0xFF,
            XECP => {
                self.legsup = w & (1 << 24) | 1 | if w & 1 << 24 != 0 { 0 } else { self.legsup & 1 << 16 };
            }
            o if o >= OP + 0x400 && o < OP + 0x400 + 16 * PORTS as u64 && o % 16 == 0 => {
                let p = &mut self.portsc[(o - OP - 0x400) as usize / 16];
                *p &= !(w & 0x00FE_0000);
                if w & 2 != 0 {
                    *p &= !2; // writing one to "enabled" disables the port
                }
                if w & 1 << 4 != 0 && *p & 1 != 0 {
                    *p = *p & !0x1E0 | 2 | 1 << 21; // reset done: enabled, U0
                }
            }
            o if o == RT + 0x20 => self.iman = self.iman & !(w & 1) | w & 2,
            o if o == RT + 0x28 => self.evt.1 = 0,
            o if o == RT + 0x30 || o == RT + 0x34 => {
                self.erst = half(self.erst, o == RT + 0x34);
                if o == RT + 0x34 {
                    self.evt = (0, self.m.r64(self.erst + 8) & 0xFFFF, 1);
                }
            }
            o if o == DB => self.commands(),
            o if o == DB + 4 => self.ring(w & 0xFF),
            _ => {}
        }
    }

    fn event(&mut self, param: u64, status: u32, control: u32) {
        if self.evt.1 == 0 {
            return self.complain("event ring used before it was set up");
        }
        let at = self.m.r64(self.erst) + self.evt.0 * 16;
        self.m.w64(at, param);
        self.m.w32(at + 8, status);
        self.m.w32(at + 12, control | self.evt.2);
        self.evt.0 += 1;
        if self.evt.0 == self.evt.1 {
            self.evt = (0, self.evt.1, self.evt.2 ^ 1);
        }
        self.sts |= 8;
        self.iman |= 1;
        self.irq |= self.cmd & 4 != 0 && self.iman & 2 != 0;
    }

    /// Next request on a ring, following links.
    fn next(&self, r: &mut RingPtr) -> Option<(u64, u64, u32, u32)> {
        loop {
            let x = self.m.r64(r.at + 8);
            let (status, control) = (x as u32, (x >> 32) as u32);
            if control & 1 != r.cycle {
                return None;
            }
            let (at, param) = (r.at, self.m.r64(r.at));
            if control >> 10 & 63 == 6 {
                r.at = param & !15;
                r.cycle ^= control >> 1 & 1;
                continue;
            }
            r.at += 16;
            return Some((at, param, status, control));
        }
    }

    fn commands(&mut self) {
        let mut r = self.crcr;
        while let Some((at, param, _, control)) = self.next(&mut r) {
            let (kind, slot) = (control >> 10 & 63, control >> 24);
            let code = match kind {
                9 if !self.slot_used => {
                    self.slot_used = true;
                    1
                }
                9 => 9,
                10 => {
                    (self.slot_used, self.eps) = (false, [None; 32]);
                    1
                }
                11..=13 if slot == 1 && self.slot_used => self.context(kind, param),
                _ => 5,
            };
            if code != 1 {
                self.complain(&format!("command {kind} failed with code {code}"));
            }
            self.event(at, code << 24, 33 << 10 | 1 << 24);
        }
        self.crcr = r;
    }

    fn context(&mut self, kind: u32, input: u64) -> u32 {
        let d = |o: u64| self.m.r64(input + (o & !7)).wrapping_shr(if o & 4 != 0 { 32 } else { 0 }) as u32;
        let add = d(4);
        let out = self.m.r64(self.dcbaa + 8);
        if out == 0 || out & 63 != 0 {
            return 17;
        }
        let ep = |dci: u64| {
            let o = (dci + 1) * CTX;
            (d(o + 4), self.m.r64(input + o + 8))
        };
        let (port, speed) = ((d(CTX + 4) >> 16 & 0xFF) as usize, d(CTX) >> 20 & 15);
        match kind {
            11 => {
                let (e, deq) = ep(1);
                let enabled = self.portsc.get(port.wrapping_sub(1)).is_some_and(|p| p & 3 == 3 && p >> 10 & 15 == speed);
                if add != 3 || !enabled || e >> 3 & 7 != 4 || d(CTX) >> 27 == 0 {
                    return 17;
                }
                self.eps[1] = Some(RingPtr { at: deq & !15, cycle: deq as u32 & 1 });
            }
            12 => {
                if add & 1 == 0 || d(CTX) >> 27 != 31 - add.leading_zeros() {
                    return 17;
                }
                for dci in (2..32).filter(|i| add >> i & 1 != 0) {
                    let (e, deq) = ep(dci);
                    let interval = d((dci + 1) * CTX) >> 16 & 0xFF;
                    if e >> 3 & 7 != 7 || e >> 16 != 8 || !(3..=10).contains(&interval) {
                        return 17;
                    }
                    self.eps[dci as usize] = Some(RingPtr { at: deq & !15, cycle: deq as u32 & 1 });
                }
            }
            _ if ep(1).0 >> 16 != 8 => return 17,
            _ => {}
        }
        for i in 0..4 {
            let v = self.m.r64(input + CTX + i * 8);
            self.m.w64(out + i * 8, v);
        }
        1
    }

    fn ring(&mut self, dci: u32) {
        match dci {
            1 => self.control(),
            3 | 5 => self.deliver(),
            _ => self.complain("doorbell for an endpoint that does not exist"),
        }
    }

    fn control(&mut self) {
        let Some(mut r) = self.eps[1] else { return self.complain("control transfer before addressing") };
        while let Some((_, setup, _, c)) = self.next(&mut r) {
            if c >> 10 & 63 != 2 || c >> 6 & 1 == 0 {
                return self.complain("control transfer does not start with a setup stage");
            }
            let (req, what, value, len) = (setup as u8, setup >> 8 & 0xFF, setup >> 16 & 0xFFFF, (setup >> 48) as usize);
            let index = setup >> 32 & 0xFFFF;
            let data: Vec<u8> = match (req, what, value >> 8) {
                (0x80, 6, 1) => DEVICE.to_vec(),
                (0x80, 6, 2) => config(),
                (0x81, 6, 0x22) => if index == 0 { KEYBOARD } else { TABLET }.to_vec(),
                (0, 9, _) => {
                    self.configured = value == 1;
                    vec![]
                }
                (0x21, 10, _) => vec![],
                _ => {
                    self.complain(&format!("unknown request {req:#x} {what}"));
                    vec![]
                }
            };
            let Some(mut t) = self.next(&mut r) else { break };
            if t.3 >> 10 & 63 == 3 {
                let n = data.len().min(len).min(t.2 as usize & 0x1_FFFF);
                self.m.write(t.1, &data[..n]);
                let Some(s) = self.next(&mut r) else { break };
                t = s;
            }
            if t.3 >> 10 & 63 != 4 {
                return self.complain("control transfer without a status stage");
            }
            self.event(t.0, 1 << 24, 32 << 10 | 1 << 24 | 1 << 16);
        }
        self.eps[1] = Some(r);
    }

    /// Hand queued reports to whichever endpoint has a request waiting.
    fn deliver(&mut self) {
        for (i, dci) in [3usize, 5].into_iter().enumerate() {
            while !self.queue[i].is_empty() && self.configured {
                let Some(mut r) = self.eps[dci] else { break };
                let Some((at, buf, status, _)) = self.next(&mut r) else { break };
                self.eps[dci] = Some(r);
                let d = self.queue[i].pop_front().unwrap_or_default();
                self.m.write(buf, &d);
                let left = (status & 0x1_FFFF).saturating_sub(d.len() as u32);
                let code = if left > 0 { 13 } else { 1 };
                self.event(at, code << 24 | left, 32 << 10 | 1 << 24 | (dci as u32) << 16);
            }
        }
    }

    // ----- the user's side ------------------------------------------------------

    pub fn idle(&self) -> bool {
        self.queue.iter().all(|q| q.is_empty())
    }
    pub fn key(&mut self, codes: &[u8]) {
        for &c in codes {
            if c == 0xE0 {
                self.ext = true;
                continue;
            }
            let Some(u) = usage(c & 0x7F, std::mem::take(&mut self.ext)) else { continue };
            self.keys.retain(|k| *k != u);
            if c & 0x80 == 0 {
                self.keys.push(u);
            }
            let mut r = vec![0u8; 8];
            r[0] = self.keys.iter().filter(|k| **k >= 0xE0).fold(0, |a, k| a | 1 << (k - 0xE0));
            for (d, k) in r[2..].iter_mut().zip(self.keys.iter().filter(|k| **k < 0xE0)) {
                *d = *k;
            }
            self.queue[0].push_back(r);
        }
        self.deliver();
    }
    pub fn mouse(&mut self, b: u8, dx: i32, dy: i32, wheel: i8) {
        self.point(b, Some((self.pos.0 + dx, self.pos.1 + dy)), wheel);
    }
    /// Absolute position, as a tablet reports it.
    pub fn point(&mut self, b: u8, pos: Option<(i32, i32)>, wheel: i8) {
        let (w, h) = (self.m.width as i32, self.m.height as i32);
        let (x, y) = pos.unwrap_or(self.pos);
        self.pos = (x.clamp(0, w - 1), y.clamp(0, h - 1));
        // Round up so that the guest's division lands on the same pixel.
        let x = ((self.pos.0 * 32767 + w - 2) / (w - 1)) as u16;
        let y = ((self.pos.1 * 32767 + h - 2) / (h - 1)) as u16;
        let mut r = vec![b];
        r.extend(x.to_le_bytes());
        r.extend(y.to_le_bytes());
        r.push(wheel as u8);
        self.queue[1].push_back(r);
        self.deliver();
    }
}

/// Scan code set 1 to HID usage, for the keys scripts can press.
fn usage(c: u8, ext: bool) -> Option<u8> {
    let row = |base: u8, keys: &[u8]| keys.get(c.wrapping_sub(base) as usize).copied();
    if ext {
        let t = [(0x48, 0x52), (0x50, 0x51), (0x4B, 0x50), (0x4D, 0x4F), (0x47, 0x4A), (0x4F, 0x4D), (0x49, 0x4B), (0x51, 0x4E), (0x53, 0x4C), (0x5B, 0xE3)];
        return t.iter().find(|k| k.0 == c).map(|k| k.1);
    }
    match c {
        0x01 => Some(0x29),
        0x02..=0x0B => Some(0x1E + c - 2),
        0x0C..=0x0F => row(0x0C, &[0x2D, 0x2E, 0x2A, 0x2B]),
        0x10..=0x1C => row(0x10, &[0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30, 0x28]),
        0x1D..=0x29 => row(0x1D, &[0xE0, 0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x35]),
        0x2A..=0x35 => row(0x2A, &[0xE1, 0x31, 0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38]),
        0x38..=0x44 => row(0x38, &[0xE2, 0x2C, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43]),
        _ => None,
    }
}
