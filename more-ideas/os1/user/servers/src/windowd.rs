//! The compositor: sole owner of the screen, the pointer and the keyboard.
//!
//! Applications cannot see each other's windows, draw outside their own, read
//! keys while unfocused, or imitate the lock screen: decorations and privileged
//! window kinds are only available through the shell's capability.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{string::String, vec, vec::Vec};
use ostd::{Error, Event, Handle, Mapping, Mem, Notif, Request, Resource, Result, Server, env, println, rights, time};
use proto::input::{self, key};
use proto::reg::{Registry, class_of};
use proto::win::{ALT, CLASS_APP, CLASS_SHELL, CTRL, Created, Ev, Info, Kind, Req, SHIFT, SUPER};
use ui::icons::{self, Icon};
use ui::theme::*;
use ui::{Canvas, Face, Fonts, Rect, alpha, blend, mix, rect, rgb};

ostd::entry!(main);

const CLASS_INPUT: u16 = 100;
const TITLE_H: i32 = 34;
const CORNER: i32 = 10;
const SHADOW: i32 = 22;
const GRIP: i32 = 14;
const MIN: (i32, i32) = (240, 120);
const FRAME: u64 = 16 * time::MS;
const REPEAT_DELAY: u64 = 380 * time::MS;
const REPEAT_EVERY: u64 = 33 * time::MS;

struct Surface {
    mem: Mem,
    map: Mapping,
    w: i32,
    h: i32,
}
impl Surface {
    fn new(w: i32, h: i32) -> Result<Surface> {
        let mem = Mem::new(w as u64 * h as u64 * 4)?;
        Ok(Surface { map: mem.map()?, mem, w, h })
    }
    fn share(&self) -> Result<Handle> {
        self.mem.0.mint(rights::READ | rights::WRITE | rights::GRANT, 0)
    }
}

struct Win {
    id: u32,
    owner: u64,
    title: String,
    kind: Kind,
    /// Client area, in screen coordinates.
    at: Rect,
    surface: Surface,
    /// The next size's surface, adopted at its first present.
    pending: Option<Surface>,
    wake: Notif,
    events: Vec<Ev>,
    shown: bool,
    minimized: bool,
    restore: Option<Rect>,
}

impl Win {
    fn decorated(&self) -> bool {
        self.kind == Kind::Normal
    }
    /// Client area plus title bar.
    fn frame(&self) -> Rect {
        if self.decorated() { rect(self.at.x, self.at.y - TITLE_H, self.at.w, self.at.h + TITLE_H) } else { self.at }
    }
    /// Everything this window can paint.
    fn extent(&self) -> Rect {
        if self.decorated() { self.frame().inset(-SHADOW) } else { self.at }
    }
    fn visible(&self) -> bool {
        self.shown && !self.minimized
    }
    fn send(&mut self, e: Ev) {
        // Coalesce motion; a stalled client must not make us grow.
        if let (Ev::Move { .. }, Some(Ev::Move { .. })) = (&e, self.events.last()) {
            self.events.pop();
        }
        if self.events.len() < 512 {
            self.events.push(e);
        }
        self.wake.signal(1);
    }
    fn button(&self, n: i32) -> Rect {
        rect(self.at.right() - 34 * (n + 1), self.at.y - TITLE_H, 34, TITLE_H)
    }
}

#[derive(Clone, Copy)]
enum Grab {
    Move { id: u32, dx: i32, dy: i32 },
    Resize { id: u32, outline: Rect },
    /// Button pressed inside a client: it gets all motion until release.
    Client(u32),
}

struct Screen {
    fb: Mapping,
    stride: usize,
    scale: i32,
    swap: bool,
}

struct Desktop {
    srv: Server,
    screen: Screen,
    back: Canvas,
    wallpaper: Vec<u32>,
    fonts: Fonts<'static>,
    font_mem: Mem,
    wins: Vec<Win>, // bottom to top
    next_id: u32,
    damage: Vec<Rect>,
    cursor: (i32, i32),
    buttons: u8,
    grab: Option<Grab>,
    hover: Option<u32>,
    keys: [bool; 256],
    caps: bool,
    super_alone: bool,
    repeat: Option<(u8, u64)>,
    active: u32,
}

