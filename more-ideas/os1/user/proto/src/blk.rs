//! Block devices. The client shares one memory object with the driver and the
//! device transfers straight into it; requests only carry offsets.
use alloc::{string::String, vec};
use ostd::{Client, Error, Mapping, Mem, Result};
use serde::{Deserialize, Serialize};

pub const BUF: usize = 1 << 20;

#[derive(Serialize, Deserialize)]
pub enum Req {
    Info,
    /// Attach the shared buffer (a memory capability travels alongside).
    Attach,
    Io { write: bool, lba: u64, sectors: u32, offset: u64 },
    Flush,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Info {
    /// In 512-byte units.
    pub sectors: u64,
    pub model: String,
}

pub struct Disk {
    c: Client,
    pub info: Info,
    buf: Mapping,
}

impl Disk {
    pub fn attach(c: Client) -> Result<Disk> {
        let info = c.call(&Req::Info)?;
        let mem = Mem::new(BUF as u64)?;
        let buf = mem.map()?;
        c.call_with::<_, ()>(&Req::Attach, vec![mem.0])?;
        Ok(Disk { c, info, buf })
    }
    pub fn flush(&self) -> Result<()> {
        self.c.call(&Req::Flush)
    }
    fn io(&self, write: bool, lba: u64, bytes: usize) -> Result<()> {
        self.c.call(&Req::Io { write, lba, sectors: (bytes / disk::SECTOR) as u32, offset: 0 })
    }
}

impl disk::Dev for Disk {
    type Err = Error;
    fn sectors(&self) -> u64 {
        self.info.sectors
    }
    fn read(&mut self, lba: u64, out: &mut [u8]) -> Result<()> {
        for (i, c) in out.chunks_mut(BUF).enumerate() {
            self.io(false, lba + (i * BUF / disk::SECTOR) as u64, c.len())?;
            self.buf.read(0, c);
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        for (i, c) in data.chunks(BUF).enumerate() {
            self.buf.write(0, c);
            self.io(true, lba + (i * BUF / disk::SECTOR) as u64, c.len())?;
        }
        Ok(())
    }
}

/// A partition (or whole disk) as a home for OrionFS.
pub struct Volume {
    pub disk: Disk,
    pub first: u64,
    /// In sectors.
    pub len: u64,
}
const PER_BLOCK: u64 = (ofs::BLOCK / disk::SECTOR) as u64;

impl ofs::Disk for Volume {
    fn blocks(&self) -> u64 {
        self.len / PER_BLOCK
    }
    fn read(&mut self, b: u64, buf: &mut [u8]) -> ofs::Result<()> {
        disk::Dev::read(&mut self.disk, self.first + b * PER_BLOCK, buf).map_err(|_| ofs::Error::Io)
    }
    fn write(&mut self, b: u64, buf: &[u8]) -> ofs::Result<()> {
        disk::Dev::write(&mut self.disk, self.first + b * PER_BLOCK, buf).map_err(|_| ofs::Error::Io)
    }
    fn flush(&mut self) -> ofs::Result<()> {
        Disk::flush(&self.disk).map_err(|_| ofs::Error::Io)
    }
}
