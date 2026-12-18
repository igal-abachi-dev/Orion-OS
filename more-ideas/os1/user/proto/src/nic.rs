//! Network cards. Packets move through two single-producer single-consumer
//! rings in shared memory; notifications say "look again".
use core::sync::atomic::{Ordering::SeqCst, fence};
use ostd::Mapping;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub enum Req {
    Info,
    /// Attach [ring memory, notification to signal on receive]; the reply
    /// carries the notification to signal after queueing a transmit.
    Attach,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct Info {
    pub mac: [u8; 6],
    pub link: bool,
}

const SLOTS: u32 = 128;
pub const SLOT: usize = 2048;
const DATA: usize = 4096;
pub const MEM_SIZE: usize = DATA + 2 * SLOTS as usize * SLOT;

/// One direction of the shared area. Indices run freely and wrap; the peer is
/// not trusted, so lengths and distances are always checked.
pub struct Ring {
    base: usize,
    ctl: usize,
}
pub const RX: Ring = Ring { base: DATA, ctl: 0 };
pub const TX: Ring = Ring { base: DATA + SLOTS as usize * SLOT, ctl: 128 };

impl Ring {
    pub fn push(&self, m: &Mapping, frame: &[u8]) -> bool {
        let (head, tail) = (m.r32(self.ctl), m.r32(self.ctl + 64));
        if head.wrapping_sub(tail) >= SLOTS || frame.len() > SLOT - 4 {
            return false;
        }
        let at = self.base + (head % SLOTS) as usize * SLOT;
        m.w32(at, frame.len() as u32);
        m.write(at + 4, frame);
        fence(SeqCst);
        m.w32(self.ctl, head.wrapping_add(1));
        true
    }
    pub fn pop(&self, m: &Mapping, out: &mut [u8; SLOT]) -> Option<usize> {
        let (head, tail) = (m.r32(self.ctl), m.r32(self.ctl + 64));
        if head == tail {
            return None;
        }
        fence(SeqCst);
        let at = self.base + (tail % SLOTS) as usize * SLOT;
        let n = (m.r32(at) as usize).min(SLOT - 4);
        m.read(at + 4, &mut out[..n]);
        fence(SeqCst);
        m.w32(self.ctl + 64, tail.wrapping_add(1));
        Some(n)
    }
    pub fn is_empty(&self, m: &Mapping) -> bool {
        m.r32(self.ctl) == m.r32(self.ctl + 64)
    }
    pub fn is_full(&self, m: &Mapping) -> bool {
        m.r32(self.ctl).wrapping_sub(m.r32(self.ctl + 64)) >= SLOTS
    }
}
