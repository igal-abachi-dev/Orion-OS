//! A pretend UEFI firmware, implemented on the host.
//!
//! Every firmware function pointer the loader sees leads to a 9-byte stub that
//! writes the function's number to an I/O port; the VM exit lands in
//! [`Firmware::call`], which reads the arguments from the registers.
use crate::vm::{DiskFile, ECAM_BASE, FB_BASE, FB_SIZE, IOAPIC, Machine, r64};
use disk::{Part, fat, gpt};
use std::sync::Arc;
use windows_sys::Win32::System::Hypervisor::*;

pub const CALL_PORT: u16 = 0xF1;

// Guest-physical layout of the firmware's own data.
const PT: u64 = 0x1000;
const GDT: u64 = 0x8000;
const STUBS: u64 = 0x1_0000;
const TABLES: u64 = 0x2_0000;
const ACPI: u64 = 0xE_0000;
const STACK: u64 = 0x9_0000;
const LOW: u64 = 0x10_0000;

const ST: u64 = TABLES;
const BS: u64 = TABLES + 0x200;
const RT: u64 = TABLES + 0x600;
const CONOUT: u64 = TABLES + 0x700;
const GOP: u64 = TABLES + 0x800;
const GOP_MODE: u64 = TABLES + 0x840;
const GOP_INFO: u64 = TABLES + 0x880;
const SFS: u64 = TABLES + 0x900;
const IMAGE: u64 = TABLES + 0x940;
const CONFIG: u64 = TABLES + 0xA00;
const FILES: u64 = TABLES + 0x1000;
const FILE_SIZE: u64 = 0x80;

const H_IMAGE: u64 = 0x11;
const H_DEVICE: u64 = 0x12;
const H_GOP: u64 = 0x13;

const F_BS: u32 = 0;
const F_RT: u32 = 100;
const F_CON: u32 = 200;
const F_GOP: u32 = 300;
const F_SFS: u32 = 400;
const F_FILE: u32 = 500;

const OK: u64 = 0;
const ERR: u64 = 1 << 63;
const UNSUPPORTED: u64 = ERR | 3;
const TOO_SMALL: u64 = ERR | 5;
const NOT_FOUND: u64 = ERR | 14;

const G_IMAGE: &str = "5b1b31a1-9562-11d2-8e3f-00a0c969723b";
const G_SFS: &str = "964e5b22-6459-11d2-8e39-00a0c969723b";
const G_GOP: &str = "9042a9de-23dc-4a38-96fb-7aded080516a";
const G_ACPI2: &str = "8868e871-e4f1-11d3-bc22-0080c73c8881";

fn guid(s: &str) -> [u8; 16] {
    let h: String = s.chars().filter(|c| *c != '-').collect();
    let b: Vec<u8> = (0..16).map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap()).collect();
    [b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]
}

struct OpenFile {
    data: Vec<u8>,
    pos: usize,
    name: String,
}

pub struct Firmware {
    m: Arc<Machine>,
    disk: DiskFile,
    esp: (u64, u64),
    /// (first page, page count, EFI memory type)
    allocs: Vec<(u64, u64, u32)>,
    next: u64,
    files: Vec<OpenFile>,
    key: u64,
}

impl Firmware {
    pub fn new(m: Arc<Machine>, mut disk: DiskFile) -> Firmware {
        let parts = gpt::read(&mut disk).expect("reading the boot disk").unwrap_or_default();
        let Some(esp) = parts.iter().find(|p| p.kind == gpt::ESP) else {
            eprintln!("The boot disk has no EFI system partition; boot the live image with --usb first.");
            std::process::exit(2);
        };
        let top = m.ram_size;
        Firmware { m, disk, esp: (esp.first, esp.last - esp.first + 1), allocs: vec![], next: top, files: vec![], key: 1 }
    }

    fn load(&mut self, path: &str) -> Option<Vec<u8>> {
        let (first, len) = self.esp;
        fat::read_file(&mut Part { dev: &mut self.disk, first, len }, path).expect("reading the boot partition")
    }

    fn alloc(&mut self, pages: u64, ty: u32) -> u64 {
        self.next -= pages * 4096;
        assert!(self.next > 64 << 20, "firmware ran out of memory");
        self.allocs.push((self.next, pages, ty));
        self.key += 1;
        self.next
    }

