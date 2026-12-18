//! The session: lock screen, panel and launcher.
//!
//! The shell is also where application authority is decided. [`APPS`] is the
//! complete list of what each program may reach; everything it starts gets
//! those capabilities and no others.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use apps::{Gui, Pane, WINDOW, clock};
use ostd::{BootFs, Error, Mem, Notif, Proc, Result, Spawn, env, println, time};
use proto::auth::{Auth, LIVE_USER, Status};
use proto::net::Net;
use proto::win::{Ev, Info, Kind, Req};
use proto::{fs::Fs, reg::Registry, sys::Sys};
use ui::icons::{self, Icon};
use ui::theme::*;
use ui::{Button, Face, Rect, TextEdit, Ui, alpha, rect, rgb};

ostd::entry!(main);

/// Launcher entry and permission manifest in one.
struct AppInfo {
    id: &'static str,
    name: &'static str,
    about: &'static str,
    icon: Icon,
    color: u32,
    /// Services it may open.
    open: &'static [&'static str],
    /// Gets the user's home directory.
    home: bool,
    /// Gets the boot archive (programs and loader files).
    bootfs: bool,
    /// Offered only in a live session.
    live_only: bool,
}

const APPS: &[AppInfo] = &[
    AppInfo { id: "installer", name: "Install Orion", about: "Put Orion on this computer", icon: Icon::Disk, color: GOOD, open: &["win", "block/*", "sys-power"], home: false, bootfs: true, live_only: true },
    AppInfo { id: "assistant", name: "Assistant", about: "Work with Claude or Codex", icon: Icon::Spark, color: WARM, open: &["win", "llm", "sys"], home: true, bootfs: false, live_only: false },
    AppInfo { id: "terminal", name: "Terminal", about: "Command line", icon: Icon::Terminal, color: ACCENT, open: &["win", "sys", "net", "llm"], home: true, bootfs: false, live_only: false },
    AppInfo { id: "files", name: "Files", about: "Browse and edit your files", icon: Icon::Folder, color: rgb(0xF3C969), open: &["win"], home: true, bootfs: false, live_only: false },
    AppInfo { id: "monitor", name: "System Monitor", about: "Processes, memory and log", icon: Icon::Chart, color: GOOD, open: &["win", "sys"], home: false, bootfs: false, live_only: false },
    AppInfo { id: "settings", name: "Settings", about: "AI providers, network, accounts", icon: Icon::Gear, color: DIM, open: &["win", "llm-settings", "net", "auth"], home: false, bootfs: false, live_only: false },
];

const PANEL_H: u32 = 48;
const MENU: (u32, u32) = (360, 512);

struct Shell {
    reg: Registry,
    gui: Gui,
    wake: Notif,
    auth: Auth,
    power: Sys,
    net: Net,
    bootfs: BootFs<'static>,
    bootfs_mem: Mem,
    status: Status,
    running: Vec<(&'static str, Proc)>,
}

struct Session {
    user: String,
    home: Fs,
}

fn main() {
    let reg = Registry::get();
    let open = |n| reg.open(n).expect(n);
    let gui = Gui::new(open("win-shell")).expect("compositor");
    let auth = Auth(open("auth"));
    let status = auth.status().expect("accounts");
    let (net, power) = (Net(open("net")), Sys(open("sys-power")));
    let bootfs_mem = Mem(env::take("bootfs").expect("bootfs"));
    let bytes = bootfs_mem.map_ro().expect("bootfs").leak_immutable();
    let mut s = Shell {
        gui,
        wake: Notif::new().expect("notification"),
        auth,
        power,
        net,
        bootfs: BootFs::new(bytes).expect("bootfs"),
        bootfs_mem,
        status,
        running: Vec::new(),
        reg,
    };
    println!("session ready{}", if s.status.live { " (live)" } else { "" });
    loop {
        let (session, start) = s.lock_screen(None);
        s.desktop(session, start);
        s.running.drain(..).for_each(|(_, p)| p.kill()); // signed out
    }
}

impl Shell {
    // ----- lock screen -----------------------------------------------------------