fn main() {
    let geo: Vec<u32> = env::arg("fb").unwrap_or("").split('x').filter_map(|v| v.parse().ok()).collect();
    let [w, h, stride, format] = geo[..] else { return println!("no framebuffer geometry") };
    let fb = Mem(env::take("framebuffer").expect("framebuffer")).map().expect("mapping the framebuffer");
    let font_mem = Mem(env::take("fonts").expect("fonts"));
    let fonts = Fonts::new(font_mem.map_ro().expect("fonts").leak_immutable()).expect("font file is corrupt");
    // Double every pixel on high-density panels so that text stays legible.
    let scale = if h >= 1440 { 2 } else { 1 };
    let (lw, lh) = (w as i32 / scale, h as i32 / scale);
    let srv = Server::new().expect("endpoint");
    let reg = Registry::get();
    for (name, class) in [("win", CLASS_APP), ("win-shell", CLASS_SHELL), ("input", CLASS_INPUT)] {
        reg.publish(name, class, srv.client(0).expect("client")).expect("publish");
    }
    let mut d = Desktop {
        srv,
        screen: Screen { fb, stride: stride as usize, scale, swap: format == 1 },
        back: Canvas::new(lw as u32, lh as u32),
        wallpaper: wallpaper(lw, lh),
        fonts,
        font_mem,
        wins: Vec::new(),
        next_id: 1,
        damage: vec![rect(0, 0, lw, lh)],
        cursor: (lw / 2, lh / 2),
        buttons: 0,
        grab: None,
        hover: None,
        keys: [false; 256],
        caps: false,
        super_alone: false,
        repeat: None,
        active: 0,
    };
    if let Some(h) = env::share_log() {
        let _ = Resource(h).power(abi::power::CONSOLE_OFF);
    }
    println!("screen {w}x{h}, scale {scale}");
    d.run()
}

impl Desktop {
    fn run(&mut self) -> ! {
        let mut next_frame = 0;
        loop {
            let frame = if self.damage.is_empty() { time::FOREVER } else { next_frame };
            let repeat = self.repeat.map_or(time::FOREVER, |r| r.1);
            match self.srv.next(frame.min(repeat)) {
                Event::Request(r) => self.request(r),
                Event::Closed(badge) => {
                    let gone: Vec<u32> = self.wins.iter().filter(|w| w.owner == badge).map(|w| w.id).collect();
                    gone.into_iter().for_each(|id| self.remove(id));
                }
                _ => {}
            }
            let now = time::now();
            if let Some((code, at)) = self.repeat
                && now >= at
            {
                self.repeat = Some((code, now + REPEAT_EVERY));
                self.key_event(code);
            }
            if !self.damage.is_empty() && now >= next_frame {
                next_frame = now + FRAME;
                self.render();
            }
        }
    }

    // ----- window bookkeeping ----------------------------------------------------

