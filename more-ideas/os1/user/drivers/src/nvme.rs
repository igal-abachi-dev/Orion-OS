//! NVM Express SSDs: the storage in practically every current laptop.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use drivers::{BlockDevice, Device, Dma, ascii, read_vec, serve, wait_until};
use ostd::{Error, Notif, Result, println, time};
use proto::blk;

ostd::entry!(main);

const DEPTH: u32 = 32;
// Offsets in the DMA area, one page each.
const PRP_LIST: usize = 0x4000;
const IDENT: usize = 0x5000;

/// A submission/completion queue pair used for one command at a time.
#[derive(Clone, Copy)]
struct Pair {
    id: usize,
    sq: usize,
    cq: usize,
    tail: u32,
    head: u32,
    phase: u16,
}

struct Nvme {
    hw: Device,
    irq: Notif,
    d: Dma,
    stride: usize,
    admin: Pair,
    io: Pair,
    cid: u16,
    max: u32,
}

struct Namespace {
    ctl: alloc::rc::Rc<core::cell::RefCell<Nvme>>,
    id: u32,
    info: blk::Info,
}

impl Nvme {
    fn start(hw: Device) -> Result<Nvme> {
        let cap = hw.regs.r64(0);
        let limit = (cap >> 24 & 0xFF).max(1) * 500;
        let r = &hw.regs;
        r.w32(0x14, r.r32(0x14) & !1);
        if !wait_until(limit, || r.r32(0x1C) & 1 == 0) {
            return Err(Error::TimedOut);
        }
        let d = Dma::new(&hw.dma, 0x6000);
        r.w32(0x24, (DEPTH - 1) << 16 | (DEPTH - 1));
        r.w64(0x28, d.pa);
        r.w64(0x30, d.pa + 0x1000);
        r.w32(0x14, 4 << 20 | 6 << 16 | 1); // 16-byte completions, 64-byte commands, 4 KiB pages
        if !wait_until(limit, || r.r32(0x1C) & 3 != 0) || r.r32(0x1C) & 2 != 0 {
            return Err(Error::Io);
        }
        let irq = Notif::new()?;
        hw.irq.bind(&irq, 1)?;
        let pair = |id, sq, cq| Pair { id, sq, cq, tail: 0, head: 0, phase: 1 };
        let stride = 4 << (cap >> 32 & 0xF);
        let mut n = Nvme { hw, irq, d, stride, admin: pair(0, 0, 0x1000), io: pair(1, 0x2000, 0x3000), cid: 0, max: 256 };
        n.identify(0, 1)?;
        let mdts = n.d.m.r8(IDENT + 77);
        if mdts != 0 {
            n.max = n.max.min(8 << mdts.min(8));
        }
        let pa = n.d.pa;
        n.admin([0x09, 0, 0, 7, 0, 0])?; // one I/O queue pair
        n.admin([0x05, 0, pa + 0x3000, ((DEPTH - 1) << 16 | 1) as u64, 3, 0])?;
        n.admin([0x01, 0, pa + 0x2000, ((DEPTH - 1) << 16 | 1) as u64, 1 << 16 | 1, 0])?;
        Ok(n)
    }

    /// `c` = opcode, namespace, PRP1, CDW10, CDW11, CDW12.
    fn admin(&mut self, c: [u64; 6]) -> Result<()> {
        let mut q = self.admin;
        let r = self.run(&mut q, c, 0);
        self.admin = q;
        r
    }
    fn identify(&mut self, ns: u32, what: u64) -> Result<()> {
        self.admin([0x06, ns as u64, self.d.pa + IDENT as u64, what, 0, 0])
    }

