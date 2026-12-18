//! Static ACPI tables only: no AML interpreter. The single dynamic fact we
//! need, the `\_S5` power-off code, is recovered by pattern matching.
use crate::{u16_at, u32_at, u64_at};
use abi::AcpiInfo;

type Read<'r> = &'r mut dyn FnMut(u64, &mut [u8]);

fn header(rd: Read, pa: u64) -> ([u8; 4], u64) {
    let mut h = [0; 8];
    rd(pa, &mut h);
    ([h[0], h[1], h[2], h[3]], u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as u64)
}

/// `rsdp` comes from the UEFI configuration table; `rd` copies physical memory.
pub fn parse(rsdp: u64, rd: Read) -> Option<AcpiInfo> {
    let mut r = [0; 36];
    rd(rsdp, &mut r);
    if &r[..8] != b"RSD PTR " {
        return None;
    }
    let (root, width) = match (r[15], u64_at(&r, 24)?) {
        (2.., x) if x != 0 => (x, 8),
        _ => (u32_at(&r, 16)? as u64, 4),
    };
    let mut info = AcpiInfo::default();
    let (_, len) = header(rd, root);
    for i in 0..(len.saturating_sub(36) / width).min(256) {
        let mut p = [0; 8];
        rd(root + 36 + i * width, &mut p[..width as usize]);
        let pa = u64::from_le_bytes(p);
        if pa == 0 {
            continue;
        }
        match header(rd, pa) {
            (sig, len) if &sig == b"APIC" => madt(rd, pa, len, &mut info),
            (sig, len) if &sig == b"FACP" => drop(fadt(rd, pa, len, &mut info)),
            (sig, len) if &sig == b"MCFG" => drop(mcfg(rd, pa, len, &mut info)),
            (sig, len) if &sig == b"SSDT" => find_s5(rd, pa, len, &mut info),
            _ => {}
        }
    }
    Some(info)
}

fn madt(rd: Read, pa: u64, len: u64, info: &mut AcpiInfo) {
    let mut w = [0; 4];
    rd(pa + 36, &mut w);
    info.lapic = u32::from_le_bytes(w) as u64;
    let (mut at, mut io, mut ov) = (44, 0, 0);
    while at + 2 <= len {
        let mut e = [0; 16];
        rd(pa + at, &mut e[..2]);
        let l = e[1] as u64;
        if l < 2 || at + l > len {
            break;
        }
        rd(pa + at, &mut e[..(l as usize).min(16)]);
        let d = |o| u32_at(&e, o).unwrap_or(0);
        let mut cpu = |id| {
            if (info.n_cpus as usize) < abi::MAX_CPUS {
                info.cpu_apic[info.n_cpus as usize] = id;
                info.n_cpus += 1;
            }
        };
        match e[0] {
            0 if d(4) & 1 != 0 => cpu(e[3] as u32),
            9 if d(8) & 1 != 0 => cpu(d(4)),
            1 if io < info.ioapics.len() => {
                info.ioapics[io] = abi::IoApic { addr: d(4), gsi_base: d(8) };
                io += 1;
            }
            2 if ov < info.overrides.len() => {
                let f = u16_at(&e, 8).unwrap_or(0);
                let flags = (f & 3 == 3) as u32 | ((f >> 2 & 3 == 3) as u32) << 1 | 1 << 31;
                info.overrides[ov] = abi::IrqOverride { isa: e[3] as u32, gsi: d(4), flags };
                ov += 1;
            }
            5 => info.lapic = u64_at(&e, 4).unwrap_or(info.lapic),
            _ => {}
        }
        at += l;
    }
}

fn fadt(rd: Read, pa: u64, len: u64, info: &mut AcpiInfo) -> Option<()> {
    let mut t = [0; 244];
    rd(pa, &mut t[..(len as usize).min(244)]);
    info.smi_cmd = u32_at(&t, 48)?;
    info.acpi_enable = t[52] as u32;
    info.pm1a_cnt = u32_at(&t, 64)?;
    info.pm1b_cnt = u32_at(&t, 68)?;
    if u32_at(&t, 112)? & 1 << 10 != 0 {
        info.reset_space = t[116] as u32;
        info.reset_addr = u64_at(&t, 120)?;
        info.reset_value = t[128] as u32;
    }
    let dsdt = match u64_at(&t, 140)? {
        0 => u32_at(&t, 40)? as u64,
        x => x,
    };
    if dsdt != 0 {
        let (_, l) = header(rd, dsdt);
        find_s5(rd, dsdt, l, info);
    }
    Some(())
}

fn mcfg(rd: Read, pa: u64, len: u64, info: &mut AcpiInfo) -> Option<()> {
    for at in (44..len).step_by(16) {
        let mut e = [0; 16];
        rd(pa + at, &mut e);
        if u16_at(&e, 8)? == 0 {
            info.ecam_base = u64_at(&e, 0)?;
            info.ecam_bus_start = e[10] as u32;
            info.ecam_bus_end = e[11] as u32;
        }
    }
    Some(())
}

/// `Name (\_S5, Package () { a, b, ... })` in encoded AML.
fn find_s5(rd: Read, pa: u64, len: u64, info: &mut AcpiInfo) {
    let mut buf = [0u8; 512];
    let mut at = 36;
    while at < len && info.s5a == u32::MAX {
        let n = (len - at).min(512) as usize;
        rd(pa + at, &mut buf[..n]);
        for i in 0..n.saturating_sub(5) {
            if &buf[i..i + 4] == b"_S5_" && buf[i + 4] == 0x12 {
                let mut p = i + 5;
                p += 1 + buf.get(p).map_or(0, |l| l >> 6) as usize; // package length
                p += 1; // element count
                let mut value = || {
                    let v = match buf.get(p).copied() {
                        Some(0x0A) => {
                            p += 1;
                            buf.get(p).copied().unwrap_or(0)
                        }
                        Some(v) => v, // ZeroOp / OneOp
                        None => 0,
                    };
                    p += 1;
                    v as u32
                };
                info.s5a = value();
                info.s5b = value();
            }
        }
        at += if n == 512 { 480 } else { 512 }; // overlap so a match cannot straddle
    }
}
