//! Files: browse the home directory and edit text.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use apps::{App, Gui, clock, cmd, edit::TextArea};
use ostd::{Notif, env};
use proto::fs::{Entry, Fs};
use ui::icons::{self, Icon};
use ui::theme::*;
use ui::{Button, Face, Scroll, TextEdit, Ui, code, rect, rgb};

ostd::entry!(main);

enum Ask {
    NewFile,
    NewFolder,
    Rename(String),
}

struct Files {
    fs: Fs,
    dir: String,
    list: Vec<Entry>,
    picked: Option<usize>,
    scroll: Scroll,
    open: Option<(String, TextArea)>,
    ask: Option<(Ask, TextEdit)>,
    message: String,
}

fn main() {
    let wake = Notif::new().expect("notification");
    apps::run("Files", 760, 500, &wake, |_: &Gui| {
        let mut f = Files {
            fs: Fs(env::client("home").expect("home")),
            dir: String::new(),
            list: Vec::new(),
            picked: None,
            scroll: Scroll::default(),
            open: None,
            ask: None,
            message: String::new(),
        };
        f.reload();
        f
    });
}

impl Files {
    fn reload(&mut self) {
        match self.fs.list(&self.dir) {
            Ok(l) => self.list = l.into_iter().filter(|e| !e.name.starts_with('.')).collect(),
            Err(e) => self.message = cmd::explain(e).into(),
        }
        self.picked = None;
    }
    fn report(&mut self, r: ostd::Result<()>) {
        self.message = r.err().map_or("", cmd::explain).into();
        let m = core::mem::take(&mut self.message);
        self.reload();
        self.message = m;
    }
    fn activate(&mut self, i: usize) {
        let Some(e) = self.list.get(i) else { return };
        let p = format!("{}/{}", self.dir, e.name);
        if e.stat.dir {
            self.dir = p;
            self.scroll = Scroll::default();
            self.reload();
        } else if e.stat.size > 512 * 1024 {
            self.message = "This file is too large to edit here.".into();
        } else {
            match self.fs.read_text(&p) {
                Ok(t) => self.open = Some((p, TextArea::new(&t))),
                Err(e) => self.message = cmd::explain(e).into(),
            }
        }
    }
    fn save(&mut self) {
        let Some((p, t)) = &mut self.open else { return };
        // Write a new copy, then swap: a crash leaves the old or the new file.
        let tmp = format!("{p}~");
        let r = self.fs.write(&tmp, t.text().as_bytes()).and_then(|_| self.fs.rename(&tmp, p)).and_then(|_| self.fs.sync());
        t.changed &= r.is_err();
        self.message = r.map_or_else(|e| cmd::explain(e).into(), |_| "Saved".into());
    }

    fn draw_editor(&mut self, ui: &mut Ui) {
        if ui.shortcut('s') {
            ui.input.keys.clear();
            ui.hot = true;
            self.save();
        }
        let mut r = ui.c.bounds();
        let mut bar = r.take_top(46).inset(7);
        let (path, changed) = self.open.as_ref().map(|(p, t)| (p.clone(), t.changed)).unwrap_or_default();
        let back = ui.button(bar.take_left(70), "Back", Button::Normal);
        bar.take_left(12);
        let save = ui.button_if(bar.take_right(76), "Save", Button::Primary, changed);
        ui.label(Face::Bold, bar, &format!("~{path}{}", if changed { "  •" } else { "" }), TEXT);
        bar.x = bar.right() - 60;
        bar.w = 50;
        ui.label(Face::Small, bar, &self.message, GOOD);
        if let Some((_, t)) = &mut self.open {
            t.draw(ui, r);
        }
        if save {
            self.save();
        }
        if back {
            if self.open.as_ref().is_some_and(|(_, t)| t.changed) {
                self.save();
            }
            self.open = None;
            self.message.clear();
            self.reload();
        }
    }
}

