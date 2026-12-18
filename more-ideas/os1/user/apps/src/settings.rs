//! Settings: AI providers, network status and accounts.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use apps::{App, Gui, cmd};
use ostd::{Notif, env, time};
use proto::auth::{Auth, Status};
use proto::llm::{Llm, Provider, ProviderStatus};
use proto::net::{self, Net};
use ui::theme::*;
use ui::{Button, Face, Rect, TextEdit, Ui, rect};

ostd::entry!(main);

struct Form {
    status: ProviderStatus,
    key: TextEdit,
    model: TextEdit,
}

struct Settings {
    llm: Llm,
    net: Net,
    auth: Auth,
    tab: usize,
    forms: Vec<Form>,
    accounts: Option<Status>,
    network: net::Status,
    name: TextEdit,
    password: TextEdit,
    mine: TextEdit,
    message: String,
    good: bool,
    user: String,
}

fn main() {
    let wake = Notif::new().expect("notification");
    apps::run("Settings", 660, 500, &wake, |_: &Gui| {
        let mut s = Settings {
            llm: Llm(env::client("llm").expect("llm")),
            net: Net(env::client("net").expect("net")),
            auth: Auth(env::client("auth").expect("auth")),
            tab: 0,
            forms: Vec::new(),
            accounts: None,
            network: net::Status::default(),
            name: TextEdit::default(),
            password: TextEdit::default(),
            mine: TextEdit::default(),
            message: String::new(),
            good: true,
            user: env::arg("user").unwrap_or("").into(),
        };
        s.reload();
        s
    });
}

impl App for Settings {
    fn deadline(&self) -> u64 {
        if self.tab == 1 { time::after(2 * time::SEC) } else { time::FOREVER }
    }
    fn draw(&mut self, ui: &mut Ui) {
        let mut r = ui.c.bounds();
        let mut side = r.take_left(150);
        ui.c.fill(side, PANEL);
        side.take_top(12);
        for (i, t) in ["AI providers", "Network", "Accounts", "About"].iter().enumerate() {
            let b = side.take_top(40);
            let kind = if self.tab == i { Button::Normal } else { Button::Quiet };
            if ui.button(rect(b.x + 8, b.y + 3, b.w - 16, b.h - 6), t, kind) {
                self.tab = i;
                self.message.clear();
                *ui.focus = 0;
                self.reload();
            }
        }
        let mut r = r.inset(24);
        let m = r.take_bottom(24);
        ui.label(Face::Body, m, &self.message, if self.good { GOOD } else { DANGER });
        match self.tab {
            0 => self.providers(ui, r),
            1 => self.draw_network(ui, r),
            2 => self.draw_accounts(ui, r),
            _ => about(ui, r),
        }
    }
}

impl Settings {
    fn reload(&mut self) {
        let list = self.llm.status().unwrap_or_default();
        let form = |status: ProviderStatus| Form { key: TextEdit::default(), model: TextEdit::new(&status.model), status };
        self.forms = list.into_iter().map(form).collect();
        self.accounts = self.auth.status().ok();
        self.network = self.net.status().unwrap_or_default();
    }
    fn say(&mut self, good: bool, m: &str) {
        (self.message, self.good) = (m.into(), good);
    }

    fn providers(&mut self, ui: &mut Ui, mut r: Rect) {
        ui.text(Face::Title, r.x, r.y, "AI providers", TEXT);
        r.take_top(34);
        let note = "Keys are stored on this computer and can only be read by the AI gateway, not by apps or the assistant.";
        let h = ui.paragraph(Face::Small, r, note, DIM);
        r.take_top(h + 12);
        let mut save = None;
        for f in &mut self.forms {
            let c = r.take_top(148);
            r.take_top(12);
            ui.card(c);
            let claude = f.status.provider == Provider::Claude;
            let (who, hint) = if claude {
                ("Anthropic API", "Key from platform.claude.com (sk-ant-…)")
            } else {
                ("OpenAI API", "Key from platform.openai.com (sk-…)")
            };
            let x = ui.text(Face::Bold, c.x + 16, c.y + 12, f.status.provider.name(), if claude { WARM } else { GOOD });
            ui.text(Face::Small, x + 10, c.y + 14, who, DIM);
            let (state, color) = if f.status.has_key { ("Key saved", GOOD) } else { ("No key", FAINT) };
            ui.text(Face::Small, c.right() - 80, c.y + 14, state, color);
            let enter = ui.field(rect(c.x + 16, c.y + 40, c.w - 32, 38), &mut f.key, hint, true);
            let enter2 = ui.field(rect(c.x + 16, c.y + 92, c.w - 122, 38), &mut f.model, "Model", false);
            if ui.button(rect(c.right() - 96, c.y + 92, 80, 38), "Save", Button::Primary) || enter || enter2 {
                let key = (!f.key.text.trim().is_empty()).then(|| f.key.take());
                save = Some((f.status.provider, key, Some(f.model.text.clone())));
            }
        }
        if let Some((p, key, model)) = save {
            match self.llm.configure(p, key, model) {
                Ok(()) => self.say(true, "Saved"),
                Err(e) => self.say(false, &format!("Could not save: {}", cmd::explain(e))),
            }
            self.reload();
        }
    }