    /// Build tables, load BOOTX64.EFI and point the CPU at it.
    pub fn start(&mut self) {
        let m = self.m.clone();
        // Identity map of the first 4 GiB with 2 MiB pages.
        m.w64(PT, (PT + 0x1000) | 3);
        for i in 0..4 {
            m.w64(PT + 0x1000 + i * 8, (PT + 0x2000 + i * 0x1000) | 3);
            (0..512).for_each(|j| m.w64(PT + 0x2000 + i * 0x1000 + j * 8, (i << 30 | j << 21) | 0x83));
        }
        m.w64(GDT + 0x38, 0x00AF_9B00_0000_FFFF);
        m.w64(GDT + 0x30, 0x00CF_9300_0000_FFFF);
        for i in 0..600u64 {
            let mut s = vec![0xB8]; // mov eax, i ; out 0xF1, eax ; ret
            s.extend((i as u32).to_le_bytes());
            s.extend([0xE7, CALL_PORT as u8, 0xC3]);
            m.write(STUBS + i * 16, &s);
        }
        let table = |at: u64, f: u32, n: u64| (0..n).for_each(|i| m.w64(at + i * 8, STUBS + (f as u64 + i) * 16));
        m.write(ST, b"IBI SYST");
        m.w32(ST + 8, 2 << 16 | 80);
        m.w32(ST + 12, 120);
        let vendor: Vec<u8> = "orion-vm\0".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        m.write(TABLES + 0xB00, &vendor);
        for (o, v) in [(24, TABLES + 0xB00), (40, 1), (56, 1), (64, CONOUT), (72, 1), (80, CONOUT), (88, RT), (96, BS), (104, 1), (112, CONFIG)] {
            m.w64(ST + o, v);
        }
        m.write(BS, b"BOOTSERV");
        table(BS + 24, F_BS, 44);
        m.write(RT, b"RUNTSERV");
        table(RT + 24, F_RT, 14);
        table(CONOUT, F_CON, 9);
        m.w64(CONOUT + 72, CONOUT + 0x60);
        table(GOP, F_GOP, 3);
        m.w64(GOP + 24, GOP_MODE);
        m.w32(GOP_MODE, 1);
        for (o, v) in [(8, GOP_INFO), (16, 36), (24, FB_BASE), (32, FB_SIZE)] {
            m.w64(GOP_MODE + o, v);
        }
        self.mode_info(GOP_INFO);
        m.w64(SFS, 0x1_0000);
        table(SFS + 8, F_SFS, 1);
        m.w32(IMAGE, 0x1000);
        m.w64(IMAGE + 16, ST);
        m.w64(IMAGE + 24, H_DEVICE);
        m.write(CONFIG, &guid(G_ACPI2));
        m.w64(CONFIG + 16, ACPI);
        self.acpi();

        let pe = self.load("EFI/BOOT/BOOTX64.EFI").expect("no EFI/BOOT/BOOTX64.EFI on the boot disk");
        let entry = self.load_pe(&pe);
        let seg = |sel: u16, attr: u16| WHV_REGISTER_VALUE {
            Segment: WHV_X64_SEGMENT_REGISTER { Base: 0, Limit: u32::MAX, Selector: sel, Anonymous: WHV_X64_SEGMENT_REGISTER_0 { Attributes: attr } },
        };
        let mut regs = vec![
            (WHvX64RegisterCs, seg(0x38, 0xA09B)),
            (WHvX64RegisterGdtr, WHV_REGISTER_VALUE { Table: WHV_X64_TABLE_REGISTER { Pad: [0; 3], Limit: 0x3F, Base: GDT } }),
            (WHvX64RegisterCr0, r64(0x8001_0033)),
            (30, r64(PT)),
            (31, r64(0x6A0)), // PAE, PGE, SSE: what real firmware leaves behind
            (WHvX64RegisterEfer, r64(0x500)),
            (WHvX64RegisterRip, r64(entry)),
            (WHvX64RegisterRsp, r64(STACK - 0x28)),
            (17, r64(2)),
            (1, r64(H_IMAGE)),
            (2, r64(ST)),
        ];
        regs.extend([18, 20, 21, 22, 23].map(|r| (r, seg(0x30, 0xC093))));
        m.set(&regs);
    }