    fn index(&self, id: u32) -> Option<usize> {
        self.wins.iter().position(|w| w.id == id)
    }
    fn win(&mut self, id: u32) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }
    /// Area available to normal windows: above the panel.
    fn work(&self) -> Rect {
        let panel = self.wins.iter().filter(|w| w.kind == Kind::Panel && w.visible()).map(|w| w.at.h).max();
        rect(0, 0, self.back.w, self.back.h - panel.unwrap_or(0))
    }
    fn locked(&self) -> bool {
        self.wins.iter().any(|w| w.kind == Kind::Lock && w.visible())
    }
    fn harm(&mut self, r: Rect) {
        let r = r.intersect(&self.back.bounds());
        if r.is_empty() {
            return;
        }
        // Merge rectangles that overlap; give up on precision beyond a few.
        let mut r = r;
        while let Some(i) = self.damage.iter().position(|d| !d.inset(-8).intersect(&r).is_empty()) {
            r = r.union(&self.damage.swap_remove(i));
        }
        self.damage.push(r);
        if self.damage.len() > 8 {
            let all = self.damage.drain(..).fold(Rect::default(), |a, b| a.union(&b));
            self.damage.push(all);
        }
    }
    fn harm_window(&mut self, id: u32) {
        if let Some(r) = self.win(id).map(|w| w.extent()) {
            self.harm(r);
        }
    }

    fn create(&mut self, owner: u64, title: String, w: u32, h: u32, kind: Kind, wake: Notif) -> Result<(Created, Handle)> {
        let (sw, sh) = (self.back.w, self.back.h);
        let work = self.work();
        let (w, h) = match kind {
            Kind::Lock => (sw, sh),
            Kind::Panel => (sw, (h as i32).clamp(1, sh / 2)),
            Kind::Popup { .. } => ((w as i32).clamp(1, sw), (h as i32).clamp(1, sh)),
            Kind::Normal => ((w as i32).clamp(MIN.0, work.w), (h as i32).clamp(MIN.1, work.h - TITLE_H)),
        };
        if self.wins.iter().filter(|x| x.owner == owner).count() >= 16 {
            return Err(Error::Quota);
        }
        let at = match kind {
            Kind::Lock => rect(0, 0, w, h),
            Kind::Panel => rect(0, sh - h, w, h),
            Kind::Popup { x, y } => rect(x.clamp(0, sw - w), y.clamp(0, sh - h), w, h),
            Kind::Normal => {
                let n = self.wins.iter().filter(|w| w.kind == Kind::Normal).count() as i32 % 6;
                let c = work.center(w, h + TITLE_H);
                let x = (c.x + n * 28 - 40).clamp(0, (work.w - w).max(0));
                let y = (c.y + n * 24 - 30).clamp(0, (work.h - h - TITLE_H).max(0));
                rect(x, y + TITLE_H, w, h)
            }
        };
        let surface = Surface::new(w, h)?;
        let share = surface.share()?;
        let id = self.next_id;
        self.next_id += 1;
        let win = Win {
            id,
            owner,
            title,
            kind,
            at,
            surface,
            pending: None,
            wake,
            events: Vec::new(),
            shown: false, // until the first present, so no garbage flashes up
            minimized: false,
            restore: None,
        };
        let pos = self.layer_top(kind);
        self.wins.insert(pos, win);
        Ok((Created { id, w: w as u32, h: h as u32 }, share))
    }
    /// Index just above the topmost window of the same or a lower layer.
    fn layer_top(&self, kind: Kind) -> usize {
        let layer = |k: Kind| match k {
            Kind::Normal => 0,
            Kind::Panel => 1,
            Kind::Popup { .. } => 2,
            Kind::Lock => 3,
        };
        self.wins.iter().rposition(|w| layer(w.kind) <= layer(kind)).map_or(0, |i| i + 1)
    }

    fn remove(&mut self, id: u32) {
        self.harm_window(id);
        self.wins.retain(|w| w.id != id);
        self.grab = None;
        if self.hover == Some(id) {
            self.hover = None;
        }
        if self.active == id {
            self.active = 0;
            self.focus_top();
        }
        self.tell_shell();
    }

    fn focus_top(&mut self) {
        let next = self.wins.iter().rev().find(|w| w.visible() && w.kind != Kind::Panel).map(|w| w.id);
        match next {
            Some(id) => self.activate(id),
            None => self.set_active(0),
        }
    }
    fn set_active(&mut self, id: u32) {
        if self.active == id {
            return;
        }
        let old = core::mem::replace(&mut self.active, id);
        self.repeat = None;
        for (w, on) in [(old, false), (id, true)] {
            if let Some(w) = self.win(w) {
                w.send(Ev::Focus(on));
                let r = w.frame();
                self.harm(r);
            }
        }
        self.tell_shell();
    }
    fn activate(&mut self, id: u32) {
        let Some(i) = self.index(id) else { return };
        let mut w = self.wins.remove(i);
        w.minimized = false;
        let (at, kind) = (w.extent(), w.kind);
        let pos = self.layer_top(kind);
        self.wins.insert(pos, w);
        self.harm(at);
        self.set_active(id);
        self.tell_shell();
    }
    fn minimize(&mut self, id: u32) {
        self.harm_window(id);
        if let Some(w) = self.win(id) {
            w.minimized = true;
        }
        self.active = 0;
        self.focus_top();
        self.tell_shell();
    }
    fn tell_shell(&mut self) {
        self.wins.iter_mut().filter(|w| w.kind == Kind::Panel).for_each(|w| w.send(Ev::Windows));
    }

    fn set_size(&mut self, id: u32, to: Rect) {
        self.harm_window(id);
        if let Some(w) = self.win(id) {
            w.at = to;
            w.send(Ev::Resize { w: to.w as u32, h: to.h as u32 });
        }
        self.harm_window(id);
    }
    fn toggle_maximize(&mut self, id: u32) {
        let work = self.work();
        let Some(w) = self.win(id) else { return };
        let to = match w.restore.take() {
            Some(r) => r,
            None => {
                w.restore = Some(w.at);
                rect(0, TITLE_H, work.w, work.h - TITLE_H)
            }
        };
        self.set_size(id, to);
    }

    // ----- requests -----------------------------------------------------------------

    fn request(&mut self, mut r: Request) {
        let class = class_of(r.badge);
        if class == CLASS_INPUT {
            if let Ok(events) = r.decode::<Vec<input::Event>>() {
                events.into_iter().for_each(|e| self.input(e));
            }
            return r.reply.ok(&());
        }
        let shell = class == CLASS_SHELL;
        let owner = r.badge;
        let Ok(q) = r.decode::<Req>() else { return r.reply.err(Error::Protocol) };
        // Windows belong to the capability that made them.
        let mine = |d: &Desktop, id: u32| d.wins.iter().any(|w| w.id == id && w.owner == owner);
        match q {
            Req::Create { title, w, h, kind } => {
                if kind != Kind::Normal && !shell {
                    return r.reply.err(Error::Denied);
                }
                let made = r.take_notif().and_then(|n| self.create(owner, title, w, h, kind, n));
                match made {
                    Ok((c, h)) => r.reply.ok_with(&c, vec![h]),
                    Err(e) => r.reply.err(e),
                }
            }
            Req::Screen => match self.font_mem.0.mint(rights::READ | rights::GRANT, 0) {
                Ok(h) => r.reply.ok_with(&(self.back.w as u32, self.back.h as u32), vec![h]),
                Err(e) => r.reply.err(e),
            },
            Req::List if shell => {
                let l: Vec<Info> = self
                    .wins
                    .iter()
                    .filter(|w| w.kind == Kind::Normal && w.shown)
                    .map(|w| Info { id: w.id, title: w.title.clone(), active: w.id == self.active, minimized: w.minimized })
                    .collect();
                r.reply.ok(&l)
            }
            Req::Activate { id } if shell => {
                self.activate(id);
                r.reply.ok(&())
            }
            Req::Minimize { id } if shell => {
                self.minimize(id);
                r.reply.ok(&())
            }
            Req::Present { id, x, y, w, h } if mine(self, id) => {
                r.reply.ok(&()); // answer first: the client can prepare its next frame
                self.present(id, rect(x as i32, y as i32, w as i32, h as i32));
            }
            Req::Events { id } if mine(self, id) => {
                let e = self.win(id).map(|w| core::mem::take(&mut w.events)).unwrap_or_default();
                r.reply.ok(&e)
            }
            Req::Title { id, title } if mine(self, id) => {
                if let Some(w) = self.win(id) {
                    w.title = title;
                    let f = w.frame();
                    self.harm(rect(f.x, f.y, f.w, TITLE_H));
                }
                self.tell_shell();
                r.reply.ok(&())
            }
            Req::Surface { id } if mine(self, id) => {
                let Some(w) = self.win(id) else { return };
                match Surface::new(w.at.w, w.at.h).and_then(|s| Ok((s.share()?, s))) {
                    Ok((h, s)) => {
                        let c = Created { id, w: s.w as u32, h: s.h as u32 };
                        w.pending = Some(s);
                        r.reply.ok_with(&c, vec![h])
                    }
                    Err(e) => r.reply.err(e),
                }
            }
            Req::Close { id } if mine(self, id) => {
                self.remove(id);
                r.reply.ok(&())
            }
            _ => r.reply.err(Error::Denied),
        }
    }

    fn present(&mut self, id: u32, part: Rect) {
        let Some(w) = self.win(id) else { return };
        let first = !w.shown;
        if let Some(s) = w.pending.take() {
            w.surface = s;
        }
        if first {
            w.shown = true;
            let (r, panel) = (w.extent(), w.kind == Kind::Panel);
            self.harm(r);
            if !panel && !(self.locked() && self.win(id).is_some_and(|w| w.kind != Kind::Lock)) {
                self.activate(id);
            }
            return self.tell_shell();
        }
        let at = w.at;
        self.harm(part.shift(at.x, at.y).intersect(&at));
    }

    // ----- input ----------------------------------------------------------------------

    fn mods(&self) -> u8 {
        let on = |a: u8, b: u8, m| if self.keys[a as usize] || self.keys[b as usize] { m } else { 0 };
        on(key::LSHIFT, key::RSHIFT, SHIFT)
            | on(key::LCTRL, key::RCTRL, CTRL)
            | on(key::LALT, key::RALT, ALT)
            | on(key::LSUPER, key::RSUPER, SUPER)
    }

    fn input(&mut self, e: input::Event) {
        match e {
            input::Event::Key { code, down } => {
                let was = core::mem::replace(&mut self.keys[code as usize], down);
                if !down {
                    if self.repeat.is_some_and(|r| r.0 == code) {
                        self.repeat = None;
                    }
                    if matches!(code, key::LSUPER | key::RSUPER) && self.super_alone && !self.locked() {
                        self.wins.iter_mut().filter(|w| w.kind == Kind::Panel).for_each(|w| w.send(Ev::Launcher));
                    }
                    return;
                }
                if was {
                    return; // hardware repeat: we do our own
                }
                self.super_alone = matches!(code, key::LSUPER | key::RSUPER);
                if code == key::CAPS {
                    self.caps = !self.caps;
                }
                if code < 0xE0 && code != key::CAPS {
                    self.repeat = Some((code, time::after(REPEAT_DELAY)));
                }
                self.key_event(code);
            }
            input::Event::Move { dx, dy } => {
                self.pointer(self.cursor.0 + dx, self.cursor.1 + dy);
            }
            input::Event::Abs { x, y } => {
                self.pointer(x as i32 * (self.back.w - 1) / 32767, y as i32 * (self.back.h - 1) / 32767)
            }
            input::Event::Buttons(b) => {
                let changed = core::mem::replace(&mut self.buttons, b) ^ b;
                for i in (0..3).filter(|i| changed >> i & 1 != 0) {
                    if b >> i & 1 != 0 { self.press(i) } else { self.release(i) }
                }
            }
            input::Event::Wheel(n) => {
                if let Some(id) = self.under(self.cursor).filter(|_| self.grab.is_none())
                    && let Some(w) = self.win(id)
                {
                    w.send(Ev::Wheel(n))
                }
            }
        }
    }

    fn key_event(&mut self, code: u8) {
        let mods = self.mods();
        if !self.locked() {
            if mods & ALT != 0 && code == key::TAB {
                let normal: Vec<u32> = self.wins.iter().filter(|w| w.kind == Kind::Normal && w.shown).map(|w| w.id).collect();
                if let Some(&id) = normal.first() {
                    self.activate(id); // bottom to top: cycles through all
                }
                return;
            }
            if mods & ALT != 0 && code == key::F1 + 3 {
                let id = self.active;
                return self.win(id).map_or((), |w| w.send(Ev::Close));
            }
        }
        if code >= 0xE0 {
            return;
        }
        let shift = (mods & SHIFT != 0) ^ (self.caps && (key::A..key::A + 26).contains(&code));
        let id = self.active;
        if let Some(w) = self.win(id) {
            w.send(Ev::Key { code, ch: input::to_char(code, shift), mods });
        }
    }

    /// Topmost window whose frame contains a point.
    fn under(&self, p: (i32, i32)) -> Option<u32> {
        let hit = |w: &&Win| w.visible() && w.frame().contains(p.0, p.1);
        let top = self.wins.iter().rev().find(hit)?;
        (!self.locked() || top.kind == Kind::Lock).then_some(top.id)
    }

    fn pointer(&mut self, x: i32, y: i32) {
        let (ox, oy) = self.cursor;
        self.cursor = (x.clamp(0, self.back.w - 1), y.clamp(0, self.back.h - 1));
        let (x, y) = self.cursor;
        if (x, y) == (ox, oy) {
            return;
        }
        self.harm(rect(ox, oy, CURSOR_W, CURSOR_H));
        self.harm(rect(x, y, CURSOR_W, CURSOR_H));
        match self.grab {
            Some(Grab::Move { id, dx, dy }) => {
                self.harm_window(id);
                let work = self.work();
                if let Some(w) = self.win(id) {
                    w.at.x = (x - dx).clamp(60 - w.at.w, work.w - 60);
                    w.at.y = (y - dy).clamp(TITLE_H, work.bottom());
                }
                self.harm_window(id);
            }
            Some(Grab::Resize { id, outline }) => {
                let mut o = outline;
                (o.w, o.h) = ((x - o.x).max(MIN.0), (y - o.y).max(MIN.1 + TITLE_H));
                self.harm(outline.inset(-2));
                self.harm(o.inset(-2));
                self.grab = Some(Grab::Resize { id, outline: o });
            }
            Some(Grab::Client(id)) => {
                if let Some(w) = self.win(id) {
                    w.send(Ev::Move { x: x - w.at.x, y: y - w.at.y });
                }
            }
            None => {
                let over = self.under(self.cursor);
                if over != self.hover {
                    if let Some(w) = self.hover.and_then(|h| self.win(h)) {
                        w.send(Ev::Leave);
                        let f = w.frame();
                        self.harm(rect(f.x, f.y, f.w, TITLE_H));
                    }
                    self.hover = over;
                }
                if let Some(w) = over.and_then(|id| self.win(id)) {
                    if w.at.contains(x, y) {
                        w.send(Ev::Move { x: x - w.at.x, y: y - w.at.y });
                    } else {
                        let f = w.frame(); // title bar buttons react to hover
                        self.harm(rect(f.right() - 110, f.y, 110, TITLE_H));
                    }
                }
            }
        }
    }

    fn press(&mut self, button: u8) {
        let (x, y) = self.cursor;
        let Some(id) = self.under((x, y)) else {
            return self.set_active(0); // the desktop itself
        };
        if self.win(id).is_some_and(|w| w.kind != Kind::Panel) && self.active != id {
            self.activate(id);
        }
        let Some(w) = self.win(id) else { return };
        if w.at.contains(x, y) {
            let grip = w.decorated() && x >= w.at.right() - GRIP && y >= w.at.bottom() - GRIP;
            if grip && button == 0 {
                let outline = w.frame();
                w.restore = None;
                self.grab = Some(Grab::Resize { id, outline });
            } else {
                w.send(Ev::Down { x: x - w.at.x, y: y - w.at.y, button });
                self.grab = Some(Grab::Client(id));
            }
        } else if button == 0 {
            if w.button(0).contains(x, y) {
                w.send(Ev::Close);
            } else if w.button(1).contains(x, y) {
                self.toggle_maximize(id);
            } else if w.button(2).contains(x, y) {
                self.minimize(id);
            } else {
                self.grab = Some(Grab::Move { id, dx: x - w.at.x, dy: y - w.at.y });
            }
        }
    }

    fn release(&mut self, button: u8) {
        let (x, y) = self.cursor;
        match self.grab.take_if(|_| button == 0 || self.buttons == 0) {
            Some(Grab::Client(id)) => {
                if let Some(w) = self.win(id) {
                    w.send(Ev::Up { x: x - w.at.x, y: y - w.at.y, button });
                }
            }
            Some(Grab::Resize { id, outline }) => {
                self.harm(outline.inset(-2));
                self.set_size(id, rect(outline.x, outline.y + TITLE_H, outline.w, outline.h - TITLE_H));
            }
            _ => {}
        }
    }

    // ----- drawing -----------------------------------------------------------------------

    fn render(&mut self) {
        for r in core::mem::take(&mut self.damage) {
            let full = self.back.bounds();
            self.back.clip = r;
            // Start from the topmost window that hides everything below it.
            let first = self
                .wins
                .iter()
                .rposition(|w| w.visible() && matches!(w.kind, Kind::Normal | Kind::Lock) && w.at.inset(if w.kind == Kind::Lock { 0 } else { CORNER }).intersect(&r) == r);
            if first.is_none() {
                let (bg, w) = (&self.wallpaper, self.back.w);
                self.back.blit(bg, w, full, 0, 0);
            }
            for i in first.unwrap_or(0)..self.wins.len() {
                if self.wins[i].visible() && !self.wins[i].extent().intersect(&r).is_empty() {
                    let (w, active) = (&self.wins[i], self.wins[i].id == self.active);
                    draw_window(&mut self.back, w, active, self.fonts, self.cursor, &r);
                }
            }
            if let Some(Grab::Resize { outline, .. }) = self.grab {
                self.back.rborder(outline, CORNER, ACCENT);
                self.back.rborder(outline.inset(1), CORNER, ACCENT);
            }
            self.back.clip = full;
            self.screen.show(&self.back, r, self.cursor);
        }
    }
}