impl App for Files {
    fn draw(&mut self, ui: &mut Ui) {
        if self.open.is_some() {
            return self.draw_editor(ui);
        }
        let mut r = ui.c.bounds();
        let mut bar = r.take_top(46).inset(7);
        if ui.button_if(bar.take_left(50), "Up", Button::Normal, !self.dir.is_empty()) || (self.ask.is_none() && ui.pressed(code::BACKSPACE)) {
            let cut = self.dir.rfind('/').unwrap_or(0);
            self.dir.truncate(cut);
            self.reload();
        }
        bar.take_left(12);
        let picked = self.picked.and_then(|i| self.list.get(i)).map(|e| e.name.clone());
        if ui.button(bar.take_right(90), "New folder", Button::Normal) {
            self.ask = Some((Ask::NewFolder, TextEdit::default()));
        }
        bar.take_right(6);
        if ui.button(bar.take_right(74), "New file", Button::Normal) {
            self.ask = Some((Ask::NewFile, TextEdit::default()));
        }
        if let Some(n) = &picked {
            bar.take_right(6);
            if ui.button(bar.take_right(66), "Delete", Button::Quiet) {
                let r = self.fs.remove(&format!("{}/{n}", self.dir));
                self.report(r);
            }
            if ui.button(bar.take_right(70), "Rename", Button::Quiet) {
                self.ask = Some((Ask::Rename(n.clone()), TextEdit::new(n)));
            }
        }
        ui.label(Face::Bold, bar, &format!("~{}", if self.dir.is_empty() { "/" } else { &self.dir }), TEXT);
        if let Some((what, mut e)) = self.ask.take() {
            let mut b = r.take_top(48).inset(6);
            let hint = if matches!(what, Ask::NewFolder) { "Folder name" } else { "File name" };
            let cancel = ui.button(b.take_right(72), "Cancel", Button::Quiet) || ui.pressed(code::ESC);
            b.take_right(6);
            let ok = ui.button(b.take_right(64), "OK", Button::Primary);
            b.take_right(8);
            let enter = ui.field(b, &mut e, hint, false);
            if (ok || enter) && !e.text.is_empty() {
                let p = format!("{}/{}", self.dir, e.text);
                let r = match &what {
                    Ask::NewFolder => self.fs.mkdir(&p),
                    Ask::Rename(old) => self.fs.rename(&format!("{}/{old}", self.dir), &p),
                    Ask::NewFile if self.fs.exists(&p) => Err(ostd::Error::Exists),
                    Ask::NewFile => self.fs.write(&p, b""),
                };
                let good = r.is_ok() && matches!(what, Ask::NewFile);
                self.report(r);
                if good {
                    self.open = Some((p, TextArea::new("")));
                }
            } else if !cancel {
                self.ask = Some((what, e));
            }
        }
        if !self.message.is_empty() {
            let m = r.take_bottom(28);
            ui.label(Face::Small, m.inset(6), &self.message, DANGER);
        }
        if self.list.is_empty() {
            return ui.centered(Face::Body, r, "This folder is empty", FAINT);
        }
        let mut go = None;
        let mut s = self.scroll;
        let (list, sel) = (&self.list, &mut self.picked);
        ui.scroll(r, &mut s, |ui, a| {
            for (i, e) in list.iter().enumerate() {
                let b = rect(a.x + 8, a.y + i as i32 * 38 + 2, a.w - 20, 36);
                if *sel == Some(i) || ui.hover(b) && ui.hover(r) {
                    ui.c.rrect(b, RADIUS, if *sel == Some(i) { RAISED_HI } else { RAISED });
                }
                let (icon, c) = if e.stat.dir { (Icon::Folder, rgb(0xF3C969)) } else { (Icon::File, ACCENT) };
                icons::draw(ui.c, icon, rect(b.x + 10, b.y + 8, 20, 20), 24, c);
                ui.label(Face::Body, rect(b.x + 42, b.y, b.w - 300, b.h), &e.name, TEXT);
                let size = if e.stat.dir { String::new() } else { cmd::size(e.stat.size) };
                ui.label(Face::Small, rect(b.right() - 230, b.y, 90, b.h), &size, DIM);
                ui.label(Face::Small, rect(b.right() - 130, b.y, 130, b.h), &clock::at(e.stat.modified).stamp(), DIM);
                if ui.clicked(b) && ui.hover(r) {
                    // A second click on the same row opens it.
                    if *sel == Some(i) { go = Some(i) } else { *sel = Some(i) }
                }
            }
            list.len() as i32 * 38 + 8
        });
        s.stick = false;
        self.scroll = s;
        if self.ask.is_none() && ui.pressed(code::ENTER) {
            go = self.picked;
        }
        if let Some(i) = go {
            self.activate(i);
        }
    }
}
