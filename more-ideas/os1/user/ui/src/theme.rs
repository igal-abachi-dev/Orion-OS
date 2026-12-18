//! Colours and measures. Named after their job, not their hue.
use crate::canvas::{Color, rgb};

/// Window and screen backgrounds.
pub const SPACE: Color = rgb(0x070A14);
pub const PANEL: Color = rgb(0x111626);
pub const WINDOW: Color = rgb(0x0D111E);
pub const TITLEBAR: Color = rgb(0x151B2E);
pub const RAISED: Color = rgb(0x1E2640);
pub const RAISED_HI: Color = rgb(0x2A3456);
pub const FIELD: Color = rgb(0x090C17);
pub const LINE: Color = rgb(0x28314F);

pub const TEXT: Color = rgb(0xE6EBFA);
pub const DIM: Color = rgb(0x97A3C6);
pub const FAINT: Color = rgb(0x5D688C);
/// Text on accent-coloured surfaces.
pub const INK: Color = rgb(0x0A0E1C);

/// Rigel: the blue of primary actions and focus.
pub const ACCENT: Color = rgb(0x86A8FF);
pub const ACCENT_HI: Color = rgb(0xA6C0FF);
/// Betelgeuse: the orange of the assistant and of attention.
pub const WARM: Color = rgb(0xFF9D6C);
pub const GOOD: Color = rgb(0x62D9A4);
pub const DANGER: Color = rgb(0xFF6F80);

pub const RADIUS: i32 = 8;