fn draw_window(c: &mut Canvas, w: &Win, active: bool, f: Fonts, mouse: (i32, i32), r: &Rect) {
    if w.decorated() {
        let fr = w.frame();
        c.shadow(fr.shift(0, 4), CORNER, SHADOW - 6, if active { 150 } else { 90 });
        let bar = rect(fr.x, fr.y, fr.w, TITLE_H);
        let bg = if active { TITLEBAR } else { mix(TITLEBAR, WINDOW, 160) };
        let clip = c.clip;
        c.clip = clip.intersect(&bar);
        c.rrect(rect(bar.x, bar.y, bar.w, TITLE_H + CORNER), CORNER, bg);
        c.clip = clip;
        let title = f.fit(Face::Bold, &w.title, bar.w - 140);
        f.draw(c, Face::Bold, bar.x + 14, bar.y + (TITLE_H - f.line(Face::Bold)) / 2, &title, if active { TEXT } else { FAINT });
        for (n, icon) in [(0, Icon::Close), (1, Icon::Maximize), (2, Icon::Minimize)] {
            let b = w.button(n);
            let hot = b.contains(mouse.0, mouse.1);
            if hot {
                c.rrect(b.center(24, 24), 6, if n == 0 { DANGER } else { RAISED_HI });
            }
            let col = if hot { TEXT } else if active { DIM } else { FAINT };
            icons::draw(c, icon, b.center(16, 16), 20, if hot && n == 0 { INK } else { col });
        }
    }
    let area = w.at.intersect(r);
    if area.is_empty() {
        return;
    }
    let s = &w.surface;
    let mut line = vec![0u32; area.w as usize];
    let round = if w.decorated() { CORNER } else { 0 };
    for y in area.y..area.bottom() {
        let sy = y - w.at.y;
        let have = if sy < s.h { (s.w - (area.x - w.at.x)).clamp(0, area.w) } else { 0 };
        if have > 0 {
            s.map.read_u32s((sy as usize * s.w as usize + (area.x - w.at.x) as usize) * 4, &mut line[..have as usize]);
        }
        line[have.max(0) as usize..].fill(WINDOW); // not drawn yet while growing
        let up = w.at.bottom() - 1 - y;
        let blended = matches!(w.kind, Kind::Panel | Kind::Popup { .. });
        let row = c.row(y, area.x, area.w);
        if blended {
            row.iter_mut().zip(&line).for_each(|(d, s)| *d = blend(*d, *s, 255));
        } else if up < round {
            for (i, (d, s)) in row.iter_mut().zip(&line).enumerate() {
                let x = area.x + i as i32 - w.at.x;
                *d = blend(*d, s | 0xFF00_0000, ui::corner(x.min(w.at.w - 1 - x), up, round));
            }
        } else {
            row.copy_from_slice(&line);
        }
    }
    if w.decorated() {
        c.rborder(w.frame(), CORNER, if active { alpha(ACCENT, 70) } else { LINE });
    }
}