    fn load_pe(&mut self, f: &[u8]) -> u64 {
        let d = |o: usize| u32::from_le_bytes(f[o..o + 4].try_into().unwrap()) as usize;
        let w = |o: usize| u16::from_le_bytes(f[o..o + 2].try_into().unwrap()) as usize;
        let pe = d(0x3C);
        assert_eq!(&f[pe..pe + 4], b"PE\0\0");
        let (nsec, opt) = (w(pe + 6), pe + 24);
        let (size, entry, headers) = (d(opt + 56), d(opt + 16), d(opt + 60));
        let want = u64::from_le_bytes(f[opt + 24..opt + 32].try_into().unwrap());
        let mut img = vec![0u8; size];
        img[..headers].copy_from_slice(&f[..headers]);
        for s in (0..nsec).map(|i| opt + w(pe + 20) + i * 40) {
            let (va, raw, off) = (d(s + 12), d(s + 16).min(d(s + 8)), d(s + 20));
            img[va..va + raw].copy_from_slice(&f[off..off + raw]);
        }
        let base = self.alloc((size as u64).div_ceil(4096), 1);
        let (mut r, end) = (d(opt + 152), d(opt + 152) + d(opt + 156));
        while r < end {
            let g = |o: usize| u32::from_le_bytes(img[o..o + 4].try_into().unwrap()) as usize;
            let (page, len) = (g(r), g(r + 4));
            for e in (r + 8..r + len).step_by(2) {
                let v = u16::from_le_bytes([img[e], img[e + 1]]) as usize;
                if v >> 12 == 10 {
                    let at = page + (v & 0xFFF);
                    let x = u64::from_le_bytes(img[at..at + 8].try_into().unwrap());
                    img[at..at + 8].copy_from_slice(&x.wrapping_add(base.wrapping_sub(want)).to_le_bytes());
                }
            }
            r += len;
        }
        self.m.write(base, &img);
        self.m.w64(IMAGE + 64, base);
        self.m.w64(IMAGE + 72, size as u64);
        base + entry as u64
    }

    fn mode_info(&self, at: u64) {
        let m = &self.m;
        for (i, v) in [0, m.width, m.height, 1, 0, 0, 0, 0, m.width].iter().enumerate() {
            m.w32(at + i as u64 * 4, *v);
        }
    }

    fn acpi(&self) {
        let table = |sig: &[u8; 4], body: &[u8]| {
            let mut t = sig.to_vec();
            t.extend((36 + body.len() as u32).to_le_bytes());
            t.extend([1, 0]);
            t.extend(b"ORION ORIONVM ");
            t.resize(36, 0);
            t.extend(body);
            t[9] = 0u8.wrapping_sub(t.iter().fold(0, |a: u8, b| a.wrapping_add(*b)));
            t
        };
        let mut madt = vec![0, 0, 0xE0, 0xFE, 1, 0, 0, 0, 0, 8, 0, 0, 1, 0, 0, 0];
        madt.extend([1, 12, 0, 0]);
        madt.extend((IOAPIC as u32).to_le_bytes());
        madt.extend([0; 4]);
        madt.extend([2, 10, 0, 0, 2, 0, 0, 0, 0, 0]); // the PIT is wired to pin 2
        let mut fadt = vec![0u8; 244 - 36];
        let dsdt = ACPI + 0x800;
        fadt[4..8].copy_from_slice(&(dsdt as u32).to_le_bytes());
        fadt[28..32].copy_from_slice(&0x604u32.to_le_bytes());
        fadt[76..80].copy_from_slice(&(1u32 << 10).to_le_bytes());
        fadt[80] = 1;
        fadt[84..92].copy_from_slice(&0xCF9u64.to_le_bytes());
        fadt[92] = 6;
        let mut mcfg = vec![0u8; 8];
        mcfg.extend(ECAM_BASE.to_le_bytes());
        mcfg.extend([0; 8]); // segment 0, bus 0 only
        let m = &self.m;
        let mut xsdt = vec![];
        for (i, t) in [table(b"APIC", &madt), table(b"FACP", &fadt), table(b"MCFG", &mcfg)].iter().enumerate() {
            let at = ACPI + 0x200 + i as u64 * 0x200;
            m.write(at, t);
            xsdt.extend(at.to_le_bytes());
        }
        m.write(dsdt, &table(b"DSDT", b"\x08_S5_\x12\x06\x04\x0A\x05\x0A\x05\x00\x00"));
        m.write(ACPI + 0x100, &table(b"XSDT", &xsdt));
        m.write(ACPI, b"RSD PTR \0ORION \x02");
        m.w32(ACPI + 20, 36);
        m.w64(ACPI + 24, ACPI + 0x100);
    }

