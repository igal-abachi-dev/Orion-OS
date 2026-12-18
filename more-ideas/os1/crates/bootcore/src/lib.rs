//! Boot-time logic shared by the loader, the kernel, user-space process
//! loading and the host tools: ELF parsing, the boot file-system archive, ACPI
//! table parsing and construction of the kernel's first page tables.
//!
//! All of it is safe, allocation-free code that can be unit tested on a host.
#![no_std]
#![forbid(unsafe_code)]

pub mod acpi;
pub mod bootfs;
pub mod elf;
pub mod paging;

pub(crate) fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
pub(crate) fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
pub(crate) fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{collections::BTreeMap, vec, vec::Vec};

    #[test]
    fn bootfs_round_trip() {
        let files: [(&str, &[u8]); 3] = [("init", b"abc"), ("empty", b""), ("big", &[7; 9000])];
        let mut img = vec![0u8; bootfs::image_size(files.iter().map(|f| f.1.len()))];
        bootfs::write(&mut img, &files).unwrap();
        let b = bootfs::BootFs::new(&img).unwrap();
        for (n, d) in files {
            assert_eq!(b.find(n), Some(d));
        }
        assert_eq!(b.find("nope"), None);
        assert_eq!(b.iter().count(), 3);
        assert!(bootfs::BootFs::new(&img[..100]).is_none_or(|b| b.find("big").is_none()));
    }

    struct Mem(BTreeMap<u64, u64>, u64);
    impl paging::TableMem for Mem {
        fn alloc(&mut self) -> Option<u64> {
            self.1 += 4096;
            Some(self.1)
        }
        fn read(&self, pa: u64) -> u64 {
            self.0.get(&pa).copied().unwrap_or(0)
        }
        fn write(&mut self, pa: u64, v: u64) {
            self.0.insert(pa, v);
        }
    }

    #[test]
    fn page_tables_translate() {
        let mut m = Mem(BTreeMap::new(), 0x100_0000);
        let root = paging::TableMem::alloc(&mut m).unwrap();
        paging::map_4k(&mut m, root, abi::KERNEL_BASE, 0x5000, paging::P | paging::G).unwrap();
        paging::map_physmap(&mut m, root, 5 << 30).unwrap();
        let t = |va| paging::translate(&m, root, va);
        assert_eq!(t(abi::KERNEL_BASE + 5), Some(0x5005));
        assert_eq!(t(abi::PHYSMAP + (4 << 30) + 0x12345), Some((4 << 30) + 0x12345));
        assert_eq!(t(0x1234567), Some(0x1234567), "identity alias for the hand-off");
        assert_eq!(t(abi::KERNEL_BASE + 0x1000), None);
    }

    #[test]
    fn acpi_tables() {
        let mut ram = vec![0u8; 0x4000];
        let mut put = |at: usize, b: &[u8]| ram[at..at + b.len()].copy_from_slice(b);
        put(0x100, b"RSD PTR ");
        put(0x10F, &[2]);
        put(0x118, &0x200u64.to_le_bytes());
        let table = |sig: &[u8; 4], body: &[u8]| {
            let mut t = Vec::from(&sig[..]);
            t.extend(((36 + body.len()) as u32).to_le_bytes());
            t.resize(36, 0);
            t.extend(body);
            t
        };
        let mut xsdt = vec![];
        for p in [0x1000u64, 0x2000, 0x3000] {
            xsdt.extend(p.to_le_bytes());
        }
        put(0x200, &table(b"XSDT", &xsdt));
        let mut madt = vec![0, 0, 0xE0, 0xFE, 1, 0, 0, 0];
        madt.extend([0, 8, 0, 3, 1, 0, 0, 0]); // LAPIC id 3, enabled
        madt.extend([1, 12, 0, 0, 0, 0, 0xC0, 0xFE, 0, 0, 0, 0]); // I/O APIC
        madt.extend([2, 10, 0, 9, 9, 0, 0, 0, 0xF, 0]); // IRQ9 level, active low
        put(0x1000, &table(b"APIC", &madt));
        let mut fadt = vec![0u8; 120];
        fadt[4..8].copy_from_slice(&0x3800u32.to_le_bytes());
        fadt[28..32].copy_from_slice(&0x604u32.to_le_bytes());
        put(0x2000, &table(b"FACP", &fadt));
        let mut mcfg = vec![0u8; 8];
        mcfg.extend(0xB000_0000u64.to_le_bytes());
        mcfg.extend([0, 0, 0, 255, 0, 0, 0, 0]);
        put(0x3000, &table(b"MCFG", &mcfg));
        put(0x3800, &table(b"DSDT", b"xx\x08_S5_\x12\x06\x04\x0A\x05\x0A\x07xx"));

        let a = acpi::parse(0x100, &mut |pa, b| b.copy_from_slice(&ram[pa as usize..pa as usize + b.len()])).unwrap();
        assert_eq!((a.lapic, a.n_cpus, a.cpu_apic[0]), (0xFEE0_0000, 1, 3));
        assert_eq!(a.ioapics[0].addr, 0xFEC0_0000);
        assert_eq!((a.overrides[0].isa, a.overrides[0].gsi, a.overrides[0].flags), (9, 9, 0x8000_0003));
        assert_eq!((a.ecam_base, a.ecam_bus_end), (0xB000_0000, 255));
        assert_eq!((a.pm1a_cnt, a.s5a, a.s5b), (0x604, 5, 7));
    }
}