const CURSOR_W: i32 = 13;
const CURSOR_H: i32 = 20;
/// `#` outline, `.` fill.
const CURSOR: [&[u8; 13]; 20] = [
    b"#            ", b"##           ", b"#.#          ", b"#..#         ", b"#...#        ", b"#....#       ",
    b"#.....#      ", b"#......#     ", b"#.......#    ", b"#........#   ", b"#.........#  ", b"#..........# ",
    b"#......######", b"#...#..#     ", b"#..##..#     ", b"#.#  #..#    ", b"##   #..#    ", b"#     #..#   ",
    b"      #..#   ", b"       ##    ",
];

impl Screen {
    /// Copy a finished region to video memory, laying the pointer over it.
    fn show(&self, c: &Canvas, r: Rect, cur: (i32, i32)) {
        let s = self.scale as usize;
        let mut line = vec![0u32; r.w as usize * s];
        for y in r.y..r.bottom() {
            let at = (y * c.w + r.x) as usize;
            let src = &c.px[at..at + r.w as usize];
            if s == 1 {
                line.copy_from_slice(src);
            } else {
                line.chunks_exact_mut(s).zip(src).for_each(|(d, p)| d.fill(*p));
            }
            if (cur.1..cur.1 + CURSOR_H).contains(&y) {
                for (i, k) in CURSOR[(y - cur.1) as usize].iter().enumerate() {
                    let x = cur.0 + i as i32 - r.x;
                    if *k != b' ' && x >= 0 && x < r.w {
                        let col = if *k == b'#' { 0x0005_0810 } else { 0x00FF_FFFF };
                        line[x as usize * s..(x as usize + 1) * s].fill(col);
                    }
                }
            }
            if self.swap {
                line.iter_mut().for_each(|p| *p = *p & 0xFF00 | *p >> 16 & 0xFF | (*p & 0xFF) << 16);
            }
            for k in 0..s {
                let at = ((y as usize * s + k) * self.stride + r.x as usize * s) * 4;
                self.fb.write_u32s(at, &line);
            }
        }
    }
}