    fn draw_network(&mut self, ui: &mut Ui, mut r: Rect) {
        self.network = self.net.status().unwrap_or_default();
        let s = &self.network;
        ui.text(Face::Title, r.x, r.y, "Network", TEXT);
        r.take_top(40);
        if !s.present {
            let t = "No supported network card was found. Orion 0.1 drives Intel gigabit Ethernet; Wi-Fi is not supported yet.";
            ui.paragraph(Face::Body, r, t, DIM);
            return;
        }
        let ip = |a: Option<[u8; 4]>| a.map_or("Waiting…".into(), |a| format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3]));
        let mac: Vec<String> = s.mac.iter().map(|b| format!("{b:02x}")).collect();
        let rows = [
            ("Connection", String::from(if s.addr.is_some() { "Connected" } else { "Waiting for an address" })),
            ("Address", ip(s.addr)),
            ("Router", ip(s.gateway)),
            ("Name server", ip(s.dns)),
            ("Hardware address", mac.join(":")),
            ("Received", cmd::size(s.rx_bytes)),
            ("Sent", cmd::size(s.tx_bytes)),
        ];
        let c = r.take_top(rows.len() as i32 * 34 + 12);
        ui.card(c);
        for (i, (k, v)) in rows.iter().enumerate() {
            let y = c.y + 14 + i as i32 * 34;
            ui.text(Face::Body, c.x + 16, y, k, DIM);
            ui.text(Face::Body, c.x + 170, y, v, TEXT);
        }
    }

    fn draw_accounts(&mut self, ui: &mut Ui, mut r: Rect) {
        ui.text(Face::Title, r.x, r.y, "Accounts", TEXT);
        r.take_top(40);
        let Some(a) = self.accounts.clone() else { return };
        if a.live {
            let t = "This is a live session. Accounts are created when Orion is installed.";
            ui.paragraph(Face::Body, r, t, DIM);
            return;
        }
        for u in &a.users {
            let c = r.take_top(36);
            ui.label(Face::Bold, c, u, TEXT);
            if *u == self.user {
                ui.label(Face::Small, rect(c.x + 160, c.y, 100, c.h), "signed in", GOOD);
            }
        }
        r.take_top(10);
        ui.text(Face::Bold, r.x, r.y, "Add an account", DIM);
        r.take_top(28);
        let mut row = |ui: &mut Ui, e: &mut TextEdit, hint, secret| {
            let f = r.take_top(48);
            ui.field(rect(f.x, f.y, 300, 38), e, hint, secret)
        };
        row(ui, &mut self.name, "User name", false);
        row(ui, &mut self.password, "Password", true);
        let go = row(ui, &mut self.mine, "Your own password, to confirm", true);
        if ui.button(rect(r.x, r.y + 4, 140, 38), "Add account", Button::Primary) || go {
            let me = (self.user.clone(), self.mine.take());
            match self.auth.create_user(self.name.text.trim(), &self.password.text, Some(me)) {
                Ok(()) => {
                    self.name.take();
                    self.password.take();
                    self.say(true, "Account added");
                    self.reload();
                }
                Err(ostd::Error::Denied) => self.say(false, "Your password is not right."),
                Err(ostd::Error::Exists) => self.say(false, "That name is taken."),
                Err(_) => self.say(false, "Use lower-case letters, digits and dashes for the name."),
            }
        }
    }
}

fn about(ui: &mut Ui, mut r: Rect) {
    ui.text(Face::Head, r.x, r.y, "Orion", TEXT);
    ui.text(Face::Body, r.x, r.y + 40, concat!("Version ", env!("CARGO_PKG_VERSION")), DIM);
    r.take_top(76);
    let t = "A capability-based operating system written in Rust. The kernel is small and mostly safe code; drivers, \
             the file system, the network stack and the desktop are separate processes that hold only the \
             capabilities they need.\n\nFonts: Inter and JetBrains Mono, under the SIL Open Font License.";
    ui.paragraph(Face::Body, r, t, DIM);
}