    /// Covers the screen until somebody signs in. With `resume`, only that
    /// user's password opens it again.
    fn lock_screen(&mut self, resume: Option<&str>) -> (Session, Option<&'static str>) {
        let mut p = self.gui.open("Orion", 0, 0, Kind::Lock, &self.wake).expect("lock screen");
        let users = self.status.users.clone();
        let mut who = resume.and_then(|r| users.iter().position(|u| u == r)).unwrap_or(0);
        let (mut password, mut message) = (TextEdit::default(), String::new());
        let (mut name, mut again) = (TextEdit::default(), TextEdit::default());
        let mut sky = Vec::new();
        println!("lock screen shown");
        loop {
            let (mut go, mut start, mut power, mut create) = (None, None, None, false);
            let live = self.status.live && resume.is_none();
            let locked_live = self.status.live && resume.is_some();
            p.frame(|ui| {
                if sky.is_empty() {
                    sky = backdrop(ui.c.w, ui.c.h);
                }
                ui.c.px.copy_from_slice(&sky);
                let all = ui.c.bounds();
                let t = clock::now();
                ui.centered(Face::Huge, rect(0, all.h * 11 / 100, all.w, 90), &t.hm(), TEXT);
                ui.centered(Face::Title, rect(0, all.h * 11 / 100 + 92, all.w, 28), &t.date(), DIM);
                if live {
                    let r = rect(0, all.h * 42 / 100, all.w, 200);
                    ui.centered(Face::Head, rect(r.x, r.y, r.w, 40), "Welcome to Orion", TEXT);
                    let note = "Running from installation media. Nothing on this computer is changed until you choose Install.";
                    ui.centered(Face::Body, rect(r.x, r.y + 46, r.w, 22), note, DIM);
                    let b = rect(all.w / 2 - 230, r.y + 96, 460, 46);
                    if ui.button(rect(b.x, b.y, 222, b.h), "Try Orion", Button::Normal) {
                        go = Some((String::from(LIVE_USER), String::new()));
                    }
                    if ui.button(rect(b.x + 238, b.y, 222, b.h), "Install Orion", Button::Primary) || ui.pressed(ui::code::ENTER) {
                        go = Some((String::from(LIVE_USER), String::new()));
                        start = Some("installer");
                    }
                } else if locked_live {
                    let b = rect(all.w / 2 - 110, all.h * 52 / 100, 220, 44);
                    if ui.button(b, "Unlock", Button::Primary) || ui.pressed(ui::code::ENTER) {
                        go = Some((String::from(LIVE_USER), String::new()));
                    }
                } else if users.is_empty() {
                    let c = rect(all.w / 2 - 190, all.h * 36 / 100, 380, 330);
                    ui.card(c);
                    ui.centered(Face::Title, rect(c.x, c.y + 20, c.w, 30), "Create your account", TEXT);
                    let f = |i: i32| rect(c.x + 30, c.y + 70 + i * 52, c.w - 60, 40);
                    ui.field(f(0), &mut name, "User name", false);
                    ui.field(f(1), &mut password, "Password", true);
                    create |= ui.field(f(2), &mut again, "Repeat password", true);
                    create |= ui.button(rect(c.x + 30, c.y + 234, c.w - 60, 42), "Create account", Button::Primary);
                    ui.centered(Face::Small, rect(c.x, c.y + 290, c.w, 20), &message, DANGER);
                } else {
                    let user = &users[who];
                    let y = all.h * 42 / 100;
                    let (cx, r) = (all.w / 2, 42);
                    ui.c.circle(cx, y + r, r, RAISED);
                    ui.c.rborder(rect(cx - r, y, 2 * r, 2 * r), r, LINE);
                    icons::draw(ui.c, Icon::Person, rect(cx - 24, y + r - 24, 48, 48), 44, ACCENT);
                    ui.centered(Face::Title, rect(0, y + 96, all.w, 30), user, TEXT);
                    let f = rect(cx - 150, y + 140, 250, 42);
                    let mut enter = ui.field(f, &mut password, "Password", true);
                    let b = rect(f.right() + 8, f.y, 42, 42);
                    enter |= ui.button(b, "", Button::Primary);
                    icons::draw(ui.c, Icon::Check, b.center(20, 20), 34, INK);
                    ui.centered(Face::Body, rect(0, f.bottom() + 12, all.w, 22), &message, DANGER);
                    if enter && !password.text.is_empty() {
                        go = Some((user.clone(), password.text.clone()));
                    }
                    if resume.is_none() && users.len() > 1 {
                        let b = rect(cx - 70, f.bottom() + 44, 140, 32);
                        if ui.button(b, "Switch user", Button::Quiet) {
                            who = (who + 1) % users.len();
                            password.take();
                        }
                    }
                }
                let b = rect(all.w - 230, all.h - 60, 100, 34);
                if ui.button(b, "Restart", Button::Quiet) {
                    power = Some(true);
                }
                if ui.button(b.shift(104, 0), "Shut down", Button::Quiet) {
                    power = Some(false);
                }
                let host = &self.status.hostname;
                ui.text(Face::Small, 24, all.h - 40, &format!("{host}  ·  Orion {}", env!("CARGO_PKG_VERSION")), FAINT);
            });
            if let Some(reboot) = power {
                let _ = self.power.power(reboot);
            }
            if create {
                message = match () {
                    _ if password.text != again.text => "The passwords do not match.".into(),
                    _ if password.text.len() < 4 => "Please use at least 4 characters.".into(),
                    _ => match self.auth.create_user(&name.text, &password.text, None) {
                        Ok(()) => {
                            self.status = self.auth.status().unwrap_or(self.status.clone());
                            go = Some((name.text.clone(), password.text.clone()));
                            String::new()
                        }
                        Err(_) => "Use lower-case letters, digits and dashes for the name.".into(),
                    },
                };
            }
            if let Some((user, pw)) = go {
                password.take();
                match self.auth.login(&user, &pw) {
                    Ok(h) => {
                        let home = Fs(ostd::Client::new(h));
                        p.win.close();
                        return (Session { user, home }, start);
                    }
                    Err(Error::Denied) => message = "That password is not right.".into(),
                    Err(e) => message = format!("Cannot sign in: {e:?}"),
                }
                println!("sign-in refused");
                continue;
            }
            let _ = self.wake.wait(clock::next_minute());
            p.pump();
        }
    }

