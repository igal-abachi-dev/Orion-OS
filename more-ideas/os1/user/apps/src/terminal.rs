//! Terminal: the command interpreter with a scroll-back, history and `ask`.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, string::String, vec, vec::Vec};
use apps::{App, Gui, cmd};
use ostd::{Notif, env};
use proto::llm::{Block, Event, Llm, Msg, Prompt, Provider, Role};
use proto::{fs::Fs, net::Net, sys::Sys};
use ui::theme::*;
use ui::{Face, Scroll, TextEdit, Ui, code, rect};

ostd::entry!(main);

struct Terminal {
    env: cmd::Env,
    llm: Option<Llm>,
    wake: Notif,
    prompt: String,
    out: Vec<(String, u32)>,
    input: TextEdit,
    history: Vec<String>,
    at: usize,
    scroll: Scroll,
    asking: Option<u32>,
    quit: bool,
}

fn main() {
    let wake = Notif::new().expect("notification");
    let mine = Notif(wake.0.dup().expect("dup"));
    apps::run("Terminal", 760, 480, &wake, |_: &Gui| {
        let env_ = cmd::Env {
            home: Fs(env::client("home").expect("home")),
            cwd: "/".into(),
            sys: env::client("sys").ok().map(Sys),
            net: env::client("net").ok().map(Net),
        };
        Terminal {
            env: env_,
            llm: env::client("llm").ok().map(Llm),
            wake: mine,
            prompt: format!("{}@orion", env::arg("user").unwrap_or("user")),
            out: vec![
                (format!("Orion {}. Type help for commands, or ask followed by a question.", env!("CARGO_PKG_VERSION")), DIM),
                (String::new(), DIM),
            ],
            input: TextEdit::default(),
            history: Vec::new(),
            at: 0,
            scroll: Scroll { y: 0, stick: true },
            asking: None,
            quit: false,
        }
    });
}

impl Terminal {
    fn print(&mut self, s: &str, c: u32) {
        for l in s.lines() {
            self.out.push((l.into(), c));
        }
        let extra = self.out.len().saturating_sub(2000);
        self.out.drain(..extra);
    }
    fn ps1(&self) -> String {
        format!("{} ~{} $ ", self.prompt, self.env.cwd.trim_end_matches('/'))
    }

    fn enter(&mut self) {
        let line = self.input.take();
        let shown = self.ps1() + &line;
        self.out.push((shown, ACCENT));
        self.scroll.stick = true;
        let t = line.trim();
        if t.is_empty() {
            return;
        }
        if self.history.last().is_none_or(|l| l != t) {
            self.history.push(t.into());
        }
        self.at = self.history.len();
        match t.split_once(' ').unwrap_or((t, "")) {
            ("clear", _) => self.out.clear(),
            ("exit", _) => self.quit = true,
            ("ask" | "claude" | "codex", q) => self.ask(t.split(' ').next().unwrap_or(""), q),
            _ => match self.env.run(t) {
                Ok(o) => self.print(&o, TEXT),
                Err(e) => self.print(&e, DANGER),
            },
        }
    }

    fn ask(&mut self, how: &str, question: &str) {
        if question.trim().is_empty() {
            return self.print("usage: ask <question>   (or claude ..., codex ...)", DANGER);
        }
        let Some(llm) = &self.llm else { return self.print("no access to language models", DANGER) };
        let ready = |p| llm.status().is_ok_and(|l| l.iter().any(|s| s.provider == p && s.has_key));
        let provider = match how {
            "claude" => Provider::Claude,
            "codex" => Provider::Codex,
            _ if !ready(Provider::Claude) && ready(Provider::Codex) => Provider::Codex,
            _ => Provider::Claude,
        };
        let p = Prompt {
            provider,
            system: "You answer questions inside a text terminal. Be brief and use plain text without Markdown.".into(),
            tools: Vec::new(),
            messages: vec![Msg { role: Role::User, blocks: vec![Block::Text(question.into())] }],
        };
        match llm.start(&p, &self.wake) {
            Ok(s) => {
                self.asking = Some(s);
                self.out.push((String::new(), WARM));
            }
            Err(e) => self.print(cmd::explain(e), DANGER),
        }
    }
}

impl App for Terminal {
    fn draw(&mut self, ui: &mut Ui) {
        let keys = core::mem::take(&mut ui.input.keys);
        for k in keys {
            match k.code {
                code::ENTER if self.asking.is_none() => self.enter(),
                code::UP if self.at > 0 => {
                    self.at -= 1;
                    self.input = TextEdit::new(&self.history[self.at]);
                }
                code::DOWN => {
                    self.at = (self.at + 1).min(self.history.len());
                    self.input = TextEdit::new(self.history.get(self.at).map_or("", |s| s));
                }
                _ if k.ctrl && k.ch == Some('c') => {
                    if let (Some(s), Some(l)) = (self.asking.take(), &self.llm) {
                        l.cancel(s);
                    }
                    self.input.take();
                }
                _ if k.ctrl && k.ch == Some('l') => self.out.clear(),
                _ => drop(self.input.key(&k)),
            }
            ui.hot = true;
        }
        let all = ui.c.bounds();
        ui.c.fill(all, FIELD);
        let (f, line) = (ui.f, ui.f.line(Face::Mono));
        let ps1 = self.ps1();
        let (out, input, busy) = (&self.out, &self.input, self.asking.is_some());
        let mut scroll = self.scroll;
        ui.scroll(all.inset(10), &mut scroll, |ui, r| {
            let mut y = r.y;
            for (s, c) in out {
                for l in f.wrap(Face::Mono, s, r.w - 10) {
                    if y + line > 0 && y < all.h {
                        ui.text(Face::Mono, r.x, y, &s[l], *c);
                    }
                    y += line;
                }
            }
            if !busy {
                let x = ui.text(Face::Mono, r.x, y, &ps1, ACCENT);
                ui.text(Face::Mono, x, y, &input.text, TEXT);
                let cx = x + f.width(Face::Mono, &input.text[..input.at]);
                ui.c.fill(rect(cx, y, 2, line), if ui.active { WARM } else { FAINT });
                y += line;
            }
            y - r.y
        });
        self.scroll = scroll;
    }

    fn signal(&mut self, _: u64) {
        let (Some(id), Some(llm)) = (self.asking, &self.llm) else { return };
        for e in llm.poll(id).unwrap_or_default() {
            match e {
                Event::Text(t) => {
                    for (i, part) in t.split('\n').enumerate() {
                        if i > 0 {
                            self.out.push((String::new(), WARM));
                        }
                        if let Some(l) = self.out.last_mut() {
                            l.0.push_str(part);
                        }
                    }
                }
                Event::Done { .. } => self.asking = None,
                Event::Failed(m) => {
                    self.asking = None;
                    self.print(&m, DANGER);
                }
                _ => {}
            }
        }
        self.scroll.stick = true;
    }
    fn done(&self) -> bool {
        self.quit
    }
}
