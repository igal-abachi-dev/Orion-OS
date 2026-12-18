//! Immediate-mode widgets: the application redraws from its own state and asks
//! "was this clicked?" as it goes. There is no widget tree to keep in sync.
use crate::canvas::{Canvas, Color, Rect, alpha, rect, rgb};
use crate::font::{Face, Fonts};
use crate::theme::*;
use alloc::{string::String, vec::Vec};

/// Key codes widgets care about (USB HID usages).
pub mod code {
    pub const ENTER: u8 = 0x28;
    pub const ESC: u8 = 0x29;
    pub const BACKSPACE: u8 = 0x2A;
    pub const TAB: u8 = 0x2B;
    pub const HOME: u8 = 0x4A;
    pub const PGUP: u8 = 0x4B;
    pub const DELETE: u8 = 0x4C;
    pub const END: u8 = 0x4D;
    pub const PGDN: u8 = 0x4E;
    pub const RIGHT: u8 = 0x4F;
    pub const LEFT: u8 = 0x50;
    pub const DOWN: u8 = 0x51;
    pub const UP: u8 = 0x52;
}

#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub code: u8,
    pub ch: Option<char>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Everything that happened since the last frame.
#[derive(Default, Clone)]
pub struct Input {
    pub mouse: (i32, i32),
    pub down: bool,
    /// Where a click (press and release) began and ended.
    pub press: Option<(i32, i32)>,
    pub click: Option<((i32, i32), (i32, i32))>,
    pub wheel: i32,
    pub keys: Vec<Key>,
}

/// A single line of editable text.
#[derive(Default, Clone)]
pub struct TextEdit {
    pub text: String,
    /// Byte offset of the caret.
    pub at: usize,
}
impl TextEdit {
    pub fn new(s: &str) -> TextEdit {
        TextEdit { text: s.into(), at: s.len() }
    }
    fn prev(&self) -> usize {
        self.text[..self.at].char_indices().next_back().map_or(0, |c| c.0)
    }
    fn next(&self) -> usize {
        self.text[self.at..].chars().next().map_or(self.at, |c| self.at + c.len_utf8())
    }
    pub fn insert(&mut self, s: &str) {
        self.text.insert_str(self.at, s);
        self.at += s.len();
    }
    pub fn take(&mut self) -> String {
        self.at = 0;
        core::mem::take(&mut self.text)
    }
    /// Apply a key; returns whether it was used.
    pub fn key(&mut self, k: &Key) -> bool {
        match (k.code, k.ch) {
            (code::LEFT, _) => self.at = self.prev(),
            (code::RIGHT, _) => self.at = self.next(),
            (code::HOME, _) | (_, Some('a')) if k.code == code::HOME || k.ctrl => self.at = 0,
            (code::END, _) | (_, Some('e')) if k.code == code::END || k.ctrl => self.at = self.text.len(),
            (_, Some('u')) if k.ctrl => drop(self.take()),
            (code::BACKSPACE, _) if self.at > 0 => {
                self.at = self.prev();
                self.text.remove(self.at);
            }
            (code::DELETE, _) if self.at < self.text.len() => drop(self.text.remove(self.at)),
            (_, Some(c)) if !k.ctrl && !k.alt && !c.is_control() => {
                self.text.insert(self.at, c);
                self.at += c.len_utf8();
            }
            _ => return false,
        }
        true
    }
}

/// Scroll position of a view whose content is taller than itself.
#[derive(Default, Clone, Copy)]
pub struct Scroll {
    pub y: i32,
    /// Keep showing the end while content grows.
    pub stick: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Button {
    Primary,
    Normal,
    Quiet,
    Danger,
}

/// One frame: where to draw, and what the user did.
pub struct Ui<'a> {
    pub c: &'a mut Canvas,
    pub f: Fonts<'a>,
    pub input: Input,
    /// Index of the focused text field, counted in drawing order.
    pub focus: &'a mut usize,
    fields: usize,
    /// Whether the window has keyboard focus (draws the caret).
    pub active: bool,
    pub hot: bool,
}

