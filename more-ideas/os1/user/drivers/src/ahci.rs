//! SATA disks behind an AHCI controller.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, rc::Rc, string::String, vec::Vec};
use drivers::{BlockDevice, Device, Dma, ascii, read_vec, serve, wait_until};
use ostd::{Error, Notif, Result, println, time};
use proto::blk;

ostd::entry!(main);

// Per-port DMA layout: command list, received FIS, command table, bounce page.
const LIST: usize = 0;
const FIS: usize = 0x400;
const TABLE: usize = 0x1000;
const IDENT: usize = 0x3000;
const PORT_DMA: usize = 0x4000;
/// Sectors per command: 128 KiB, at most 33 scatter entries.
const MAX: u32 = 256;

// Port registers.
const P_CLB: usize = 0x00;
const P_FB: usize = 0x08;
const P_IS: usize = 0x10;
const P_IE: usize = 0x14;
const P_CMD: usize = 0x18;
const P_TFD: usize = 0x20;
const P_SIG: usize = 0x24;
const P_SSTS: usize = 0x28;
const P_SERR: usize = 0x30;
const P_CI: usize = 0x38;

struct Shared {
    hw: Device,
    irq: Notif,
}

struct Port {
    s: Rc<Shared>,
    base: usize,
    d: Dma,
    info: blk::Info,
}

impl Port {
    fn r(&self, o: usize) -> u32 {
        self.s.hw.regs.r32(self.base + o)
    }
    fn w(&self, o: usize, v: u32) {
        self.s.hw.regs.w32(self.base + o, v)
    }

    /// Stop the command engine so its memory can be changed.
    fn stop(&self) -> bool {
        self.w(P_CMD, self.r(P_CMD) & !1);
        let a = wait_until(500, || self.r(P_CMD) & 1 << 15 == 0);
        self.w(P_CMD, self.r(P_CMD) & !(1 << 4));
        a && wait_until(500, || self.r(P_CMD) & 1 << 14 == 0)
    }
    fn start(&self) {
        wait_until(500, || self.r(P_CMD) & 1 << 15 == 0);
        self.w(P_CMD, self.r(P_CMD) | 1 << 4);
        self.w(P_CMD, self.r(P_CMD) | 1);
    }

    fn open(s: &Rc<Shared>, n: usize) -> Option<Port> {
        let d = Dma::new(&s.hw.dma, PORT_DMA);
        let mut p = Port { s: s.clone(), base: 0x100 + n * 0x80, d, info: blk::Info { sectors: 0, model: String::new() } };
        if !p.stop() {
            println!("port {n} does not stop");
            return None;
        }
        // Spin up and power on, for firmware that left the port asleep.
        p.w(P_CMD, p.r(P_CMD) | 1 << 1 | 1 << 2);
        if !wait_until(200, || p.r(P_SSTS) & 0xF == 3) {
            return None; // nothing plugged in
        }
        p.w(P_CLB, p.d.pa as u32);
        p.w(P_CLB + 4, (p.d.pa >> 32) as u32);
        p.w(P_FB, (p.d.pa + FIS as u64) as u32);
        p.w(P_FB + 4, ((p.d.pa + FIS as u64) >> 32) as u32);
        p.w(P_SERR, !0);
        p.w(P_IS, !0);
        p.start();
        wait_until(5000, || p.r(P_TFD) & 0x88 == 0);
        if p.r(P_SIG) != 0x0000_0101 {
            println!("port {n}: not a disk (signature {:#x})", p.r(P_SIG));
            return None;
        }
        p.w(P_IE, 0x7DC0_007F);
        if let Err(e) = p.command(0xEC, 0, 0, &[(p.d.pa + IDENT as u64, 512)], false) {
            println!("port {n}: identify failed: {e:?}");
            return None;
        }
        let id = read_vec(&p.d.m, IDENT, 512);
        let w = |i: usize| u16::from_le_bytes([id[i * 2], id[i * 2 + 1]]);
        if w(83) & 1 << 10 == 0 {
            println!("port {n}: no 48-bit addressing");
            return None;
        }
        if w(106) & 0xD000 == 0x5000 {
            println!("port {n}: 4096-byte logical sectors are not supported yet");
            return None;
        }
        let sectors = (0..4).fold(0u64, |a, i| a | (w(100 + i) as u64) << (16 * i));
        // Model name: characters are swapped within each word.
        let name: Vec<u8> = id[54..94].chunks_exact(2).flat_map(|c| [c[1], c[0]]).collect();
        p.info = blk::Info { sectors, model: ascii(&name) };
        Some(p)
    }

