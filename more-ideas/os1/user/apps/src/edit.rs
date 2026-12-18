//! A plain multi-line text editor widget.
use alloc::{string::String, vec, vec::Vec};
use ui::theme::*;
use ui::{Face, Key, Rect, Scroll, Ui, code, rect};

pub struct TextArea {
    lines: Vec<String>,
    /// Caret as (line, byte offset).
    at: (usize, usize),
    scroll: Scroll,
    pub changed: bool,
    follow: bool,
}

impl TextArea {
    pub fn new(text: &str) -> TextArea {
        let mut lines: Vec<String> = text.split('\n').map(|l| l.trim_end_matches('\r').into()).collect();
        if lines.is_empty() {
            lines = vec![String::new()];
        }
        TextArea { lines, at: (0, 0), scroll: Scroll::default(), changed: false, follow: false }
    }
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn step(&self, back: bool) -> (usize, usize) {
        let (l, o) = self.at;
        let s = &self.lines[l];
        if back {
            match s[..o].char_indices().next_back() {
                Some((i, _)) => (l, i),
                None if l > 0 => (l - 1, self.lines[l - 1].len()),
                None => (0, 0),
            }
        } else {
            match s[o..].chars().next() {
                Some(c) => (l, o + c.len_utf8()),
                None if l + 1 < self.lines.len() => (l + 1, 0),
                None => (l, o),
            }
        }
    }
    fn vertical(&mut self, by: isize) {
        let l = self.at.0.saturating_add_signed(by).min(self.lines.len() - 1);
        let col = self.lines[self.at.0][..self.at.1].chars().count();
        self.at = (l, self.lines[l].char_indices().nth(col).map_or(self.lines[l].len(), |c| c.0));
    }
    /// Delete the character after the caret, joining lines if needed.
    fn delete(&mut self) {
        let (l, o) = self.at;
        if o < self.lines[l].len() {
            self.lines[l].remove(o);
        } else if l + 1 < self.lines.len() {
            let next = self.lines.remove(l + 1);
            self.lines[l].push_str(&next);
        } else {
            return;
        }
        self.changed = true;
    }

    pub fn key(&mut self, k: &Key, page: isize) {
        self.follow = true;
        match (k.code, k.ch) {
            (code::LEFT, _) => self.at = self.step(true),
            (code::RIGHT, _) => self.at = self.step(false),
            (code::UP, _) => self.vertical(-1),
            (code::DOWN, _) => self.vertical(1),
            (code::PGUP, _) => self.vertical(-page),
            (code::PGDN, _) => self.vertical(page),
            (code::HOME, _) => self.at.1 = 0,
            (code::END, _) => self.at.1 = self.lines[self.at.0].len(),
            (code::DELETE, _) => self.delete(),
            (code::BACKSPACE, _) => {
                if self.at != (0, 0) {
                    self.at = self.step(true);
                    self.delete();
                }
            }
            (code::ENTER, _) => {
                let rest = self.lines[self.at.0].split_off(self.at.1);
                self.lines.insert(self.at.0 + 1, rest);
                (self.at, self.changed) = ((self.at.0 + 1, 0), true);
            }
            (_, Some(c)) if !k.ctrl && !k.alt => {
                let s = if c == '\t' { String::from("    ") } else { String::from(c) };
                self.lines[self.at.0].insert_str(self.at.1, &s);
                (self.at.1, self.changed) = (self.at.1 + s.len(), true);
            }
            _ => {}
        }
    }

    pub fn draw(&mut self, ui: &mut Ui, r: Rect) {
        let (f, h) = (ui.f, ui.f.line(Face::Mono));
        let rows = (r.h / h).max(1);
        for k in core::mem::take(&mut ui.input.keys) {
            self.key(&k, rows as isize);
            ui.hot = true;
        }
        if let Some(p) = ui.input.press.filter(|p| r.contains(p.0, p.1)) {
            let l = ((p.1 - r.y + self.scroll.y) / h).clamp(0, self.lines.len() as i32 - 1) as usize;
            let s = &self.lines[l];
            let x = p.0 - r.x - 54;
            let o = s.char_indices().map(|c| c.0).find(|&o| f.width(Face::Mono, &s[..o]) + 4 >= x).unwrap_or(s.len());
            self.at = (l, o);
        }
        if core::mem::take(&mut self.follow) {
            let y = self.at.0 as i32 * h;
            self.scroll.y = self.scroll.y.clamp((y - r.h + h + 8).max(0), y);
        }
        let (lines, at) = (&self.lines, self.at);
        let mut s = self.scroll;
        ui.c.fill(r, FIELD);
        ui.scroll(r, &mut s, |ui, a| {
            for (i, l) in lines.iter().enumerate() {
                let y = a.y + i as i32 * h + 4;
                if y + h < r.y || y > r.bottom() {
                    continue;
                }
                let n = alloc::format!("{}", i + 1);
                ui.text(Face::Mono, a.x + 40 - f.width(Face::Mono, &n), y, &n, if i == at.0 { DIM } else { LINE });
                ui.text(Face::Mono, a.x + 54, y, l, TEXT);
                if i == at.0 && ui.active {
                    ui.c.fill(rect(a.x + 54 + f.width(Face::Mono, &l[..at.1]), y, 2, h), ACCENT);
                }
            }
            lines.len() as i32 * h + 8
        });
        s.stick = false;
        self.scroll = s;
    }
}
