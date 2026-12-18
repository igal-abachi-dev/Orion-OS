//! Orion's look: a software canvas, pre-rendered fonts and a small
//! immediate-mode widget kit. Pure computation, so it is tested on the host.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod canvas;
pub mod font;
pub mod icons;
pub mod theme;
mod widgets;

pub use canvas::{Canvas, Color, Rect, alpha, blend, corner, isqrt, mix, rect, rgb};
pub use font::{Face, Fonts};
pub use widgets::{Button, Input, Key, Scroll, TextEdit, Ui, code};

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::String, vec, vec::Vec};

    #[test]
    fn blending_is_exact_at_the_ends() {
        for (d, s) in [(0xFF12_3456, 0xFFAB_CDEF), (0xFF00_0000, 0xFFFF_FFFF), (0xFFFF_FFFF, 0xFF00_0000)] {
            assert_eq!(blend(d, s, 0), d);
            assert_eq!(blend(d, s, 255), s);
            let half = blend(d, s, 128);
            for sh in [0, 8, 16] {
                let (a, b, m) = ((d >> sh & 255) as i32, (s >> sh & 255) as i32, (half >> sh & 255) as i32);
                assert!((m - (a + b) / 2).abs() <= 2, "{a} {b} {m}");
            }
        }
    }

    #[test]
    fn drawing_never_leaves_the_clip() {
        let mut c = Canvas::new(40, 30);
        let clip = rect(10, 5, 12, 9);
        c.px.fill(0xFF00_0000);
        c.clipped(clip, |c| {
            c.fill(rect(-100, -100, 1000, 1000), rgb(0xFFFFFF));
            c.rrect(rect(-5, -5, 60, 60), 9, rgb(0xFF0000));
            c.shadow(rect(8, 8, 20, 10), 4, 12, 200);
            c.line((-50, -3), (90, 70), 5, rgb(0x00FF00));
            c.rborder(rect(0, 0, 40, 30), 8, rgb(0x0000FF));
        });
        for y in 0..30 {
            for x in 0..40 {
                if !clip.contains(x, y) {
                    assert_eq!(c.px[(y * 40 + x) as usize], 0xFF00_0000, "{x},{y}");
                }
            }
        }
    }

    /// A one-face font in which every letter is 10 px wide.
    fn font() -> Vec<u8> {
        let glyphs: Vec<font::Glyph> = (' '..='~')
            .map(|ch| font::Glyph { ch, x: 0, y: -8, w: 0, h: 0, advance: 640, data: vec![] })
            .collect();
        font::encode(&(0..Face::ALL.len()).map(|_| font::FaceData { ascent: 10, line: 14, glyphs: glyphs.clone() }).collect::<Vec<_>>())
    }

    #[test]
    fn wrapping() {
        let raw = font();
        let f = Fonts::new(&raw).unwrap();
        let w = |s: &'static str, width| f.wrap(Face::Body, s, width).into_iter().map(|r| &s[r]).collect::<Vec<_>>();
        assert_eq!(w("hello big world", 100), ["hello big ", "world"]);
        assert_eq!(w("a\n\nb", 100), ["a", "", "b"]);
        assert_eq!(w("abcdefghijklmnop", 100), ["abcdefghij", "klmnop"]);
        assert_eq!(w("", 100), [""]);
        assert_eq!(f.width(Face::Body, "abc"), 30);
        assert_eq!(w("één twéé drie", 60), ["één ", "twéé ", "drie"], "cuts only at character boundaries");
    }

    #[test]
    fn editing_text() {
        let mut e = TextEdit::default();
        let key = |e: &mut TextEdit, code, ch, ctrl| e.key(&Key { code, ch, ctrl, shift: false, alt: false });
        "héllo".chars().for_each(|c| drop(key(&mut e, 0, Some(c), false)));
        assert_eq!((e.text.as_str(), e.at), ("héllo", 6));
        (0..4).for_each(|_| drop(key(&mut e, code::LEFT, None, false)));
        key(&mut e, code::BACKSPACE, Some('\x08'), false);
        assert_eq!((e.text.as_str(), e.at), ("éllo", 0));
        key(&mut e, code::DELETE, None, false);
        assert_eq!(e.text, "llo");
        key(&mut e, code::END, None, false);
        key(&mut e, 0x18, Some('u'), true);
        assert_eq!(e.text, String::new(), "Ctrl+U clears the line");
    }
}
