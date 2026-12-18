//! Disk layout: GPT partition tables and a small FAT32 implementation.
//!
//! Shared by the host image builder and the installer inside the OS, so an
//! installed disk and the USB stick it came from are made by the same code.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod fat;
pub mod gpt;

pub const SECTOR: usize = 512;

/// Whole-sector access to a disk or partition.
pub trait Dev {
    type Err: core::fmt::Debug;
    fn sectors(&self) -> u64;
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Self::Err>;
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Self::Err>;
}

/// A window onto part of another device.
pub struct Part<'a, D> {
    pub dev: &'a mut D,
    pub first: u64,
    pub len: u64,
}
impl<D: Dev> Dev for Part<'_, D> {
    type Err = D::Err;
    fn sectors(&self) -> u64 {
        self.len
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), D::Err> {
        assert!(lba + (buf.len() / SECTOR) as u64 <= self.len);
        self.dev.read(self.first + lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), D::Err> {
        assert!(lba + (buf.len() / SECTOR) as u64 <= self.len);
        self.dev.write(self.first + lba, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};

    struct Ram(Vec<u8>);
    impl Dev for Ram {
        type Err = ();
        fn sectors(&self) -> u64 {
            (self.0.len() / SECTOR) as u64
        }
        fn read(&mut self, l: u64, b: &mut [u8]) -> Result<(), ()> {
            let a = l as usize * SECTOR;
            b.copy_from_slice(&self.0[a..a + b.len()]);
            Ok(())
        }
        fn write(&mut self, l: u64, b: &[u8]) -> Result<(), ()> {
            let a = l as usize * SECTOR;
            self.0[a..a + b.len()].copy_from_slice(b);
            Ok(())
        }
    }

    #[test]
    fn crc_known_answer() {
        assert_eq!(gpt::crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn gpt_and_fat_round_trip() {
        let mut d = Ram(vec![0xAA; 80 << 20]);
        let n = d.sectors();
        let parts = [
            gpt::Partition { kind: gpt::ESP, id: [1; 16], first: 2048, last: 2048 + (64 << 11) - 1, name: "ESP".into() },
            gpt::Partition { kind: gpt::ORION, id: [2; 16], first: 2048 + (64 << 11), last: n - 34, name: "Orion".into() },
        ];
        gpt::write(&mut d, [9; 16], &parts).unwrap();
        let got = gpt::read(&mut d).unwrap().unwrap();
        assert_eq!(got, parts);

        let big: Vec<u8> = (0..1_000_003u32).map(|i| (i * 7 >> 3) as u8).collect();
        let files: [(&str, &[u8]); 4] =
            [("EFI/BOOT/BOOTX64.EFI", &big), ("ORION/KERNEL.ELF", b"kernel"), ("ORION/EMPTY.TXT", b""), ("ORION/ORION.CFG", b"a=b")];
        let mut p = Part { dev: &mut d, first: got[0].first, len: got[0].last - got[0].first + 1 };
        fat::format(&mut p, 0x1234_5678, &files).unwrap();
        for (name, data) in files {
            assert_eq!(fat::read_file(&mut p, name).unwrap().as_deref(), Some(data), "{name}");
        }
        assert_eq!(fat::read_file(&mut p, "ORION/NOPE").unwrap(), None);
        assert!(gpt::read(&mut d).unwrap().is_some(), "FAT stayed inside its partition");
    }

    #[test]
    fn damaged_primary_header_is_rejected_not_trusted() {
        let mut d = Ram(vec![0; 4 << 20]);
        gpt::write(&mut d, [9; 16], &[]).unwrap();
        d.0[SECTOR + 40] ^= 1;
        assert_eq!(gpt::read(&mut d).unwrap().map(|p| p.len()), Some(0), "backup header used");
        let end = d.0.len() - SECTOR;
        d.0[end] ^= 1;
        assert_eq!(gpt::read(&mut d).unwrap(), None);
    }
}
