//! Translated PS/2 set 1, US layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(u8),
    Enter,
    Backspace,
    Tab,
    Esc,
    F(u8),
    Arrow(u8),
}
#[derive(Default)]
pub struct Keyboard {
    shift: u8,
    extended: bool,
}
impl Keyboard {
    pub fn feed(&mut self, code: u8) -> Option<Key> {
        if code == 0xe0 {
            self.extended = true;
            return None;
        }
        if core::mem::take(&mut self.extended) {
            return Some(Key::Arrow(match code {
                0x4b => 0,
                0x4d => 1,
                0x48 => 2,
                0x50 => 3,
                _ => return None,
            }));
        }
        let mask = match code & 127 {
            42 => 1,
            54 => 2,
            _ => 0,
        };
        if mask != 0 {
            if code < 128 {
                self.shift |= mask
            } else {
                self.shift &= !mask
            }
            return None;
        }
        match code {
            1 => Some(Key::Esc),
            14 => Some(Key::Backspace),
            15 => Some(Key::Tab),
            28 => Some(Key::Enter),
            57 => Some(Key::Char(b' ')),
            59..=68 => Some(Key::F(code - 58)),
            _ => {
                let keys = if self.shift == 0 {
                    b"  1234567890-=  qwertyuiop[]  asdfghjkl;'\x60 \\zxcvbnm,./"
                } else {
                    b"  !@#$%^&*()_+  QWERTYUIOP{}  ASDFGHJKL:\"\x7e |ZXCVBNM<>?"
                };
                keys.get(code as usize)
                    .copied()
                    .filter(|c| *c != b' ')
                    .map(Key::Char)
            }
        }
    }
}
#[test]
fn shift_and_break() {
    let mut k = Keyboard::default();
    assert_eq!(k.feed(42), None);
    assert_eq!(k.feed(30), Some(Key::Char(b'A')));
    assert_eq!(k.feed(158), None);
    k.feed(170);
    assert_eq!(k.feed(44), Some(Key::Char(b'z')));
}