    /// The memory map as (base, pages, type), sorted.
    fn map(&self) -> Vec<(u64, u64, u32)> {
        let mut v = vec![(0, 0x9F, 4), (ACPI, 0x20, 9), (LOW, (self.next - LOW) / 4096, 7)];
        let mut a = self.allocs.clone();
        a.sort();
        v.extend(a);
        v
    }

    pub fn call(&mut self, f: u32) {
        let g = self.m.gprs();
        let m = self.m.clone();
        let stack = |i: u64| m.r64(g[4] + 0x28 + i * 8); // args 5.. after shadow space
        let (a, b, c, d) = (g[1], g[2], g[8], g[9]);
        let read_guid = |p: u64| {
            let mut x = [0; 16];
            m.read(p, &mut x);
            x
        };
        let find = |g: [u8; 16]| match g {
            x if x == guid(G_IMAGE) => Some((H_IMAGE, IMAGE)),
            x if x == guid(G_SFS) => Some((H_DEVICE, SFS)),
            x if x == guid(G_GOP) => Some((H_GOP, GOP)),
            _ => None,
        };
        let status = match f {
            2 => {
                // AllocatePages(kind, type, pages, *addr)
                assert!(a != 2, "AllocatePages at a fixed address is not simulated");
                let p = self.alloc(c, b as u32);
                m.w64(d, p);
                OK
            }
            5 => {
                // AllocatePool(type, size, **buf)
                let p = self.alloc(b.div_ceil(4096).max(1), a as u32);
                m.w64(c, p);
                OK
            }
            3 | 6 | 15 | 29 | 33 => OK,
            4 => {
                // GetMemoryMap(*size, *map, *key, *desc_size, *desc_version)
                let map = self.map();
                let need = map.len() as u64 * 48;
                let have = m.r64(a);
                m.w64(a, need);
                m.w64(d, 48);
                m.w32(stack(0), 1);
                if have < need || b == 0 {
                    TOO_SMALL
                } else {
                    for (i, (base, pages, ty)) in map.iter().enumerate() {
                        let e = b + i as u64 * 48;
                        m.w64(e, *ty as u64);
                        m.w64(e + 8, *base);
                        m.w64(e + 16, 0);
                        m.w64(e + 24, *pages);
                        m.w64(e + 32, 0xF);
                        m.w64(e + 40, 0);
                    }
                    m.w64(c, self.key);
                    OK
                }
            }
            16 | 32 => match find(read_guid(b)) {
                // HandleProtocol / OpenProtocol(handle, guid, **iface, ...)
                Some((h, i)) if h == a => {
                    if c != 0 {
                        m.w64(c, i);
                    }
                    OK
                }
                _ => UNSUPPORTED,
            },
            19 => match find(read_guid(b)) {
                // LocateHandle(kind, guid, key, *size, *buf)
                Some((h, _)) => {
                    let have = m.r64(d);
                    m.w64(d, 8);
                    if have < 8 {
                        TOO_SMALL
                    } else {
                        m.w64(stack(0), h);
                        OK
                    }
                }
                None => NOT_FOUND,
            },
            36 => match find(read_guid(b)) {
                // LocateHandleBuffer(kind, guid, key, *count, **buf)
                Some((h, _)) => {
                    let p = self.alloc(1, 4);
                    m.w64(p, h);
                    m.w64(d, 1);
                    m.w64(stack(0), p);
                    OK
                }
                None => NOT_FOUND,
            },
            37 => match find(read_guid(a)) {
                Some((_, i)) => {
                    m.w64(c, i);
                    OK
                }
                None => NOT_FOUND,
            },
            26 => {
                if b == self.key {
                    OK
                } else {
                    ERR | 2
                }
            }
            28 => {
                let t = std::time::Instant::now();
                while t.elapsed().as_micros() < a as u128 {}
                OK
            }
            100 => {
                // GetTime
                let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
                let (days, r) = ((s / 86400) as i64, s % 86400);
                let z = days + 719_468;
                let (era, doe) = (z / 146_097, z % 146_097);
                let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
                let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
                let mp = (5 * doy + 2) / 153;
                let (day, mon) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
                let year = yoe + era * 400 + (mon <= 2) as i64;
                let mut t = [0u8; 16];
                t[..2].copy_from_slice(&(year as u16).to_le_bytes());
                (t[2], t[3], t[4], t[5], t[6]) = (mon as u8, day as u8, (r / 3600) as u8, (r / 60 % 60) as u8, (r % 60) as u8);
                t[12..14].copy_from_slice(&0x7FFu16.to_le_bytes());
                m.write(a, &t);
                OK
            }
            110 => {
                println!("[firmware] reset requested");
                std::process::exit(0);
            }
            201 => {
                print!("{}", self.utf16(b).replace('\r', ""));
                OK
            }
            200..=299 => OK,
            300 => {
                // QueryMode(this, n, *size, **info)
                let p = self.alloc(1, 4);
                self.mode_info(p);
                m.w64(c, 36);
                m.w64(d, p);
                OK
            }
            301 => OK,
            400 => {
                m.w64(b, self.new_file(OpenFile { data: vec![], pos: 0, name: String::new() }));
                OK
            }
            500 => {
                // Open(this, **new, *name, mode, attributes)
                let name = self.utf16(c);
                match self.load(&name) {
                    Some(data) => {
                        m.w64(b, self.new_file(OpenFile { data, pos: 0, name }));
                        OK
                    }
                    None => NOT_FOUND,
                }
            }
            501 => OK,
            503 => {
                // Read(this, *size, *buf)
                let f = &mut self.files[((a - FILES) / FILE_SIZE) as usize];
                let n = (m.r64(b) as usize).min(f.data.len() - f.pos);
                m.write(c, &f.data[f.pos..f.pos + n]);
                f.pos += n;
                m.w64(b, n as u64);
                OK
            }
            505 => {
                // GetPosition(this, *pos): undefined for directories
                let f = &self.files[((a - FILES) / FILE_SIZE) as usize];
                m.w64(b, f.pos as u64);
                if f.name.is_empty() { UNSUPPORTED } else { OK }
            }
            507 => {
                // GetInfo(this, *guid, *size, *buf)
                let f = &self.files[((a - FILES) / FILE_SIZE) as usize];
                let name: Vec<u8> = f.name.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect();
                let (need, have) = (80 + name.len() as u64, m.r64(c));
                m.w64(c, need);
                if have < need {
                    TOO_SMALL
                } else {
                    let mut i = vec![0u8; 80];
                    i[..8].copy_from_slice(&need.to_le_bytes());
                    i[8..16].copy_from_slice(&(f.data.len() as u64).to_le_bytes());
                    i[16..24].copy_from_slice(&(f.data.len() as u64).to_le_bytes());
                    if f.name.is_empty() {
                        i[72] = 0x10; // the root directory
                    }
                    i.extend(name);
                    m.write(d, &i);
                    OK
                }
            }
            _ => {
                println!("[firmware] unsupported call {f}");
                UNSUPPORTED
            }
        };
        self.m.set(&[(0, r64(status))]);
    }

    fn utf16(&self, mut p: u64) -> String {
        let mut v = vec![];
        loop {
            let mut b = [0; 2];
            self.m.read(p, &mut b);
            match u16::from_le_bytes(b) {
                0 => break String::from_utf16_lossy(&v),
                c if v.len() < 1000 => v.push(c),
                _ => break String::from_utf16_lossy(&v),
            }
            p += 2;
        }
    }

    fn new_file(&mut self, f: OpenFile) -> u64 {
        let at = FILES + self.files.len() as u64 * FILE_SIZE;
        self.files.push(f);
        self.m.w64(at, 0x1_0000);
        (0..10).for_each(|i| self.m.w64(at + 8 + i * 8, STUBS + (F_FILE as u64 + i) * 16));
        at
    }
}