    /// Run one ATA command in slot 0. `parts` are (physical address, bytes).
    fn command(&mut self, op: u8, lba: u64, sectors: u32, parts: &[(u64, usize)], write: bool) -> Result<()> {
        let m = &self.d.m;
        m.zero(TABLE, 0x80);
        // Register FIS, host to device.
        let l = lba.to_le_bytes();
        let fis = [0x27, 0x80, op, 0, l[0], l[1], l[2], 0x40, l[3], l[4], l[5], 0, sectors as u8, (sectors >> 8) as u8, 0, 0];
        m.write(TABLE, &fis);
        for (i, (pa, n)) in parts.iter().enumerate() {
            let e = TABLE + 0x80 + i * 16;
            m.w64(e, *pa);
            m.w32(e + 8, 0);
            m.w32(e + 12, *n as u32 - 1);
        }
        m.w32(LIST, 5 | (write as u32) << 6 | (parts.len() as u32) << 16);
        m.w32(LIST + 4, 0);
        m.w64(LIST + 8, self.d.pa + TABLE as u64);
        self.w(P_IS, !0);
        self.w(P_CI, 1);

        let end = time::after(30 * time::SEC); // a sleeping disk must spin up
        loop {
            let failed = self.r(P_IS) & 0x7800_0000 != 0 || self.r(P_TFD) & 1 != 0;
            if !failed && self.r(P_CI) & 1 == 0 {
                return Ok(());
            }
            if failed || time::now() > end {
                println!("ATA command {op:#x} failed: status {:#x}, interrupts {:#x}", self.r(P_TFD), self.r(P_IS));
                self.stop();
                self.w(P_SERR, !0);
                self.w(P_IS, !0);
                self.start();
                return Err(if failed { Error::Io } else { Error::TimedOut });
            }
            let _ = self.s.irq.wait(time::after(5 * time::MS));
            // Acknowledge at the controller so that the next event interrupts.
            self.s.hw.regs.w32(8, self.s.hw.regs.r32(8));
        }
    }
}

impl BlockDevice for Port {
    fn info(&self) -> blk::Info {
        self.info.clone()
    }
    fn max_sectors(&self) -> u32 {
        MAX
    }
    fn transfer(&mut self, write: bool, lba: u64, sectors: u32, pages: &[u64], offset: usize) -> Result<()> {
        let (mut left, mut off, mut parts) = (sectors as usize * 512, offset, Vec::new());
        for p in pages {
            if left == 0 {
                break;
            }
            let n = left.min(4096 - off);
            parts.push((p + off as u64, n));
            (left, off) = (left - n, 0);
        }
        self.command(if write { 0x35 } else { 0x25 }, lba, sectors, &parts, write)
    }
    fn flush(&mut self) -> Result<()> {
        self.command(0xEA, 0, 0, &[], false)
    }
}

fn main() {
    let (hw, svc) = Device::take();
    let r = &hw.regs;
    // Ask the firmware to let go of the controller, if it knows how.
    if r.r32(0x24) & 1 != 0 {
        r.w32(0x28, r.r32(0x28) | 2);
        wait_until(2000, || r.r32(0x28) & 1 == 0);
    }
    r.w32(4, r.r32(4) | 1 << 31); // AHCI mode
    let irq = Notif::new().expect("notification");
    hw.irq.bind(&irq, 1).expect("irq");
    let ports = r.r32(0x0C);
    r.w32(8, !0);
    r.w32(4, r.r32(4) | 1 << 1);
    let s = Rc::new(Shared { hw, irq });
    let unit = svc.unit();
    let devs: Vec<(String, Port)> = (0..32)
        .filter(|n| ports >> n & 1 != 0)
        .filter_map(|n| Port::open(&s, n).map(|p| (format!("block/sata{unit}p{n}"), p)))
        .collect();
    serve(devs, &svc)
}
