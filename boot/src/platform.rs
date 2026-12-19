//! Copies of physical resource descriptors. The caller reserves parked CPU
//! records and all module storage for the lifetime of these descriptors.
use crate::{Framebuffer, Region};
pub const MAX_CPUS: usize = 64;
pub const MAX_MODULES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Acpi,
    Fdt,
}
pub fn classify(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(b"RSD PTR ") {
        Some(Kind::Acpi)
    } else if bytes.starts_with(&0xd00dfeed_u32.to_be_bytes()) {
        Some(Kind::Fdt)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Capacity,
    Range,
    DuplicateCpu,
    Display,
    Table,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cpu {
    pub hardware_id: u32,
    pub processor_id: u32,
    pub record: Region,
}

#[derive(Clone, Copy, Default)]
pub struct Module {
    pub memory: Region,
    pub available: u64,
}

pub struct Platform {
    modules: [Region; MAX_MODULES],
    module_count: usize,
    cpus: [Cpu; MAX_CPUS],
    cpu_count: usize,
    pub display: Option<Framebuffer>,
    pub table: Option<(Kind, Region)>,
}
impl Platform {
    pub fn modules(&self) -> &[Region] {
        &self.modules[..self.module_count]
    }
    pub fn cpus(&self) -> &[Cpu] {
        &self.cpus[..self.cpu_count]
    }
    pub fn copy(
        modules: &[Module],
        cpus: &[Cpu],
        display: Option<Framebuffer>,
        table: Option<(Region, &[u8])>,
    ) -> Result<Self, Error> {
        if modules.len() > MAX_MODULES || cpus.len() > MAX_CPUS {
            return Err(Error::Capacity);
        }
        let mut p = Self {
            modules: [Region::default(); MAX_MODULES],
            module_count: modules.len(),
            cpus: [Cpu::default(); MAX_CPUS],
            cpu_count: cpus.len(),
            display,
            table: None,
        };
        for (dst, m) in p.modules.iter_mut().zip(modules) {
            if m.memory.end().is_err() || m.memory.bytes > m.available {
                return Err(Error::Range);
            }
            *dst = m.memory;
        }
        for (i, c) in cpus.iter().enumerate() {
            if c.record.end().is_err() || c.record.bytes < 32 || !c.record.base.0.is_multiple_of(8)
            {
                return Err(Error::Range);
            }
            if cpus[..i].iter().any(|other| {
                other.hardware_id == c.hardware_id
                    || other.processor_id == c.processor_id
                    || (other.record.base.0 < c.record.base.0 + c.record.bytes
                        && c.record.base.0 < other.record.base.0 + other.record.bytes)
            }) {
                return Err(Error::DuplicateCpu);
            }
            p.cpus[i] = *c;
        }
        if let Some(f) = display {
            f.validate()?;
        }
        if let Some((r, bytes)) = table {
            let kind = classify(bytes).ok_or(Error::Table)?;
            if r.end().is_err()
                || r.bytes != bytes.len() as u64
                || r.bytes
                    < match kind {
                        Kind::Acpi => 20,
                        Kind::Fdt => 40,
                    }
            {
                return Err(Error::Table);
            }
            p.table = Some((kind, r));
        }
        Ok(p)
    }
}
impl Framebuffer {
    pub fn validate(&self) -> Result<(), Error> {
        let len = self
            .pitch
            .checked_mul(self.height.into())
            .ok_or(Error::Display)?;
        if !matches!(self.bpp, 16 | 24 | 32)
            || self.width == 0
            || self.height == 0
            || self.reserved != 0
            || self.pitch < u64::from(self.width) * u64::from(self.bpp / 8)
            || self.memory.end().is_err()
            || len > self.memory.bytes
        {
            return Err(Error::Display);
        }
        let mut used = 0;
        for c in self.channels.as_chunks::<2>().0 {
            if !(1..=8).contains(&c[0]) || c[1] > self.bpp - c[0] {
                return Err(Error::Display);
            }
            let bits = ((1u32 << c[0]) - 1) << c[1];
            if used & bits != 0 {
                return Err(Error::Display);
            }
            used |= bits;
        }
        Ok(())
    }
}
