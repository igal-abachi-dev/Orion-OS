//! System information and power control, served by `init`, the only holder of
//! the corresponding kernel rights.
use alloc::{string::String, vec::Vec};
use ostd::{Client, Result};
use serde::{Deserialize, Serialize};

/// Registry classes of the `sys` service.
pub const CLASS_INFO: u16 = 1;
pub const CLASS_POWER: u16 = 2;

#[derive(Serialize, Deserialize)]
pub enum Req {
    Procs,
    Memory,
    Log,
    /// Needs [`CLASS_POWER`].
    Power { reboot: bool },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProcInfo {
    pub id: u32,
    pub name: String,
    pub prio: u32,
    pub kib: u64,
    pub handles: u32,
    pub cpu_ns: u64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct Memory {
    pub total_kib: u64,
    pub free_kib: u64,
    pub uptime_ns: u64,
    pub idle_ns: u64,
}

pub struct Sys(pub Client);
impl Sys {
    pub fn procs(&self) -> Result<Vec<ProcInfo>> {
        self.0.call(&Req::Procs)
    }
    pub fn memory(&self) -> Result<Memory> {
        self.0.call(&Req::Memory)
    }
    pub fn log(&self) -> Result<String> {
        self.0.call(&Req::Log)
    }
    pub fn power(&self, reboot: bool) -> Result<()> {
        self.0.call(&Req::Power { reboot })
    }
}
