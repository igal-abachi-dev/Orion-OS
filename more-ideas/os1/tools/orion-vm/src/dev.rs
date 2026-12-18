//! Simulated hardware. Each device implements the subset of its data sheet
//! that a correct driver uses, and complains about the rest.
use crate::vm::{ECAM_BASE, IOAPIC, Machine};
use crate::{sata, usb};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::{Arc, mpsc::Sender};

const NVME_BAR: u64 = 0xD000_0000;
const NET_BAR: u64 = 0xD010_0000;
const USB_BAR: u64 = 0xD020_0000;
const SATA_BAR: u64 = 0xD030_0000;
pub const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x4F, 0x52, 0x01];

/// PCI configuration space with one 64-bit memory BAR and an MSI capability.
struct Pci {
    cfg: [u8; 256],
    size: u64,
    /// Offset of the BAR; AHCI controllers use the last one, 32 bits wide.
    at: usize,
}
impl Pci {
    fn new(vendor: u16, device: u16, class: u32, bar: u64, size: u64) -> Pci {
        let mut c = [0u8; 256];
        c[..2].copy_from_slice(&vendor.to_le_bytes());
        c[2..4].copy_from_slice(&device.to_le_bytes());
        c[6] = 0x10; // has capabilities
        c[8..12].copy_from_slice(&(class << 8 | 1).to_le_bytes());
        if size > 0 {
            c[16..24].copy_from_slice(&(bar | 4).to_le_bytes());
            c[0x34] = 0x50;
            c[0x50..0x54].copy_from_slice(&[5, 0, 0x80, 0]);
        }
        Pci { cfg: c, size, at: 16 }
    }
    fn move_bar(&mut self, n: usize) {
        let v = self.bar() as u32;
        self.cfg[16..24].fill(0);
        self.at = 16 + n * 4;
        self.cfg[self.at..self.at + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn write(&mut self, off: usize, n: usize, v: u64) {
        for (i, b) in v.to_le_bytes()[..n].iter().enumerate() {
            match off + i {
                4 | 5 | 0x52 | 0x54..=0x5D => self.cfg[off + i] = *b,
                _ => {}
            }
        }
        if self.at != 16 {
            if n == 4 && off == self.at {
                let v = v as u32 & !(self.size as u32 - 1);
                self.cfg[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }
            return;
        }
        if n == 4 && (off == 16 || off == 20) && self.size > 0 {
            let mask = !(self.size - 1);
            let old = u64::from_le_bytes(self.cfg[16..24].try_into().unwrap());
            let new = if off == 16 { old >> 32 << 32 | v & 0xFFFF_FFFF } else { old & 0xFFFF_FFFF | v << 32 };
            self.cfg[16..24].copy_from_slice(&(new & mask | 4).to_le_bytes());
        }
    }
    fn bar(&self) -> u64 {
        if self.at != 16 {
            return u32::from_le_bytes(self.cfg[self.at..self.at + 4].try_into().unwrap()) as u64 & !0xF;
        }
        u64::from_le_bytes(self.cfg[16..24].try_into().unwrap()) & !0xF
    }
    fn msi(&self) -> Option<u8> {
        // Bus mastering and the MSI enable bit must both be on.
        (self.cfg[0x52] & 1 != 0 && self.cfg[4] & 4 != 0).then_some(self.cfg[0x5C])
    }
}

#[derive(Default, Clone, Copy)]
struct Queue {
    base: u64,
    len: u32,
    head: u32,
    tail: u32,
    phase: bool,
    cq: u16,
}

struct Nvme {
    pci: Pci,
    regs: [u32; 16],
    sq: [Queue; 8],
    cq: [Queue; 8],
    disk: File,
    sectors: u64,
}

struct Net {
    pci: Pci,
    regs: Vec<u32>,
    out: Sender<Vec<u8>>,
}

#[derive(Default)]
struct Ps2 {
    q: VecDeque<(u8, bool)>,
    cmd: u8,
    expect: Option<u8>,
    kbd_arg: bool,
    aux_arg: bool,
    reporting: bool,
    rates: [u8; 3],
    wheel: bool,
}

pub struct Devices {
    m: Arc<Machine>,
    cf8: u32,
    host: Pci,
    nvme: Nvme,
    net: Net,
    /// Optional devices, see `--usb-input` and `--sata`.
    usb: Option<(Pci, usb::Usb)>,
    sata: Option<(Pci, sata::Sata)>,
    ps2: Ps2,
    ioapic_sel: u32,
    redir: [u64; 24],
    pub log: Vec<u8>,
    log_file: File,
    echo: bool,
    scratch: u8,
    /// Set while a script expects the guest to turn itself off.
    pub may_exit: bool,
    /// Bytes moved to and from the disk, for the test report.
    pub io: (u64, u64),
}

impl Devices {
    pub fn new(m: Arc<Machine>, disk: File, out: Sender<Vec<u8>>, log_file: File, echo: bool, usb: bool, sata: bool) -> Devices {
        let sectors = disk.metadata().unwrap().len() / 512;
        Devices {
            usb: usb.then(|| (Pci::new(0x1B36, 0x000D, 0x0C_0330, USB_BAR, usb::BAR_SIZE), usb::Usb::new(m.clone()))),
            sata: sata.then(|| {
                let mut p = Pci::new(0x8086, 0x2922, 0x01_0601, SATA_BAR, sata::BAR_SIZE);
                p.move_bar(5);
                (p, sata::Sata::new(m.clone(), disk.try_clone().expect("disk handle")))
            }),
            m,
            cf8: 0,
            host: Pci::new(0x8086, 0x29C0, 0x06_0000, 0, 0),
            nvme: Nvme {
                pci: Pci::new(0x8086, 0x5845, 0x01_0802, NVME_BAR, 0x4000),
                regs: [0; 16],
                sq: Default::default(),
                cq: Default::default(),
                disk,
                sectors,
            },
            net: Net { pci: Pci::new(0x8086, 0x10D3, 0x02_0000, NET_BAR, 0x2_0000), regs: vec![0; 0x2_0000 / 4], out },
            ps2: Ps2::default(),
            ioapic_sel: 0,
            redir: [1 << 16; 24],
            log: Vec::new(),
            log_file,
            echo,
            scratch: 0,
            may_exit: echo,
            io: (0, 0),
        }
    }

    // ----- ports ---------------------------------------------------------------

    pub fn port_out(&mut self, p: u16, n: u8, v: u32) {
        match p {
            0x3F8 => {
                let c = v as u8;
                self.log.push(c);
                let _ = self.log_file.write_all(&[c]);
                if self.echo {
                    let _ = std::io::stdout().write_all(&[c]);
                }
            }
            0x3FF => self.scratch = v as u8,
            0xCF8 if n == 4 => self.cf8 = v,
            0xCF9 => {
                if v & 4 != 0 {
                    self.finish("reset by the guest");
                }
            }
            0xCFC..=0xCFF => self.cfg_write((self.cf8 & 0xFF_FFFF) as u64, (self.cf8 & 0xFC) as usize + p as usize - 0xCFC, n as usize, v as u64),
            0x604 => {
                if v & 1 << 13 != 0 {
                    self.finish(if v >> 10 & 7 == 5 { "powered off" } else { "bad sleep type" });
                }
            }
            0x64 => self.ps2_command(v as u8),
            0x60 => self.ps2_data(v as u8),
            _ => {}
        }
    }
    fn finish(&mut self, why: &str) -> ! {
        let _ = self.nvme.disk.sync_all();
        let s = self.sata.as_ref().map_or((0, 0), |s| s.1.io);
        println!("[vm] {why}; disk read {} KiB, wrote {} KiB", (self.io.0 + s.0) >> 10, (self.io.1 + s.1) >> 10);
        if !self.may_exit {
            println!("[vm] the script did not expect that");
        }
        std::process::exit(if self.may_exit { 0 } else { 5 })
    }

    pub fn port_in(&mut self, p: u16, n: u8) -> u32 {
        match p {
            0x3FD => 0x60,
            0x3FF => self.scratch as u32,
            0xCF8 if n == 4 => self.cf8,
            0xCFC..=0xCFF => self.cfg_read((self.cf8 & 0xFF_FFFF) as u64, (self.cf8 & 0xFC) as usize + p as usize - 0xCFC, n as usize) as u32,
            0x604 => 1,
            0x64 => {
                let f = self.ps2.q.front();
                f.is_some() as u32 | (f.is_some_and(|f| f.1) as u32) << 5 | 0x14
            }
            0x60 => {
                let b = self.ps2.q.pop_front().map_or(0, |b| b.0);
                self.ps2_irq();
                b as u32
            }
            _ => u32::MAX >> (32 - 8 * n as u32),
        }
    }

    // ----- PCI configuration ------------------------------------------------------

    fn slot(&mut self, bdf: u64) -> Option<&mut Pci> {
        match bdf >> 8 & 0xFFFF {
            0x00 => Some(&mut self.host),
            0x08 if self.sata.is_none() => Some(&mut self.nvme.pci),
            0x10 => Some(&mut self.net.pci),
            0x18 => self.usb.as_mut().map(|u| &mut u.0),
            0x20 => self.sata.as_mut().map(|s| &mut s.0),
            _ => None,
        }
    }
    fn cfg_read(&mut self, bdf: u64, off: usize, n: usize) -> u64 {
        match self.slot(bdf) {
            Some(p) if off + n <= 256 => p.cfg[off..off + n].iter().rev().fold(0, |a, b| a << 8 | *b as u64),
            Some(_) => 0,
            None => u64::MAX >> (64 - 8 * n),
        }
    }
    fn cfg_write(&mut self, bdf: u64, off: usize, n: usize, v: u64) {
        if let Some(p) = self.slot(bdf)
            && off + n <= 256
        {
            p.write(off, n, v)
        }
    }

    // ----- memory-mapped registers ---------------------------------------------------

    pub fn mmio_read(&mut self, pa: u64, n: usize) -> u64 {
        let (nv, net) = (self.nvme.pci.bar(), self.net.pci.bar());
        if (ECAM_BASE..ECAM_BASE + (1 << 20)).contains(&pa) {
            let o = pa - ECAM_BASE;
            return self.cfg_read(o >> 12 << 8, (o & 0xFFF) as usize, n);
        }
        if (nv..nv + 0x4000).contains(&pa) {
            return self.nvme_read(pa - nv, n);
        }
        if (net..net + 0x2_0000).contains(&pa) {
            return self.net_read((pa - net) as usize) as u64;
        }
        if let Some((p, u)) = self.usb.as_ref().filter(|(p, _)| pa.wrapping_sub(p.bar()) < usb::BAR_SIZE) {
            return u.read(pa - p.bar(), n);
        }
        if let Some((p, d)) = self.sata.as_ref().filter(|(p, _)| pa.wrapping_sub(p.bar()) < sata::BAR_SIZE) {
            return d.read(pa - p.bar(), n);
        }
        match pa {
            x if x == IOAPIC => self.ioapic_sel as u64,
            x if x == IOAPIC + 0x10 => match self.ioapic_sel {
                1 => 23 << 16 | 0x20,
                s @ 0x10..0x40 => self.redir[(s as usize - 0x10) / 2] >> (32 * (s & 1)) & 0xFFFF_FFFF,
                _ => 0,
            },
            _ => {
                println!("[vm] read from unmapped address {pa:#x}");
                u64::MAX
            }
        }
    }

    pub fn mmio_write(&mut self, pa: u64, n: usize, v: u64) {
        let (nv, net) = (self.nvme.pci.bar(), self.net.pci.bar());
        if (ECAM_BASE..ECAM_BASE + (1 << 20)).contains(&pa) {
            let o = pa - ECAM_BASE;
            return self.cfg_write(o >> 12 << 8, (o & 0xFFF) as usize, n, v);
        }
        if (nv..nv + 0x4000).contains(&pa) {
            return self.nvme_write(pa - nv, n, v);
        }
        if (net..net + 0x2_0000).contains(&pa) {
            return self.net_write((pa - net) as usize, v as u32);
        }
        if let Some((p, u)) = self.usb.as_mut().filter(|(p, _)| pa.wrapping_sub(p.bar()) < usb::BAR_SIZE) {
            u.write(pa - p.bar(), n, v);
            return self.optional_irqs();
        }
        if let Some((p, d)) = self.sata.as_mut().filter(|(p, _)| pa.wrapping_sub(p.bar()) < sata::BAR_SIZE) {
            d.write(pa - p.bar(), n, v);
            return self.optional_irqs();
        }
        match pa {
            x if x == IOAPIC => self.ioapic_sel = v as u32,
            x if x == IOAPIC + 0x10 => {
                if let s @ 0x10..0x40 = self.ioapic_sel {
                    let e = &mut self.redir[(s as usize - 0x10) / 2];
                    let sh = 32 * (s & 1);
                    *e = *e & !(0xFFFF_FFFF << sh) | (v & 0xFFFF_FFFF) << sh;
                }
            }
            _ => println!("[vm] write to unmapped address {pa:#x}"),
        }
    }

    fn optional_irqs(&mut self) {
        if let Some((p, u)) = &mut self.usb
            && std::mem::take(&mut u.irq)
            && let Some(v) = p.msi()
        {
            self.m.interrupt(v);
        }
        if let Some((p, d)) = &mut self.sata
            && std::mem::take(&mut d.irq)
            && let Some(v) = p.msi()
        {
            self.m.interrupt(v);
        }
    }

    fn raise(&self, gsi: usize) {
        let e = self.redir[gsi];
        if e & 1 << 16 == 0 {
            self.m.interrupt(e as u8);
        }
    }

    // ----- NVMe -------------------------------------------------------------------------

    fn nvme_read(&mut self, off: u64, n: usize) -> u64 {
        let cap: u64 = 1 << 37 | 20 << 24 | 1 << 16 | 63; // NVM command set, 64-entry queues
        let r = &self.nvme.regs;
        let lo = |o: u64| match o {
            0 => cap as u32,
            4 => (cap >> 32) as u32,
            8 => 0x0001_0400,
            0x0C..0x40 => r[o as usize / 4],
            _ => 0,
        };
        if n == 8 { lo(off) as u64 | (lo(off + 4) as u64) << 32 } else { lo(off) as u64 }
    }

    fn nvme_write(&mut self, off: u64, n: usize, v: u64) {
        if n == 8 {
            self.nvme_write(off, 4, v & 0xFFFF_FFFF);
            return self.nvme_write(off + 4, 4, v >> 32);
        }
        if off >= 0x1000 {
            let (q, is_cq) = ((off - 0x1000) as usize / 8, off & 4 != 0);
            if q >= 8 {
                return;
            }
            if is_cq {
                self.nvme.cq[q].head = v as u32;
            } else {
                self.nvme.sq[q].tail = v as u32;
                self.nvme_run(q);
            }
            return;
        }
        let i = off as usize / 4;
        if i < 16 && i != 7 {
            self.nvme.regs[i] = v as u32;
        }
        if off == 0x14 {
            let ready = v & 1;
            self.nvme.regs[7] = ready as u32;
            if ready == 1 {
                let r = self.nvme.regs;
                let q64 = |i: usize| r[i] as u64 | (r[i + 1] as u64) << 32;
                self.nvme.sq = Default::default();
                self.nvme.cq = Default::default();
                self.nvme.sq[0] = Queue { base: q64(10), len: (r[9] & 0xFFF) + 1, ..Default::default() };
                self.nvme.cq[0] = Queue { base: q64(12), len: (r[9] >> 16 & 0xFFF) + 1, phase: true, ..Default::default() };
            }
        }
    }

    fn nvme_run(&mut self, q: usize) {
        while self.nvme.sq[q].len > 0 && self.nvme.sq[q].head != self.nvme.sq[q].tail {
            let sq = self.nvme.sq[q];
            let mut c = [0u8; 64];
            self.m.read(sq.base + sq.head as u64 * 64, &mut c);
            self.nvme.sq[q].head = (sq.head + 1) % sq.len;
            let d = |i: usize| u32::from_le_bytes(c[i * 4..i * 4 + 4].try_into().unwrap());
            let (status, result) = if q == 0 { self.nvme_admin(d) } else { (self.nvme_io(d), 0) };
            let cqi = sq.cq as usize;
            let cq = self.nvme.cq[cqi];
            let mut e = [0u8; 16];
            e[..4].copy_from_slice(&result.to_le_bytes());
            e[8..10].copy_from_slice(&(self.nvme.sq[q].head as u16).to_le_bytes());
            e[10..12].copy_from_slice(&(q as u16).to_le_bytes());
            e[12..14].copy_from_slice(&c[2..4]);
            e[14..16].copy_from_slice(&((status << 1) | cq.phase as u16).to_le_bytes());
            self.m.write(cq.base + cq.tail as u64 * 16, &e);
            let c = &mut self.nvme.cq[cqi];
            c.tail = (c.tail + 1) % c.len;
            c.phase ^= c.tail == 0;
            if let Some(v) = self.nvme.pci.msi() {
                self.m.interrupt(v);
            }
        }
    }

    fn nvme_admin(&mut self, d: impl Fn(usize) -> u32) -> (u16, u32) {
        let prp = d(6) as u64 | (d(7) as u64) << 32;
        let (qid, len) = ((d(10) & 0xFFFF) as usize, (d(10) >> 16) + 1);
        match d(0) & 0xFF {
            0x06 => {
                let mut p = vec![0u8; 4096];
                match d(10) & 0xFF {
                    0 => {
                        p[..8].copy_from_slice(&self.nvme.sectors.to_le_bytes());
                        p[8..16].copy_from_slice(&self.nvme.sectors.to_le_bytes());
                        p[130] = 9; // LBA format 0: 512-byte sectors
                    }
                    1 => {
                        p[4..24].copy_from_slice(b"ORIONVM0001         ");
                        p[24..64].copy_from_slice(b"Orion VM virtual NVMe disk              ");
                        p[77] = 5; // at most 32 pages per transfer
                        p[516..520].copy_from_slice(&1u32.to_le_bytes());
                    }
                    2 => p[..4].copy_from_slice(&1u32.to_le_bytes()),
                    _ => return (2, 0),
                }
                self.m.write(prp, &p);
                (0, 0)
            }
            0x05 if (1..8).contains(&qid) => {
                self.nvme.cq[qid] = Queue { base: prp, len, phase: true, ..Default::default() };
                (0, 0)
            }
            0x01 if (1..8).contains(&qid) => {
                self.nvme.sq[qid] = Queue { base: prp, len, cq: (d(11) >> 16) as u16, ..Default::default() };
                (0, 0)
            }
            0x09 => (0, 0x0006_0006),
            op => {
                println!("[vm] NVMe: unsupported admin command {op:#x}");
                (1, 0)
            }
        }
    }

    fn nvme_io(&mut self, d: impl Fn(usize) -> u32) -> u16 {
        let q = |i: usize| d(i) as u64 | (d(i + 1) as u64) << 32;
        let (op, p1, p2, lba, n) = (d(0) & 0xFF, q(6), q(8), q(10), (d(12) & 0xFFFF) as u64 + 1);
        if op == 0 {
            return self.nvme.disk.sync_data().is_err() as u16 * 6;
        }
        if lba + n > self.nvme.sectors || d(1) != 1 || op > 2 {
            return 0x80;
        }
        let total = n as usize * 512;
        // Scatter list: first page may be partial, then PRP2 is a page or a list.
        let mut parts = vec![(p1, total.min(4096 - (p1 & 0xFFF) as usize))];
        let mut left = total - parts[0].1;
        if left > 0 && left <= 4096 {
            parts.push((p2, left));
        } else {
            let mut at = p2;
            while left > 0 {
                let l = left.min(4096);
                parts.push((self.m.r64(at), l));
                (at, left) = (at + 8, left - l);
            }
        }
        let mut buf = vec![0u8; total];
        let disk = &mut self.nvme.disk;
        if disk.seek(SeekFrom::Start(lba * 512)).is_err() {
            return 6;
        }
        let mut o = 0;
        if op == 1 {
            for (pa, l) in parts {
                self.m.read(pa, &mut buf[o..o + l]);
                o += l;
            }
            self.io.1 += total as u64;
            self.nvme.disk.write_all(&buf).is_err() as u16 * 6
        } else {
            if disk.read_exact(&mut buf).is_err() {
                return 6;
            }
            for (pa, l) in parts {
                self.m.write(pa, &buf[o..o + l]);
                o += l;
            }
            self.io.0 += total as u64;
            0
        }
    }

    // ----- e1000e ------------------------------------------------------------------------

    fn net_read(&mut self, off: usize) -> u32 {
        let r = &mut self.net.regs;
        match off {
            0x08 => 0x8008_0083, // link up, full duplex, 1 Gb/s
            0xC0 => std::mem::take(&mut r[0xC0 / 4]),
            0x5400 => u32::from_le_bytes(MAC[..4].try_into().unwrap()),
            0x5404 => u16::from_le_bytes(MAC[4..].try_into().unwrap()) as u32 | 1 << 31,
            _ => r[off / 4],
        }
    }
    fn net_write(&mut self, off: usize, v: u32) {
        match off {
            0x00 => self.net.regs[0] = v & !(1 << 26), // reset completes at once
            0xC0 => self.net.regs[0xC0 / 4] &= !v,
            0xD0 => self.net.regs[0xD0 / 4] |= v,
            0xD8 => self.net.regs[0xD0 / 4] &= !v,
            0x3818 => {
                self.net.regs[off / 4] = v;
                self.net_tx();
            }
            _ => self.net.regs[off / 4] = v,
        }
    }
    fn net_irq(&mut self, cause: u32) {
        self.net.regs[0xC0 / 4] |= cause;
        if self.net.regs[0xC0 / 4] & self.net.regs[0xD0 / 4] != 0
            && let Some(v) = self.net.pci.msi()
        {
            self.m.interrupt(v);
        }
    }
    fn net_tx(&mut self) {
        let g = |s: &Self, o: usize| s.net.regs[o / 4];
        if g(self, 0x400) & 2 == 0 {
            return;
        }
        let base = g(self, 0x3800) as u64 | (g(self, 0x3804) as u64) << 32;
        let n = g(self, 0x3808) / 16;
        let mut frame = vec![];
        while g(self, 0x3810) != g(self, 0x3818) && n > 0 {
            let h = g(self, 0x3810);
            let at = base + h as u64 * 16;
            let mut d = [0u8; 16];
            self.m.read(at, &mut d);
            let mut b = vec![0; u16::from_le_bytes([d[8], d[9]]) as usize];
            self.m.read(u64::from_le_bytes(d[..8].try_into().unwrap()), &mut b);
            frame.extend(b);
            if d[11] & 1 != 0 {
                let _ = self.net.out.send(std::mem::take(&mut frame));
            }
            self.m.write(at + 12, &[1]);
            self.net.regs[0x3810 / 4] = (h + 1) % n;
        }
        self.net_irq(1);
    }
    /// Deliver a frame to the guest; false if its receive ring is full.
    pub fn net_rx(&mut self, f: &[u8]) -> bool {
        let g = |s: &Self, o: usize| s.net.regs[o / 4];
        if g(self, 0x100) & 2 == 0 {
            return true; // receiver off: the frame is lost, as on a real wire
        }
        let base = g(self, 0x2800) as u64 | (g(self, 0x2804) as u64) << 32;
        let (n, h) = (g(self, 0x2808) / 16, g(self, 0x2810));
        if n == 0 || h == g(self, 0x2818) {
            return false;
        }
        let at = base + h as u64 * 16;
        self.m.write(self.m.r64(at), f);
        let mut d = [0u8; 8];
        d[..2].copy_from_slice(&(f.len() as u16).to_le_bytes());
        d[4] = 3; // done, end of packet
        self.m.write(at + 8, &d);
        self.net.regs[0x2810 / 4] = (h + 1) % n;
        self.net_irq(1 << 7);
        true
    }

    // ----- PS/2 ---------------------------------------------------------------------------

    fn ps2_irq(&mut self) {
        match self.ps2.q.front() {
            Some((_, true)) if self.ps2.cmd & 2 != 0 => self.raise(12),
            Some((_, false)) if self.ps2.cmd & 1 != 0 => self.raise(1),
            _ => {}
        }
    }
    fn ps2_push(&mut self, bytes: &[u8], aux: bool) {
        let was_empty = self.ps2.q.is_empty();
        self.ps2.q.extend(bytes.iter().map(|b| (*b, aux)));
        if was_empty {
            self.ps2_irq();
        }
    }
    fn ps2_command(&mut self, c: u8) {
        match c {
            0x20 => self.ps2_push(&[self.ps2.cmd], false),
            0xAA => self.ps2_push(&[0x55], false),
            0xA9 | 0xAB => self.ps2_push(&[0], false),
            0x60 | 0xD4 => self.ps2.expect = Some(c),
            _ => {}
        }
    }
    fn ps2_data(&mut self, v: u8) {
        match self.ps2.expect.take() {
            Some(0x60) => self.ps2.cmd = v,
            Some(_) => {
                if std::mem::take(&mut self.ps2.aux_arg) {
                    self.ps2.rates = [self.ps2.rates[1], self.ps2.rates[2], v];
                    self.ps2.wheel |= self.ps2.rates == [200, 100, 80];
                    return self.ps2_push(&[0xFA], true);
                }
                match v {
                    0xFF => self.ps2_push(&[0xFA, 0xAA, 0], true),
                    0xF2 => self.ps2_push(&[0xFA, if self.ps2.wheel { 3 } else { 0 }], true),
                    0xF3 | 0xE8 => {
                        self.ps2.aux_arg = true;
                        self.ps2_push(&[0xFA], true)
                    }
                    0xF4 | 0xF5 => {
                        self.ps2.reporting = v == 0xF4;
                        self.ps2_push(&[0xFA], true)
                    }
                    _ => self.ps2_push(&[0xFA], true),
                }
            }
            None => {
                if std::mem::take(&mut self.ps2.kbd_arg) {
                    return self.ps2_push(&[0xFA], false);
                }
                self.ps2.kbd_arg = matches!(v, 0xED | 0xF3 | 0xF0);
                self.ps2_push(if v == 0xFF { &[0xFA, 0xAA] } else { &[0xFA] }, false)
            }
        }
    }
    /// Feed set-1 scan codes to the guest.
    pub fn key(&mut self, codes: &[u8]) {
        if let Some((_, u)) = &mut self.usb {
            u.key(codes);
            return self.optional_irqs();
        }
        self.ps2_push(codes, false);
    }
    pub fn input_idle(&self) -> bool {
        self.ps2.q.is_empty() && self.usb.as_ref().is_none_or(|u| u.1.idle())
    }
    /// Absolute pointer input from the window.
    pub fn point(&mut self, buttons: u8, pos: Option<(i32, i32)>, wheel: i8) {
        if let Some((_, u)) = &mut self.usb {
            u.point(buttons, pos, wheel);
            self.optional_irqs();
        }
    }
    pub fn mouse(&mut self, buttons: u8, dx: i32, dy: i32, wheel: i8) {
        if let Some((_, u)) = &mut self.usb {
            u.mouse(buttons, dx, dy, wheel);
            return self.optional_irqs();
        }
        if !self.ps2.reporting {
            return;
        }
        let (dx, dy) = (dx.clamp(-255, 255), (-dy).clamp(-255, 255));
        let mut p = vec![8 | buttons | ((dx < 0) as u8) << 4 | ((dy < 0) as u8) << 5, dx as u8, dy as u8];
        if self.ps2.wheel {
            p.push(wheel as u8);
        }
        self.ps2_push(&p, true);
    }
}
