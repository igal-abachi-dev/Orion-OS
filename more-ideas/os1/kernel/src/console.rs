//! Kernel messages: serial port, an in-memory log for `dmesg`, and, until the
//! compositor takes the screen, text drawn straight into the framebuffer. The
//! last one is what makes boot problems on a real laptop diagnosable.
use crate::arch::{inb, outb};
use abi::{FbInfo, PHYSMAP};
use alloc::vec::Vec;
use font8x8::{BASIC_FONTS, UnicodeFonts};

const COM1: u16 = 0x3F8;
const RING: usize = 32 * 1024;

pub struct Console {
    serial: bool,
    ring: [u8; RING],
    pos: usize,
    fb: Option<FbInfo>,
    col: u32,
    row: u32,
}

impl Console {
    pub const fn new() -> Console {
        Console { serial: false, ring: [0; RING], pos: 0, fb: None, col: 0, row: 0 }
    }

    pub fn init(&mut self, fb: FbInfo) {
        outb(COM1 + 7, 0x5A); // scratch register: is anything there?
        self.serial = inb(COM1 + 7) == 0x5A;
        if self.serial {
            for (r, v) in [(1, 0), (3, 0x80), (0, 1), (1, 0), (3, 3), (2, 0xC7), (4, 0x0B)] {
                outb(COM1 + r, v);
            }
        }
        self.fb = Some(fb);
        self.clear(0);
    }

    pub fn screen_off(&mut self) {
        self.fb = None;
    }

    pub fn write(&mut self, s: &[u8]) {
        for &b in s {
            self.ring[self.pos % RING] = b;
            self.pos += 1;
            if self.serial {
                let mut spins = 0;
                while inb(COM1 + 5) & 0x20 == 0 && spins < 100_000 {
                    spins += 1;
                }
                outb(COM1, b);
            }
            self.draw(b);
        }
    }

    pub fn read_log(&self, out: &mut Vec<u8>) {
        let from = self.pos.saturating_sub(RING);
        out.extend((from..self.pos).map(|i| self.ring[i % RING]));
    }

    /// Reclaim the screen to report a fatal error.
    pub fn panic_screen(&mut self, fb: FbInfo) {
        self.fb = Some(fb);
        self.clear(0x0060_1010);
    }

    #[allow(unsafe_code)]
    fn px(fb: &FbInfo, x: u32, y: u32, c: u32) {
        if x < fb.width && y < fb.height {
            let off = (y as u64 * fb.stride as u64 + x as u64) * 4;
            if off + 4 <= fb.size {
                // SAFETY: the loader mapped the framebuffer in the physical
                // map and the offset is within its reported size.
                unsafe { ((PHYSMAP + fb.base + off) as *mut u32).write_volatile(c) }
            }
        }
    }

    fn clear(&mut self, c: u32) {
        (self.col, self.row) = (0, 0);
        if let Some(fb) = &self.fb {
            (0..fb.height).for_each(|y| (0..fb.width).for_each(|x| Self::px(fb, x, y, c)));
        }
    }

    fn draw(&mut self, b: u8) {
        let Some(fb) = self.fb else { return };
        let (cols, rows) = (fb.width / 8, fb.height / 16);
        if b == b'\n' || self.col >= cols {
            self.col = 0;
            self.row += 1;
            if self.row >= rows {
                self.row = 0; // wrapping is far cheaper than scrolling VRAM
            }
            (0..16).for_each(|y| (0..fb.width).for_each(|x| Self::px(&fb, x, self.row * 16 + y, 0)));
        }
        if b < b' ' {
            return;
        }
        let g = BASIC_FONTS.get(b as char).unwrap_or([0; 8]);
        for (y, bits) in g.iter().enumerate() {
            for x in (0..8).filter(|x| bits >> x & 1 != 0) {
                let (px, py) = (self.col * 8 + x, self.row * 16 + y as u32 * 2);
                Self::px(&fb, px, py, 0x00B0_C4DE);
                Self::px(&fb, px, py + 1, 0x00B0_C4DE);
            }
        }
        self.col += 1;
    }
}