/// The night sky, with Orion in it.
fn wallpaper(w: i32, h: i32) -> Vec<u32> {
    let mut c = Canvas::new(w as u32, h as u32);
    let mut seed = 0x1234_5678u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let lattice: Vec<u8> = (0..64 * 64).map(|_| rnd() as u8).collect();
    // Smooth value noise, 0..=255, at 1/256 lattice steps.
    let noise = |x: i32, y: i32| {
        let g = |i: i32, j: i32| lattice[((j & 63) * 64 + (i & 63)) as usize] as i32;
        let ease = |t: i32| t * t * (768 - 2 * t) >> 16;
        let (i, j, u, v) = (x >> 8, y >> 8, ease(x & 255), ease(y & 255));
        let a = g(i, j) * (256 - u) + g(i + 1, j) * u;
        let b = g(i, j + 1) * (256 - u) + g(i + 1, j + 1) * u;
        (a * (256 - v) + b * v) >> 16
    };
    for y in 0..h {
        let base = mix(rgb(0x060814), rgb(0x161430), (y * 256 / h) as u32);
        for x in 0..w {
            let (u, v) = (x * 1024 / h, y * 1024 / h);
            let n = (noise(u * 2, v * 2) * 4 + noise(u * 5 + 900, v * 5) * 2 + noise(u * 11, v * 11 + 77)) / 7;
            // A diagonal band of nebula, blue towards the top, rose below.
            let band = 256 - ((u + v * 2 - 1700).abs() * 2 / 7).min(256);
            let glow = ((n - 92).max(0) * band / 150).min(150) as u32;
            let tint = mix(rgb(0x3552A8), rgb(0xA8457A), (v * 256 / 1024).clamp(0, 256) as u32);
            c.px[(y * w + x) as usize] = blend(base, alpha(tint, glow), 255);
        }
    }
    for _ in 0..w * h / 2600 {
        let (x, y, m) = ((rnd() % w as u32) as i32, (rnd() % h as u32) as i32, rnd() % 100);
        c.dot(x, y, rgb(0xDDE6FF), 40 + m * 2);
        if m > 92 {
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                c.dot(x + dx, y + dy, rgb(0xDDE6FF), 60);
            }
        }
    }
    // Betelgeuse, Bellatrix, the belt, Saiph, Rigel: position in thousandths
    // of the height from the centre, size, colour.
    let stars = [
        (-120, -230, 5, WARM),
        (105, -190, 4, ACCENT_HI),
        (48, 2, 4, ACCENT_HI),
        (0, 22, 4, ACCENT_HI),
        (-50, 42, 4, ACCENT_HI),
        (-85, 245, 4, ACCENT_HI),
        (145, 205, 6, ACCENT),
    ];
    let pos = |i: usize| (w * 68 / 100 + stars[i].0 * h / 1000, h * 45 / 100 + stars[i].1 * h / 1000);
    for (a, b) in [(0, 1), (0, 4), (1, 2), (2, 3), (3, 4), (4, 5), (2, 6), (5, 6)] {
        c.line(pos(a), pos(b), 1, alpha(rgb(0x9FB4F0), 46));
    }
    for (i, s) in stars.iter().enumerate() {
        let (x, y) = pos(i);
        for g in (1..=6).rev() {
            c.circle(x, y, s.2 * g, alpha(s.3, 16));
        }
        c.circle(x, y, s.2, s.3);
        c.circle(x, y, s.2 - 2, rgb(0xFFFFFF));
    }
    c.px
}
