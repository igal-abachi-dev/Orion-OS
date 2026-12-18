//! A simulated AHCI controller with one SATA disk on port 0.
use crate::vm::Machine;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::Arc;

pub const BAR_SIZE: u64 = 0x2000;

pub struct Sata {
    m: Arc<Machine>,
    disk: File,
    sectors: u64,
    ghc: u32,
    is: u32,
    port: [u32; 32],
    pub irq: bool,
    pub io: (u64, u64),
}

impl Sata {
    pub fn new(m: Arc<Machine>, disk: File) -> Sata {
        let sectors = disk.metadata().map_or(0, |d| d.len() / 512);
        let mut port = [0; 32];
        port[0x20 / 4] = 0x7F;
        port[0x24 / 4] = !0;
        Sata { m, disk, sectors, ghc: 0, is: 0, port, irq: false, io: (0, 0) }
    }
    pub fn read(&self, off: u64, n: usize) -> u64 {
        if n == 8 {
            return self.read(off, 4) | self.read(off + 4, 4) << 32;
        }
        let v = match off {
            0 => 1 << 31 | 1 << 30 | 31 << 8,
            4 => self.ghc | 1 << 31,
            8 => self.is,
            0x0C => 1,
            0x10 => 0x0001_0301,
            0x100..0x180 => self.port[(off - 0x100) as usize / 4],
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
        match off {
            4 => self.ghc = w,
            8 => self.is &= !w,
            0x110 | 0x130 => self.port[(off - 0x100) as usize / 4] &= !w,
            0x118 => {
                // The engines report themselves running as soon as enabled.
                let run = (w & 1) << 15 | (w >> 4 & 1) << 14;
                self.port[6] = w & 0x3FFF | run;
                if w & 2 != 0 {
                    self.port[0x28 / 4] = 0x123; // link up after spin-up
                }
                if w & 0x10 != 0 {
                    self.port[0x24 / 4] = 0x101; // the first status has arrived
                    self.port[0x20 / 4] = 0x50;
                }
            }
            0x138 if w != 0 => {
                if self.port[6] & 0xC000 != 0xC000 || w != 1 {
                    println!("[vm] AHCI: driver error: command issued while stopped or in a bad slot");
                    return;
                }
                let ok = self.command();
                self.port[0x20 / 4] = if ok { 0x50 } else { 0x51 };
                self.port[4] |= if ok { 1 } else { 1 << 30 };
                self.is |= 1;
                self.irq |= self.ghc & 2 != 0 && self.port[5] & self.port[4] != 0;
            }
            0x100..0x180 => self.port[(off - 0x100) as usize / 4] = w,
            _ => {}
        }
    }

    fn command(&mut self) -> bool {
        let list = self.port[0] as u64 | (self.port[1] as u64) << 32;
        let h = self.m.r64(list);
        let (cfl, write, n) = (h & 31, h >> 6 & 1 != 0, (h >> 16 & 0xFFFF) as usize);
        let table = self.m.r64(list + 8);
        let mut f = [0u8; 20];
        self.m.read(table, &mut f);
        if cfl != 5 || f[0] != 0x27 || f[1] & 0x80 == 0 || table & 127 != 0 {
            println!("[vm] AHCI: driver error: malformed command");
            return false;
        }
        let parts: Vec<(u64, usize)> = (0..n as u64)
            .map(|i| {
                let e = table + 0x80 + i * 16;
                (self.m.r64(e), (self.m.r64(e + 8) >> 32 & 0x3F_FFFF) as usize + 1)
            })
            .collect();
        let total: usize = parts.iter().map(|p| p.1).sum();
        let lba = [f[4], f[5], f[6], f[8], f[9], f[10]].iter().rev().fold(0u64, |a, b| a << 8 | *b as u64);
        let count = f[12] as usize | (f[13] as usize) << 8;
        let mut buf = vec![0u8; total];
        let moves = matches!(f[2], 0x25 | 0x35);
        if moves && (total != count * 512 || lba + count as u64 > self.sectors || write != (f[2] == 0x35)) {
            println!("[vm] AHCI: driver error: {total} bytes described for {count} sectors at {lba}");
            return false;
        }
        match f[2] {
            0xEC => {
                let mut put = |w: usize, v: u16| buf[w * 2..w * 2 + 2].copy_from_slice(&v.to_le_bytes());
                for (i, c) in b"Orion VM virtual SATA disk              ".chunks_exact(2).enumerate() {
                    put(27 + i, u16::from_be_bytes([c[0], c[1]]));
                }
                put(83, 1 << 14 | 1 << 10);
                (0..4).for_each(|i| put(100 + i, (self.sectors >> (16 * i)) as u16));
            }
            0x25 => {
                self.io.0 += total as u64;
                if self.disk.seek(SeekFrom::Start(lba * 512)).and_then(|_| self.disk.read_exact(&mut buf)).is_err() {
                    return false;
                }
            }
            0x35 => {
                let mut o = 0;
                for (pa, l) in parts {
                    self.m.read(pa, &mut buf[o..o + l]);
                    o += l;
                }
                self.io.1 += total as u64;
                return self.disk.seek(SeekFrom::Start(lba * 512)).and_then(|_| self.disk.write_all(&buf)).is_ok();
            }
            0xEA => return self.disk.sync_data().is_ok(),
            op => {
                println!("[vm] AHCI: unsupported command {op:#x}");
                return false;
            }
        }
        let mut o = 0;
        for (pa, l) in parts {
            self.m.write(pa, &buf[o..o + l]);
            o += l;
        }
        true
    }
}
