//! Legacy ATA-28 PIO, one sector per command. No arbitrary drive selection.
use crate::io::{input, output, read_word, write_word};
use orion::storage::{Disk, Fault, SECTORS, Sector};
pub struct Ata {
    base: u16,
}
impl Ata {
    pub fn target() -> Result<Self, Fault> {
        Self::probe(0x1f0, b"ORION-SANDBOX")
    }
    pub fn source() -> Result<Self, Fault> {
        Self::probe(0x170, b"ORION-INSTALL")
    }
    fn probe(base: u16, serial: &[u8]) -> Result<Self, Fault> {
        let dev = Self { base };
        output(base + 0x206, 2); // Disable device IRQs.
        dev.command(0, 0xec)?;
        let mut id = dev.receive();
        let count = u32::from_le_bytes(id[120..124].try_into().unwrap());
        for pair in id[20..40].as_chunks_mut::<2>().0 {
            pair.swap(0, 1)
        }
        if count != SECTORS || id[20..40].trim_ascii_end() != serial {
            crate::io::trace("bad serial or capacity");
            return Err(Fault::Unmarked);
        }
        Ok(dev)
    }
    fn wait(&self, drq: bool) -> Result<(), Fault> {
        for _ in 0..10_000_000 {
            let s = input(self.base + 7);
            if s == 0 || s == 0xff {
                crate::io::trace("absent");
                return Err(Fault::Io);
            }
            if s & 0x80 != 0 {
                continue;
            }
            if s & 0x21 != 0 {
                crate::io::trace("device error");
                return Err(Fault::Io);
            }
            if (s & 8 != 0) == drq {
                return Ok(());
            }
        }
        crate::io::trace(if self.base == 0x1f0 {
            "target"
        } else {
            "source"
        });
        crate::io::trace(if input(self.base + 7) & 128 != 0 {
            "busy"
        } else {
            "idle"
        });
        crate::io::trace(if drq { "drq timeout" } else { "ready timeout" });
        Err(Fault::Io)
    }
    fn command(&self, lba: u32, command: u8) -> Result<(), Fault> {
        if lba >= SECTORS {
            return Err(Fault::Io);
        }
        let p = self.base;
        output(p + 6, 0xe0);
        for _ in 0..4 {
            input(p + 0x206);
        }
        self.wait(false)?;
        output(p + 2, 1);
        output(p + 3, lba as u8);
        output(p + 4, (lba >> 8) as u8);
        output(p + 5, (lba >> 16) as u8);
        output(p + 7, command);
        for _ in 0..4 {
            input(p + 0x206);
        }
        self.wait(true)
    }
    fn receive(&self) -> Sector {
        let mut b = [0; 512];
        for word in b.as_chunks_mut::<2>().0 {
            word.copy_from_slice(&read_word(self.base).to_le_bytes())
        }
        b
    }
}
impl Disk for Ata {
    fn read(&mut self, lba: u32) -> Result<Sector, Fault> {
        self.command(lba, 0x20)?;
        Ok(self.receive())
    }
    fn write(&mut self, lba: u32, data: &Sector) -> Result<(), Fault> {
        if self.base != 0x1f0 {
            return Err(Fault::Unmarked);
        }
        self.command(lba, 0x30)?;
        for pair in data.as_chunks::<2>().0 {
            write_word(self.base, u16::from_le_bytes([pair[0], pair[1]]))
        }
        self.wait(false)
    }
    fn flush(&mut self) -> Result<(), Fault> {
        self.wait(false)?;
        output(self.base + 7, 0xe7);
        self.wait(false)
    }
}
