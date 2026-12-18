//! Application framework: connects a window to the immediate-mode widgets.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod clock;
pub mod cmd;
pub mod edit;
pub mod md;

use ostd::{Client, Notif, Result, env, time};
use proto::win::{ALT, CTRL, Ev, Kind, SHIFT, Window};
use ui::{Canvas, Fonts, Input, Key, Ui, theme};

/// Notification bit set by the compositor when a window has events.
pub const WINDOW: u64 = 1;

/// The connection to the compositor.
pub struct Gui {
    pub client: Client,
    pub fonts: Fonts<'static>,
    pub size: (u32, u32),
}
impl Gui {
    pub fn new(client: Client) -> Result<Gui> {
        let (w, h, raw) = Window::fonts(&client)?;
        Ok(Gui { client, fonts: Fonts::new(raw).ok_or(ostd::Error::Protocol)?, size: (w, h) })
    }
    pub fn open(&self, title: &str, w: u32, h: u32, kind: Kind, wake: &Notif) -> Result<Pane> {
        let win = Window::open(self.client.dup()?, title, w, h, kind, wake)?;
        let c = Canvas::new(win.w, win.h);
        Ok(Pane { win, c, fonts: self.fonts, input: Input::default(), focus: 0, active: true, back: theme::WINDOW })
    }
}

/// A window with its canvas and the input gathered since the last frame.
pub struct Pane {
    pub win: Window,
    c: Canvas,
    fonts: Fonts<'static>,
    input: Input,
    pub focus: usize,
    pub active: bool,
    /// Colour the canvas is cleared to.
    pub back: u32,
}

impl Pane {
    /// Collect pending events. Returns those the widgets do not consume.
    pub fn pump(&mut self) -> alloc::vec::Vec<Ev> {
        let mut rest = alloc::vec::Vec::new();
        for e in self.win.events() {
            let i = &mut self.input;
            match e {
                Ev::Move { x, y } => i.mouse = (x, y),
                Ev::Down { x, y, button: 0 } => {
                    i.mouse = (x, y);
                    (i.down, i.press) = (true, Some((x, y)));
                }
                Ev::Up { x, y, button: 0 } => {
                    i.mouse = (x, y);
                    i.down = false;
                    i.click = i.press.map(|p| (p, (x, y)));
                }
                Ev::Wheel(n) => i.wheel += n,
                Ev::Leave => i.mouse = (-1, -1),
                Ev::Key { code, ch, mods } => {
                    let on = |m| mods & m != 0;
                    i.keys.push(Key { code, ch, ctrl: on(CTRL), shift: on(SHIFT), alt: on(ALT) })
                }
                Ev::Focus(on) => {
                    self.active = on;
                    rest.push(e);
                }
                Ev::Resize { .. } => {
                    if self.win.resized().is_ok() {
                        self.c = Canvas::new(self.win.w, self.win.h);
                    }
                }
                e => rest.push(e),
            }
        }
        rest
    }

    /// Draw a frame with the gathered input, and once more if that input may
    /// have changed what the frame should look like.
    pub fn frame(&mut self, mut f: impl FnMut(&mut Ui)) {
        for _ in 0..3 {
            self.c.px.fill(self.back);
            let input = self.input.clone();
            let mut ui = Ui::new(&mut self.c, self.fonts, input, &mut self.focus, self.active);
            f(&mut ui);
            ui.finish();
            let again = ui.hot || self.input.click.is_some() || self.input.wheel != 0 || !self.input.keys.is_empty();
            let i = &mut self.input;
            (i.click, i.wheel) = (None, 0);
            i.keys.clear();
            if !i.down {
                i.press = None;
            }
            if !again {
                break;
            }
        }
        self.win.present(&self.c.px);
    }
}

/// A single-window application.
pub trait App {
    fn draw(&mut self, ui: &mut Ui);
    /// Other notification bits arrived (data from a server, for example).
    fn signal(&mut self, _bits: u64) {}
    /// Called after each frame, for work that must not delay drawing.
    fn tick(&mut self) {}
    /// When to redraw even if nothing happens.
    fn deadline(&self) -> u64 {
        time::FOREVER
    }
    /// The window's close button; return false to stay open.
    fn close(&mut self) -> bool {
        true
    }
    fn done(&self) -> bool {
        false
    }
}

pub fn run<A: App>(title: &str, w: u32, h: u32, wake: &Notif, make: impl FnOnce(&Gui) -> A) {
    let gui = env::client("win").and_then(Gui::new).expect("cannot reach the compositor");
    let mut app = make(&gui);
    let mut p = gui.open(title, w, h, Kind::Normal, wake).expect("cannot open a window");
    loop {
        p.frame(|ui| app.draw(ui));
        if app.done() {
            return;
        }
        app.tick();
        let bits = wake.wait(app.deadline()).unwrap_or(0);
        if bits & !WINDOW != 0 {
            app.signal(bits & !WINDOW);
        }
        for e in p.pump() {
            if e == Ev::Close && app.close() {
                return;
            }
        }
    }
}