    // ----- applications --------------------------------------------------------------

    fn launch(&mut self, id: &str, s: &Session) -> Result<()> {
        let a = APPS.iter().find(|a| a.id == id).ok_or(Error::NotFound)?;
        let image = self.bootfs.find(a.id).ok_or(Error::NotFound)?;
        let mut p = Spawn::new(a.id, image).priority(4).memory_limit(256 << 20).args(&format!("user={}", s.user));
        if let Some(l) = env::share_log() {
            p = p.cap("log", l);
        }
        for name in a.open.iter().filter(|n| !n.ends_with('*')) {
            // "llm-settings" arrives as "llm": the app need not know which
            // entrance it was given.
            let as_name = name.split('-').next().unwrap_or(name);
            p = p.cap(as_name, self.reg.open_until(name, time::after(5 * time::SEC))?.handle().dup()?);
        }
        if a.open.iter().any(|n| n.ends_with('*')) {
            let l: Vec<&str> = a.open.iter().copied().filter(|n| n.ends_with('*')).collect();
            p = p.cap("reg", self.reg.derive(&[], &l)?);
        }
        if a.home {
            p = p.cap("home", s.home.derive("", false)?);
        }
        if a.bootfs {
            p = p.cap("bootfs", self.bootfs_mem.0.dup()?);
        }
        let proc = p.start()?;
        println!("started {}", a.id);
        self.running.retain(|(_, p)| p.exit_code().is_none());
        self.running.push((a.id, proc));
        Ok(())
    }

    // ----- desktop ----------------------------------------------------------------------

