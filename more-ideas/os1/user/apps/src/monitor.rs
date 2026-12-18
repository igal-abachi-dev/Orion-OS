//! System Monitor: processes, memory and the kernel log.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use apps::{App, Gui, cmd::size};
use ostd::{Notif, env, time};
use proto::sys::{Memory, ProcInfo, Sys};
use ui::theme::*;
use ui::{Button, Face, Scroll, Ui, rect};

ostd::entry!(main);

struct Monitor {
    sys: Sys,
    procs: Vec<(ProcInfo, u64)>, // with CPU share in tenths of a percent
    before: BTreeMap<u32, u64>,
    at: u64,
    mem: Memory,
    /// Processor use over time, per mille.
    load: Vec<i32>,
    idle: u64,
    next: u64,
    log: Option<String>,
    scroll: Scroll,
}

fn main() {
    let wake = Notif::new().expect("notification");
    apps::run("System Monitor", 720, 520, &wake, |_: &Gui| {
        let mut m = Monitor {
            sys: Sys(env::client("sys").expect("sys")),
            procs: Vec::new(),
            before: BTreeMap::new(),
            at: 0,
            mem: Memory::default(),
            load: Vec::new(),
            idle: 0,
            next: 0,
            log: None,
            scroll: Scroll::default(),
        };
        m.sample();
        m
    });
}

impl Monitor {
    fn sample(&mut self) {
        let now = time::now();
        let span = (now - self.at).max(1);
        let list = self.sys.procs().unwrap_or_default();
        self.mem = self.sys.memory().unwrap_or_default();
        if self.at != 0 {
            let idle = (self.mem.idle_ns - self.idle).min(span);
            self.load.push(1000 - (idle * 1000 / span) as i32);
            if self.load.len() > 120 {
                self.load.remove(0);
            }
        }
        self.idle = self.mem.idle_ns;
        let share = |p: &ProcInfo| {
            let old = self.before.get(&p.id).copied().unwrap_or(p.cpu_ns);
            p.cpu_ns.saturating_sub(old) * 1000 / span
        };
        let mut l: Vec<(ProcInfo, u64)> = list.iter().map(|p| (p.clone(), share(p))).collect();
        l.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cpu_ns.cmp(&a.0.cpu_ns)));
        self.before = list.iter().map(|p| (p.id, p.cpu_ns)).collect();
        (self.procs, self.at, self.next) = (l, now, now + time::SEC);
        if self.log.is_some() {
            self.log = self.sys.log().ok();
        }
    }
}

impl App for Monitor {
    fn deadline(&self) -> u64 {
        self.next
    }
    fn draw(&mut self, ui: &mut Ui) {
        if time::now() >= self.next {
            self.sample();
        }
        let mut r = ui.c.bounds().inset(12);
        let mut top = r.take_top(112);
        r.take_top(10);
        let a = top.take_left((top.w - 12) / 2);
        top.take_left(12);
        let b = top;
        ui.card(a);
        ui.card(b);
        let now = self.load.last().copied().unwrap_or(0);
        ui.text(Face::Small, a.x + 14, a.y + 10, "Processor", DIM);
        ui.text(Face::Title, a.x + 14, a.y + 26, &format!("{}.{}%", now / 10, now % 10), TEXT);
        let g = rect(a.x + 110, a.y + 14, a.w - 126, a.h - 28);
        for (i, w) in self.load.windows(2).enumerate() {
            let x = |i: usize| g.right() * 16 - (self.load.len() - 1 - i) as i32 * g.w * 16 / 119;
            let y = |v: i32| g.bottom() * 16 - v * g.h * 16 / 1000;
            ui.c.line16((x(i), y(w[0])), (x(i + 1), y(w[1])), 24, GOOD);
        }
        ui.c.fill(rect(g.x, g.bottom(), g.w, 1), LINE);
        let m = self.mem;
        let used = m.total_kib - m.free_kib;
        let amount = format!("{} of {}", size(used * 1024), size(m.total_kib * 1024));
        ui.text(Face::Small, b.x + 14, b.y + 10, "Memory", DIM);
        ui.text(Face::Title, b.x + 14, b.y + 26, &amount, TEXT);
        ui.progress(rect(b.x + 14, b.y + 62, b.w - 28, 8), (used * 1000 / m.total_kib.max(1)) as i32);
        let up = m.uptime_ns / time::SEC;
        let up = format!("Up {}h {:02}m {:02}s", up / 3600, up / 60 % 60, up % 60);
        ui.text(Face::Small, b.x + 14, b.y + 82, &up, DIM);

        let mut tabs = r.take_top(34);
        let on = self.log.is_some();
        if ui.button(tabs.take_left(100), "Processes", if on { Button::Quiet } else { Button::Normal }) {
            self.log = None;
        }
        tabs.take_left(6);
        if ui.button(tabs.take_left(70), "Log", if on { Button::Normal } else { Button::Quiet }) {
            self.log = self.sys.log().ok();
            self.scroll = Scroll { y: 0, stick: true };
        }
        r.take_top(8);
        let mut s = self.scroll;
        if let Some(l) = &self.log {
            ui.c.rrect(r, RADIUS, FIELD);
            let (f, h) = (ui.f, ui.f.line(Face::Mono));
            ui.scroll(r.inset(8), &mut s, |ui, a| {
                let mut y = a.y;
                for line in l.lines() {
                    if y + h > r.y && y < r.bottom() {
                        let bad = line.contains("rror") || line.contains("killed") || line.contains("failed");
                        let t = f.fit(Face::Mono, line, a.w - 10);
                        ui.text(Face::Mono, a.x, y, &t, if bad { DANGER } else { DIM });
                    }
                    y += h;
                }
                y - a.y
            });
        } else {
            let col = [0, 190, 270, 360, 460, 560];
            let head = r.take_top(22);
            for (x, t) in col.iter().zip(["Name", "CPU", "Memory", "Capabilities", "CPU time", "Class"]) {
                ui.text(Face::Small, head.x + 10 + x, head.y, t, FAINT);
            }
            s.stick = false;
            let procs = &self.procs;
            ui.scroll(r, &mut s, |ui, a| {
                for (i, (p, cpu)) in procs.iter().enumerate() {
                    let y = a.y + i as i32 * 26;
                    let b = rect(a.x, y, a.w - 10, 26);
                    if ui.hover(b) && ui.hover(r) {
                        ui.c.rrect(b, 6, RAISED);
                    }
                    let class = ["", "", "driver", "service", "app"].get(p.prio as usize).copied().unwrap_or("app");
                    let cells = [
                        p.name.clone(),
                        format!("{}.{}%", cpu / 10, cpu % 10),
                        size(p.kib * 1024),
                        format!("{}", p.handles),
                        format!("{} ms", p.cpu_ns / time::MS),
                        class.into(),
                    ];
                    for (n, (x, t)) in col.iter().zip(cells).enumerate() {
                        let (face, color) = if n == 0 { (Face::Bold, TEXT) } else { (Face::Body, DIM) };
                        ui.text(face, a.x + 10 + x, y + 4, &t, color);
                    }
                }
                procs.len() as i32 * 26
            });
        }
        self.scroll = s;
    }
}
