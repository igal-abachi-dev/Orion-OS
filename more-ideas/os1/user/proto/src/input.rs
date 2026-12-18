//! Raw input from drivers to the compositor. Keys are USB HID usage codes, so
//! every keyboard driver speaks the same language.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Key { code: u8, down: bool },
    Move { dx: i32, dy: i32 },
    /// Absolute position, 0..=32767 on each axis.
    Abs { x: u16, y: u16 },
    Buttons(u8),
    Wheel(i32),
}

/// HID usage codes used by name elsewhere.
pub mod key {
    pub const A: u8 = 0x04;
    pub const ENTER: u8 = 0x28;
    pub const ESC: u8 = 0x29;
    pub const BACKSPACE: u8 = 0x2A;
    pub const TAB: u8 = 0x2B;
    pub const SPACE: u8 = 0x2C;
    pub const CAPS: u8 = 0x39;
    pub const F1: u8 = 0x3A;
    pub const HOME: u8 = 0x4A;
    pub const PGUP: u8 = 0x4B;
    pub const DELETE: u8 = 0x4C;
    pub const END: u8 = 0x4D;
    pub const PGDN: u8 = 0x4E;
    pub const RIGHT: u8 = 0x4F;
    pub const LEFT: u8 = 0x50;
    pub const DOWN: u8 = 0x51;
    pub const UP: u8 = 0x52;
    pub const LCTRL: u8 = 0xE0;
    pub const LSHIFT: u8 = 0xE1;
    pub const LALT: u8 = 0xE2;
    pub const LSUPER: u8 = 0xE3;
    pub const RCTRL: u8 = 0xE4;
    pub const RSHIFT: u8 = 0xE5;
    pub const RALT: u8 = 0xE6;
    pub const RSUPER: u8 = 0xE7;
}

/// US layout: character for a key, given shift state.
pub fn to_char(code: u8, shift: bool) -> Option<char> {
    const LOWER: &[u8; 53] = b"abcdefghijklmnopqrstuvwxyz1234567890\n\x1b\x08\t -=[]\\\\;'`,./";
    const UPPER: &[u8; 53] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ!@#$%^&*()\n\x1b\x08\t _+{}||:\"~<>?";
    match code {
        0x04..=0x38 => Some((if shift { UPPER } else { LOWER })[code as usize - 4] as char),
        // Keypad
        0x54..=0x58 => Some(b"/*-+\n"[code as usize - 0x54] as char),
        0x59..=0x63 => Some(b"1234567890."[code as usize - 0x59] as char),
        _ => None,
    }
}