    fn desktop(&mut self, s: Session, start: Option<&'static str>) {
        let (_, sh) = self.gui.size;
        let mut panel = self.gui.open("Panel", 0, PANEL_H, Kind::Panel, &self.wake).expect("panel");
        let mut menu: Option<Pane> = None;
        let mut search = TextEdit::default();
        let mut windows: Vec<Info> = Vec::new();
        let mut online = false;
        if let Some(a) = start {
            let _ = self.launch(a, &s).map_err(|e| println!("cannot start {a}: {e:?}"));
        }
        println!("desktop ready for {}", s.user);
        loop {
            let (mut toggle, mut pick) = (false, None);
            online = self.net.status().map_or(online, |n| n.addr.is_some());
            let open = menu.is_some();
            // A frame may be drawn more than once, so only ever add results.
            panel.frame(|ui| {
                let (t, p) = draw_panel(ui, &windows, online, open);
                toggle |= t;
                pick = pick.or(p);
            });
            if let Some(i) = pick {
                let w: &Info = &windows[i];
                let q = if w.active && !w.minimized { Req::Minimize { id: w.id } } else { Req::Activate { id: w.id } };
                let _ = self.gui.client.call::<_, ()>(&q);
            }

            let mut action = None;
            if let Some(m) = &mut menu {
                let live = self.status.live;
                m.frame(|ui| {
                    if let Some(a) = draw_menu(ui, &mut search, &s.user, live) {
                        action = Some(a);
                    }
                });
            }
            let mut dismiss = action.is_some();
            match action {
                Some(Action::Launch(id)) => {
                    if let Err(e) = self.launch(id, &s) {
                        println!("cannot start {id}: {e:?}");
                    }
                }
                Some(Action::Lock) => {
                    if let Some(m) = menu.take() {
                        m.win.close();
                    }
                    self.lock_screen(Some(&s.user));
                }
                Some(Action::SignOut) => {
                    if let Some(m) = menu.take() {
                        m.win.close();
                    }
                    panel.win.close();
                    return;
                }
                Some(Action::Power(reboot)) => {
                    let _ = s.home.sync();
                    let _ = self.power.power(reboot);
                }
                Some(Action::Dismiss) | None => {}
            }

            if !toggle && !dismiss && pick.is_none() {
                let t = clock::next_minute().min(if online { time::FOREVER } else { time::after(2 * time::SEC) });
                let _ = self.wake.wait(t) == Ok(WINDOW);
            }
            for e in panel.pump() {
                match e {
                    Ev::Windows => windows = self.gui.client.call(&Req::List).unwrap_or_default(),
                    Ev::Launcher => toggle = true,
                    _ => {}
                }
            }
            if let Some(m) = &mut menu {
                // Clicking anywhere else closes the menu.
                dismiss |= m.pump().contains(&Ev::Focus(false));
            }
            if (toggle || dismiss) && menu.is_some() {
                if let Some(m) = menu.take() {
                    m.win.close();
                }
            } else if toggle {
                search.take();
                let at = Kind::Popup { x: 8, y: (sh - PANEL_H - MENU.1 - 8) as i32 };
                menu = self.gui.open("Launcher", MENU.0, MENU.1, at, &self.wake).ok();
                if let Some(m) = &mut menu {
                    m.back = 0;
                }
            }
        }
    }
}

enum Action {
    Launch(&'static str),
    Lock,
    SignOut,
    Power(bool),
    Dismiss,
}

/// Returns (launcher toggled, window button clicked).
fn draw_panel(ui: &mut Ui, windows: &[Info], online: bool, open: bool) -> (bool, Option<usize>) {
    let mut r = ui.c.bounds();
    ui.c.px.fill(alpha(PANEL, 225));
    ui.c.fill(rect(0, 0, r.w, 1), LINE);
    let b = r.take_left(120).inset(6);
    let hot = ui.hover(b) || open;
    ui.c.rrect(b, RADIUS, if hot { RAISED_HI } else { RAISED });
    orion_mark(ui, rect(b.x + 8, b.y + 4, 28, 28));
    ui.label(Face::Bold, rect(b.x + 42, b.y, 60, b.h), "Orion", TEXT);
    let toggle = ui.clicked(b);

    let t = clock::now();
    let c = r.take_right(150);
    ui.label(Face::Bold, rect(c.x + 14, c.y, 50, c.h), &t.hm(), TEXT);
    ui.label(Face::Small, rect(c.x + 60, c.y + 1, 90, c.h), &t.short_date(), DIM);
    let n = r.take_right(34);
    icons::draw(ui.c, Icon::Network, n.center(20, 20), 26, if online { GOOD } else { FAINT });

    let each = ((r.w - 10) / windows.len().max(1) as i32).min(190);
    let mut pick = None;
    for (i, w) in windows.iter().enumerate() {
        let b = rect(r.x + i as i32 * each, r.y + 7, each - 6, r.h - 14);
        if w.active || ui.hover(b) {
            ui.c.rrect(b, RADIUS, if w.active { RAISED } else { alpha(RAISED, 130) });
        }
        if w.active {
            ui.c.rrect(rect(b.x + b.w / 2 - 12, b.bottom() - 3, 24, 3), 1, ACCENT);
        }
        let color = if w.minimized { FAINT } else if w.active { TEXT } else { DIM };
        ui.label(Face::Body, rect(b.x + 12, b.y, b.w - 24, b.h), &w.title, color);
        if ui.clicked(b) {
            pick = Some(i);
        }
    }
    (toggle, pick)
}

fn draw_menu(ui: &mut Ui, search: &mut TextEdit, user: &str, live: bool) -> Option<Action> {
    let all = ui.c.bounds();
    ui.c.rrect(all, 12, alpha(PANEL, 250));
    ui.c.rborder(all, 12, LINE);
    let mut r = all.inset(14);
    let mut act = ui.pressed(ui::code::ESC).then_some(Action::Dismiss);
    let enter = ui.field(r.take_top(38), search, "Search apps", false);
    r.take_top(10);
    let want = search.text.to_lowercase();
    let mut first = true;
    for a in APPS.iter().filter(|a| (live || !a.live_only) && a.name.to_lowercase().contains(&want)) {
        let b = r.take_top(56);
        let hot = ui.hover(b);
        if hot || (first && !want.is_empty()) {
            ui.c.rrect(b, RADIUS, RAISED);
        }
        let tile = rect(b.x + 8, b.y + 9, 38, 38);
        ui.c.rrect(tile, 9, alpha(a.color, 46));
        icons::draw(ui.c, a.icon, tile.center(22, 22), 28, a.color);
        ui.text(Face::Bold, b.x + 58, b.y + 10, a.name, TEXT);
        ui.text(Face::Small, b.x + 58, b.y + 30, a.about, DIM);
        if ui.clicked(b) || (enter && first) {
            act = Some(Action::Launch(a.id));
        }
        first = false;
    }
    let mut foot = rect(all.x + 14, all.bottom() - 50, all.w - 28, 36);
    ui.c.fill(rect(all.x + 14, foot.y - 8, all.w - 28, 1), LINE);
    for (label, w, a) in [("Shut down", 84, Action::Power(false)), ("Restart", 66, Action::Power(true)), ("Sign out", 70, Action::SignOut), ("Lock", 48, Action::Lock)] {
        if ui.button(foot.take_right(w), label, Button::Quiet) {
            act = Some(a);
        }
    }
    ui.label(Face::Bold, foot, user, DIM);
    act
}

/// The constellation as a logo.
fn orion_mark(ui: &mut Ui, r: Rect) {
    let p = |x: i32, y: i32| (r.x + x * r.w / 28, r.y + y * r.h / 28);
    let s = [(7, 4), (20, 6), (11, 15), (14, 14), (17, 13), (9, 25), (22, 23)];
    for (a, b) in [(0, 2), (1, 4), (2, 5), (4, 6)] {
        ui.c.line(p(s[a].0, s[a].1), p(s[b].0, s[b].1), 1, alpha(ACCENT, 110));
    }
    for (i, (x, y)) in s.iter().enumerate() {
        let (cx, cy) = p(*x, *y);
        ui.c.circle(cx, cy, if i == 0 || i == 6 { 3 } else { 2 }, if i == 0 { WARM } else { ACCENT_HI });
    }
}

/// Quiet background for the lock screen: a gradient with a few stars.
fn backdrop(w: i32, h: i32) -> Vec<u32> {
    let mut c = ui::Canvas::new(w as u32, h as u32);
    c.rrect_gradient(rect(0, 0, w, h), 0, rgb(0x070A16), rgb(0x1B1838));
    let mut s = 0x9E37_79B9u32;
    for _ in 0..w * h / 3600 {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        c.dot((s % w as u32) as i32, (s >> 12) as i32 % h, rgb(0xDDE6FF), 30 + (s >> 7) % 150);
    }
    let (cx, cy, k) = (w * 80 / 100, h * 44 / 100, h / 5);
    let stars = [(-58, -100, 5, WARM), (52, -84, 3, ACCENT_HI), (24, 2, 3, ACCENT_HI), (0, 10, 3, ACCENT_HI), (-24, 18, 3, ACCENT_HI), (-40, 112, 3, ACCENT_HI), (70, 94, 5, ACCENT)];
    let p = |i: usize| (cx + stars[i].0 * k / 100, cy + stars[i].1 * k / 100);
    for (a, b) in [(0, 1), (0, 4), (1, 2), (2, 3), (3, 4), (4, 5), (2, 6), (5, 6)] {
        c.line(p(a), p(b), 1, alpha(ACCENT, 34));
    }
    for (i, st) in stars.iter().enumerate() {
        let (x, y) = p(i);
        (1..6).for_each(|g| c.circle(x, y, st.2 * g, alpha(st.3, 14)));
        c.circle(x, y, st.2 - 1, st.3);
    }
    c.px
}