    fn run(&mut self, q: &mut Pair, c: [u64; 6], prp2: u64) -> Result<()> {
        let m = &self.d.m;
        let at = q.sq + q.tail as usize * 64;
        self.cid = self.cid.wrapping_add(1);
        m.zero(at, 64);
        m.w32(at, c[0] as u32 | (self.cid as u32) << 16);
        m.w32(at + 4, c[1] as u32);
        m.w64(at + 24, c[2]);
        m.w64(at + 32, prp2);
        m.w64(at + 40, c[3]); // CDW10 and CDW11 for I/O (a 64-bit LBA)
        if q.id == 0 {
            m.w32(at + 44, c[4] as u32);
        }
        m.w32(at + 48, c[5] as u32);
        q.tail = (q.tail + 1) % DEPTH;
        self.hw.regs.w32(0x1000 + 2 * q.id * self.stride, q.tail);

        let end = time::after(10 * time::SEC);
        let ce = q.cq + q.head as usize * 16;
        while m.r16(ce + 14) & 1 != q.phase {
            if time::now() > end {
                println!("command {:#x} timed out", c[0]);
                return Err(Error::TimedOut);
            }
            // An interrupt normally wakes us; the timeout covers a lost one.
            let _ = self.irq.wait(time::after(5 * time::MS));
        }
        let status = m.r16(ce + 14) >> 1;
        q.head = (q.head + 1) % DEPTH;
        if q.head == 0 {
            q.phase ^= 1;
        }
        self.hw.regs.w32(0x1000 + (2 * q.id + 1) * self.stride, q.head);
        if status & 0x7FF != 0 {
            println!("command {:#x} failed with status {status:#x}", c[0]);
            return Err(Error::Io);
        }
        Ok(())
    }
}

impl BlockDevice for Namespace {
    fn info(&self) -> blk::Info {
        self.info.clone()
    }
    fn max_sectors(&self) -> u32 {
        self.ctl.borrow().max
    }
    fn transfer(&mut self, write: bool, lba: u64, sectors: u32, pages: &[u64], offset: usize) -> Result<()> {
        let mut c = self.ctl.borrow_mut();
        let n = (offset + sectors as usize * 512).div_ceil(4096);
        let prp2 = match n {
            1 => 0,
            2 => pages[1],
            _ => {
                pages[1..n].iter().enumerate().for_each(|(i, p)| c.d.m.w64(PRP_LIST + i * 8, *p));
                c.d.pa + PRP_LIST as u64
            }
        };
        let mut q = c.io;
        let cmd = [1 + !write as u64, self.id as u64, pages[0] + offset as u64, lba, 0, sectors as u64 - 1];
        let r = c.run(&mut q, cmd, prp2);
        c.io = q;
        r
    }
    fn flush(&mut self) -> Result<()> {
        let mut c = self.ctl.borrow_mut();
        let mut q = c.io;
        let r = c.run(&mut q, [0, self.id as u64, 0, 0, 0, 0], 0);
        c.io = q;
        r
    }
}

fn main() {
    let (hw, svc) = Device::take();
    let unit = svc.unit();
    let mut n = match Nvme::start(hw) {
        Ok(n) => n,
        Err(e) => return println!("controller did not start: {e:?}"),
    };
    n.identify(0, 1).expect("identify");
    let model = ascii(&read_vec(&n.d.m, IDENT + 24, 40));
    n.identify(0, 2).expect("namespace list");
    let ids: Vec<u32> = (0..8).map(|i| n.d.m.r32(IDENT + i * 4)).take_while(|i| *i != 0).collect();
    let mut found = Vec::new();
    for id in ids {
        if n.identify(id, 0).is_err() {
            continue;
        }
        let size = n.d.m.r64(IDENT);
        let fmt = (n.d.m.r8(IDENT + 26) & 15) as usize;
        let shift = n.d.m.r8(IDENT + 128 + fmt * 4 + 2);
        if shift != 9 {
            println!("namespace {id} uses {}-byte sectors, which is not supported yet", 1u32 << shift.min(31));
            continue;
        }
        found.push((id, size));
    }
    let ctl = alloc::rc::Rc::new(core::cell::RefCell::new(n));
    let devs: Vec<(String, Namespace)> = found
        .into_iter()
        .map(|(id, sectors)| {
            let name = if id == 1 { format!("block/nvme{unit}") } else { format!("block/nvme{unit}n{id}") };
            (name, Namespace { ctl: ctl.clone(), id, info: blk::Info { sectors, model: model.clone() } })
        })
        .collect();
    serve(devs, &svc)
}
