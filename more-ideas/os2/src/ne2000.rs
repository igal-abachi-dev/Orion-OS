//! NE2000 packet RAM. The NIC moves bytes through an I/O port, never into
//! guest RAM by bus mastering. One transmit slot and a polled receive ring.
use crate::io::{input, output};
const BASE: u16 = 0x300;
const TX: u8 = 0x40;
const START: u8 = 0x46;
const STOP: u8 = 0x80;
fn out(reg: u16, val: u8) {
    output(BASE + reg, val)
}
fn get(reg: u16) -> u8 {
    input(BASE + reg)
}
pub struct Nic {
    next: u8,
}
impl Nic {
    pub fn init() -> Option<Self> {
        out(31, get(31));
        if get(7) & 0x80 == 0 {
            return None;
        }
        out(0, 0x21); // stop, page zero
        out(14, 0x48); // byte transfers
        out(10, 0);
        out(11, 0);
        out(12, 0x20);
        out(13, 2);
        out(1, START);
        out(2, STOP);
        out(3, START);
        out(7, 0xff);
        out(15, 0);
        out(0, 0x61);
        for (i, b) in orion::agent::GUEST.iter().enumerate() {
            out(1 + i as u16, *b)
        }
        out(7, START + 1);
        out(0, 0x22);
        out(13, 0);
        out(12, 4);
        Some(Self { next: START + 1 })
    }
    fn transfer(page: u8, offset: u8, len: usize, cmd: u8) {
        out(0, 0x22);
        out(7, 0x40);
        out(8, offset);
        out(9, page);
        out(10, len as u8);
        out(11, (len >> 8) as u8);
        out(0, cmd);
    }
    pub fn send(&mut self, data: &[u8]) -> bool {
        if data.len() > 1514 {
            return false;
        }
        let len = data.len().max(60);
        Self::transfer(TX, 0, len, 0x12);
        for i in 0..len {
            out(16, data.get(i).copied().unwrap_or(0))
        }
        out(4, TX);
        out(5, len as u8);
        out(6, (len >> 8) as u8);
        out(0, 0x26);
        true
    }
    pub fn poll(&mut self, buf: &mut [u8]) -> Option<usize> {
        out(0, 0x62);
        let current = get(7);
        out(0, 0x22);
        if current == self.next {
            return None;
        }
        Self::transfer(self.next, 0, 4, 0x0a);
        let ok = get(16) & 1 != 0;
        let next = get(16);
        let size = (u16::from_le_bytes([get(16), get(16)]) as usize).saturating_sub(4);
        let valid = (START..STOP).contains(&next) && next != self.next;
        let packet = if valid && ok && (14..=buf.len()).contains(&size) {
            Self::transfer(self.next, 4, size, 0x0a);
            for b in &mut buf[..size] {
                *b = get(16)
            }
            Some(size)
        } else {
            None
        };
        self.next = if valid { next } else { current };
        out(
            3,
            if self.next == START {
                STOP - 1
            } else {
                self.next - 1
            },
        );
        out(7, 0xff);
        packet
    }
}