impl<'a> Ui<'a> {
    pub fn new(c: &'a mut Canvas, f: Fonts<'a>, input: Input, focus: &'a mut usize, active: bool) -> Ui<'a> {
        Ui { c, f, input, focus, fields: 0, active, hot: false }
    }
    /// Handle Tab; call once everything has been drawn.
    pub fn finish(&mut self) {
        if self.fields > 0 {
            for k in self.input.keys.iter().filter(|k| k.code == code::TAB && !k.alt) {
                let n = self.fields;
                *self.focus = if k.shift { (*self.focus + n - 1) % n } else { (*self.focus + 1) % n };
            }
        }
    }

    pub fn hover(&self, r: Rect) -> bool {
        r.contains(self.input.mouse.0, self.input.mouse.1)
    }
    /// A press and release that both fall inside `r`.
    pub fn clicked(&self, r: Rect) -> bool {
        self.input.click.is_some_and(|(a, b)| r.contains(a.0, a.1) && r.contains(b.0, b.1))
    }
    pub fn held(&self, r: Rect) -> bool {
        self.input.down && self.input.press.is_some_and(|p| r.contains(p.0, p.1))
    }
    pub fn pressed(&self, c: u8) -> bool {
        self.input.keys.iter().any(|k| k.code == c)
    }
    pub fn shortcut(&self, ch: char) -> bool {
        self.input.keys.iter().any(|k| k.ctrl && k.ch.is_some_and(|c| c.eq_ignore_ascii_case(&ch)))
    }

    // ----- text --------------------------------------------------------------

    pub fn text(&mut self, f: Face, x: i32, y: i32, s: &str, c: Color) -> i32 {
        self.f.draw(self.c, f, x, y, s, c)
    }
    /// Text centred in a rectangle, shortened if necessary.
    pub fn centered(&mut self, f: Face, r: Rect, s: &str, c: Color) {
        let t = self.f.fit(f, s, r.w);
        let x = r.x + (r.w - self.f.width(f, &t)) / 2;
        self.text(f, x, r.y + (r.h - self.f.line(f)) / 2, &t, c);
    }
    /// Left aligned, vertically centred.
    pub fn label(&mut self, f: Face, r: Rect, s: &str, c: Color) {
        let t = self.f.fit(f, s, r.w);
        self.text(f, r.x, r.y + (r.h - self.f.line(f)) / 2, &t, c);
    }
    /// Wrapped text; returns the height used.
    pub fn paragraph(&mut self, f: Face, r: Rect, s: &str, c: Color) -> i32 {
        let line = self.f.line(f);
        let mut y = r.y;
        for l in self.f.wrap(f, s, r.w) {
            self.text(f, r.x, y, &s[l], c);
            y += line;
        }
        y - r.y
    }

    // ----- controls ------------------------------------------------------------

    pub fn button(&mut self, r: Rect, label: &str, kind: Button) -> bool {
        self.button_if(r, label, kind, true)
    }
    pub fn button_if(&mut self, r: Rect, label: &str, kind: Button, enabled: bool) -> bool {
        let (hover, held) = (enabled && self.hover(r), enabled && self.held(r));
        let (bg, fg) = match kind {
            Button::Primary => (if hover { ACCENT_HI } else { ACCENT }, INK),
            Button::Normal => (if hover { RAISED_HI } else { RAISED }, TEXT),
            Button::Quiet => (if hover { alpha(RAISED_HI, 160) } else { 0 }, DIM),
            Button::Danger => (if hover { rgb(0xFF8793) } else { DANGER }, INK),
        };
        let (bg, fg) = if enabled { (bg, fg) } else { (alpha(RAISED, 120), FAINT) };
        let r = if held { r.shift(0, 1) } else { r };
        self.c.rrect(r, RADIUS, bg);
        if kind == Button::Normal {
            self.c.rborder(r, RADIUS, LINE);
        }
        self.centered(Face::Bold, r, label, if hover && kind == Button::Quiet { TEXT } else { fg });
        enabled && self.clicked(r)
    }

    /// A one-line text field. Returns true when Enter was pressed in it.
    pub fn field(&mut self, r: Rect, e: &mut TextEdit, hint: &str, secret: bool) -> bool {
        let me = self.fields;
        self.fields += 1;
        if self.input.press.is_some_and(|p| r.contains(p.0, p.1)) {
            *self.focus = me;
        }
        let focused = *self.focus == me && self.active;
        let mut entered = false;
        if focused {
            for k in self.input.keys.clone() {
                if k.code == code::ENTER {
                    entered = true;
                } else {
                    e.key(&k);
                }
            }
        }
        self.c.rrect(r, RADIUS, FIELD);
        self.c.rborder(r, RADIUS, if focused { ACCENT } else { LINE });
        let inner = rect(r.x + 12, r.y, r.w - 24, r.h);
        let y = r.y + (r.h - self.f.line(Face::Body)) / 2;
        let dots = |s: &str| "•".repeat(s.chars().count());
        let (shown, before) = if secret {
            (dots(&e.text), dots(&e.text[..e.at]))
        } else {
            (e.text.clone(), e.text[..e.at].into())
        };
        let caret = self.f.width(Face::Body, &before);
        let shift = (caret - inner.w + 2).max(0);
        let fonts = self.f;
        self.c.clipped(inner.inset(-1), |c| {
            if shown.is_empty() {
                fonts.draw(c, Face::Body, inner.x, y, hint, FAINT);
            }
            fonts.draw(c, Face::Body, inner.x - shift, y, &shown, TEXT);
            if focused {
                c.fill(rect(inner.x - shift + caret, y, 1, fonts.line(Face::Body)), ACCENT);
            }
        });
        entered
    }

    /// Clip to `r`, handle the wheel, and draw a scroll bar. The closure gets
    /// the top coordinate for content and returns the content's height.
    pub fn scroll(&mut self, r: Rect, s: &mut Scroll, f: impl FnOnce(&mut Ui, Rect) -> i32) {
        if self.hover(r) && self.input.wheel != 0 {
            s.y += self.input.wheel * 48;
            s.stick = false;
        }
        let old = self.c.clip;
        self.c.clip = old.intersect(&r);
        let h = f(self, rect(r.x, r.y - s.y, r.w, r.h));
        self.c.clip = old;
        let max = (h - r.h).max(0);
        let want = if s.stick { max } else { s.y.clamp(0, max) };
        if want != s.y {
            s.y = want;
            self.hot = true; // position changed after drawing: draw again
        }
        s.stick |= s.y >= max;
        if max > 0 {
            let len = (r.h * r.h / h).max(24);
            let y = r.y + (r.h - len) * s.y / max;
            self.c.rrect(rect(r.right() - 6, y, 4, len), 2, alpha(FAINT, 160));
        }
    }

    /// A card: the standard container.
    pub fn card(&mut self, r: Rect) {
        self.c.rrect(r, RADIUS + 2, PANEL);
        self.c.rborder(r, RADIUS + 2, LINE);
    }
    pub fn progress(&mut self, r: Rect, permille: i32) {
        self.c.rrect(r, r.h / 2, FIELD);
        let w = (r.w * permille.clamp(0, 1000) / 1000).max(r.h);
        self.c.rrect(rect(r.x, r.y, w, r.h), r.h / 2, ACCENT);
    }
}
