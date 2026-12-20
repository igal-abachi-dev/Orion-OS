use super::{Error, Subject, Syscall};

/// Fixed little-endian record v1. Kind 1 means a rejected syscall.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Record {
    pub build: u64,
    pub cpu: u16,
    pub tick: u64,
    pub subject: Subject,
    pub operation: Option<Syscall>,
    pub reason: Error,
}
const HEADER: [u8; 2] = [1, 1];
const UNKNOWN: u16 = u16::MAX;
impl Record {
    pub(super) fn encode(self) -> [u8; 32] {
        let mut out = [0; 32];
        out[..2].copy_from_slice(&HEADER);
        out[2..4].copy_from_slice(&self.cpu.to_le_bytes());
        out[4..6].copy_from_slice(&self.operation.map_or(UNKNOWN, |op| op as u16).to_le_bytes());
        out[6..8].copy_from_slice(&(self.reason as u16).to_le_bytes());
        out[8..16].copy_from_slice(&self.build.to_le_bytes());
        out[16..24].copy_from_slice(&self.tick.to_le_bytes());
        out[24..].copy_from_slice(&self.subject.0.to_le_bytes());
        out
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 32 || bytes[..2] != HEADER {
            return None;
        }
        let raw = u16::from_le_bytes(bytes[4..6].try_into().ok()?);
        let operation = if raw == UNKNOWN {
            None
        } else {
            Some(Syscall::try_from(u64::from(raw)).ok()?)
        };
        Some(Self {
            cpu: u16::from_le_bytes(bytes[2..4].try_into().ok()?),
            operation,
            reason: Error::try_from(u64::from(u16::from_le_bytes(bytes[6..8].try_into().ok()?)))
                .ok()?,
            build: u64::from_le_bytes(bytes[8..16].try_into().ok()?),
            tick: u64::from_le_bytes(bytes[16..24].try_into().ok()?),
            subject: Subject(u64::from_le_bytes(bytes[24..].try_into().ok()?)),
        })
    }
}
