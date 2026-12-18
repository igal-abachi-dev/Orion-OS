//! The installer: partitions a disk, writes the boot files and creates the
//! system volume with its first account. It runs with the block devices and
//! the boot archive, and nothing else.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use apps::{App, Gui, cmd::size};
use disk::gpt::{self, Partition};
use disk::{Dev, Part, fat};
use ostd::{BootFs, Mem, Notif, env, println, time};
use proto::auth::{USERS, User, encode_users, valid_name};
use proto::blk::{Disk, Volume};
use proto::{reg::Registry, sys::Sys};
use ui::icons::{self, Icon};
use ui::theme::*;
use ui::{Button, Face, Rect, TextEdit, Ui, alpha, rect};

ostd::entry!(main);

const MIN_SECTORS: u64 = 512 << 11; // 512 MiB

struct Found {
    name: String,
    model: String,
    sectors: u64,
    /// Names of partitions that would be lost.
    parts: Vec<String>,
}

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Disk,
    Account,
    Confirm,
    Working(usize),
    Done,
}

struct Installer {
    reg: Registry,
    sys: Sys,
    bootfs: &'static [u8],
    disks: Vec<Found>,
    pick: usize,
    page: Page,
    name: TextEdit,
    password: TextEdit,
    again: TextEdit,
    host: TextEdit,
    sure: bool,
    error: String,
    job: Option<Job>,
}

/// State carried from one installation step to the next.
struct Job {
    disk: Option<Disk>,
    esp: (u64, u64),
    root: (u64, u64),
    root_id: [u8; 16],
}
impl Job {
    fn volume(&mut self) -> Result<Volume, String> {
        let disk = self.disk.take().ok_or("The disk is not open.")?;
        Ok(Volume { disk, first: self.root.0, len: self.root.1 - self.root.0 + 1 })
    }
}

const STEPS: [&str; 4] =
    ["Creating partitions", "Writing the boot files", "Creating the system volume", "Creating your account"];

fn main() {
    let wake = Notif::new().expect("notification");
    apps::run("Install Orion", 640, 480, &wake, |_: &Gui| {
        let reg = Registry::get();
        Installer {
            sys: Sys(env::client("sys").expect("sys")),
            bootfs: Mem(env::take("bootfs").expect("bootfs")).map_ro().expect("bootfs").leak_immutable(),
            disks: scan(&reg),
            reg,
            pick: 0,
            page: Page::Disk,
            name: TextEdit::default(),
            password: TextEdit::default(),
            again: TextEdit::default(),
            host: TextEdit::new("orion"),
            sure: false,
            error: String::new(),
            job: None,
        }
    });
}

fn scan(reg: &Registry) -> Vec<Found> {
    let mut v = Vec::new();
    for name in reg.list("block/").unwrap_or_default() {
        let Ok(mut d) = reg.open(&name).and_then(Disk::attach) else { continue };
        let label = |p: &Partition| if p.name.is_empty() { "unnamed".into() } else { p.name.clone() };
        let parts = gpt::read(&mut d).ok().flatten().unwrap_or_default();
        let parts = parts.iter().map(label).collect();
        v.push(Found { name, model: d.info.model.clone(), sectors: d.info.sectors, parts });
    }
    v
}

fn guid() -> [u8; 16] {
    let mut g = [0; 16];
    ostd::random(&mut g);
    (g[7], g[8]) = (g[7] & 0x0F | 0x40, g[8] & 0x3F | 0x80); // version 4
    g
}

fn say<E: core::fmt::Debug>(what: &'static str) -> impl Fn(E) -> String {
    move |e| format!("{what} ({e:?}).")
}

impl Installer {
    fn step(&mut self, n: usize) -> Result<(), String> {
        let now = time::unix_ns() / time::SEC;
        if n == 0 {
            let found = &self.disks[self.pick];
            let mut d = self.reg.open(&found.name).and_then(Disk::attach).map_err(say("Cannot open the disk"))?;
            let total = d.sectors();
            let esp_mib: u64 = if total >= 8 << 21 { 256 } else { 64 };
            let esp = (2048, 2048 + (esp_mib << 11) - 1);
            let (_, last) = gpt::usable(total);
            let root = (esp.1 + 1, ((last + 1) & !2047) - 1);
            let root_id = guid();
            let parts = [
                Partition { kind: gpt::ESP, id: guid(), first: esp.0, last: esp.1, name: "Orion Boot".into() },
                Partition { kind: gpt::ORION, id: root_id, first: root.0, last: root.1, name: "Orion System".into() },
            ];
            gpt::write(&mut d, guid(), &parts).map_err(say("Cannot write the partition table"))?;
            d.flush().map_err(say("The disk did not confirm the write"))?;
            self.job = Some(Job { disk: Some(d), esp, root, root_id });
            return Ok(());
        }
        let user = String::from(self.name.text.trim());
        let job = self.job.as_mut().ok_or("The disk is not open.")?;
        match n {
            1 => {
                let fs = BootFs::new(self.bootfs).ok_or("The boot archive is damaged.")?;
                let file = |n| fs.find(n).ok_or(format!("The installation media lacks {n}."));
                let (loader, kernel) = (file("loader")?, file("kernel")?);
                let id: String = job.root_id.iter().map(|b| format!("{b:02x}")).collect();
                let cfg = format!("# Orion boot options\nroot={id}\nhostname={}\n", self.host.text.trim());
                let dev = job.disk.as_mut().ok_or("The disk is not open.")?;
                let mut p = Part { dev, first: job.esp.0, len: job.esp.1 - job.esp.0 + 1 };
                let files = [
                    ("EFI/BOOT/BOOTX64.EFI", loader),
                    ("ORION/KERNEL.ELF", kernel),
                    ("ORION/BOOTFS.IMG", self.bootfs),
                    ("ORION/ORION.CFG", cfg.as_bytes()),
                ];
                let i = &job.root_id;
                let serial = u32::from_le_bytes([i[0], i[1], i[2], i[3]]);
                fat::format(&mut p, serial, &files).map_err(say("Cannot write the boot partition"))?;
                // Trust nothing: read every file back.
                for (n, data) in files {
                    let got = fat::read_file(&mut p, n).map_err(say("Cannot read back the boot partition"))?;
                    if got.as_deref() != Some(data) {
                        return Err(format!("{n} did not survive the round trip to the disk."));
                    }
                }
            }
            2 => {
                let mut fs = ofs::Fs::format(job.volume()?, "Orion System", now)
                    .map_err(say("Cannot create the system volume"))?;
                for d in ["/system", "/system/llm", "/home", &format!("/home/{user}")] {
                    fs.mkdir(d, now).map_err(say("Cannot create folders"))?;
                }
                let hello = format!(
                    "Welcome to Orion, {user}.\n\nThis is your home folder. Open the Assistant to work with\nClaude or Codex, or open the Terminal and type help.\n"
                );
                let path = format!("/home/{user}/welcome.txt");
                fs.write(&path, 0, hello.as_bytes(), true, now).map_err(say("Cannot write to the system volume"))?;
                fs.commit().map_err(say("Cannot save the system volume"))?;
                job.disk = Some(fs.into_disk().disk);
            }
            _ => {
                // Mounting again verifies what the previous step wrote.
                let mut fs = ofs::Fs::mount(job.volume()?).map_err(say("The new system volume cannot be read"))?;
                let u = User::new(&user, &self.password.text).map_err(say("Cannot create the account"))?;
                fs.write(USERS, 0, &encode_users(&[u]), true, now).map_err(say("Cannot save the account"))?;
                fs.commit().map_err(say("Cannot save the account"))?;
            }
        }
        Ok(())
    }

    fn account_problem(&self) -> Option<&'static str> {
        if !valid_name(self.name.text.trim()) || self.name.text.trim() == "live" {
            return Some("Choose a user name of lower-case letters, digits and dashes.");
        }
        if !valid_name(self.host.text.trim()) {
            return Some("Choose a computer name of lower-case letters, digits and dashes.");
        }
        if self.password.text.len() < 4 {
            return Some("Use a password of at least 4 characters.");
        }
        (self.password.text != self.again.text).then_some("The two passwords differ.")
    }
}

impl App for Installer {
    fn deadline(&self) -> u64 {
        if matches!(self.page, Page::Working(_)) && self.error.is_empty() { 1 } else { time::FOREVER }
    }
    fn close(&mut self) -> bool {
        !matches!(self.page, Page::Working(_)) || !self.error.is_empty()
    }
    fn tick(&mut self) {
        let Page::Working(n) = self.page else { return };
        if !self.error.is_empty() {
            return;
        }
        match self.step(n) {
            Ok(()) if n + 1 == STEPS.len() => {
                println!("installation complete");
                self.page = Page::Done;
            }
            Ok(()) => self.page = Page::Working(n + 1),
            Err(e) => {
                println!("installation failed: {e}");
                self.error = e;
            }
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        let mut r = ui.c.bounds().inset(28);
        let mut foot = r.take_bottom(40);
        let (next, back) = (foot.take_right(130), foot.take_left(90));
        let title = match self.page {
            Page::Disk => "Where should Orion go?",
            Page::Account => "Who will use this computer?",
            Page::Confirm => "Ready to install",
            Page::Working(_) => "Installing",
            Page::Done => "Orion is installed",
        };
        ui.text(Face::Head, r.x, r.y, title, TEXT);
        r.take_top(52);
        match self.page {
            Page::Disk => self.draw_disks(ui, r, next, foot),
            Page::Account => self.draw_account(ui, r, next, back),
            Page::Confirm => self.draw_confirm(ui, r, next, back),
            Page::Working(n) => {
                for (i, s) in STEPS.iter().enumerate() {
                    let b = r.take_top(38);
                    let dot = rect(b.x, b.y + 8, 22, 22);
                    if i < n {
                        icons::draw(ui.c, Icon::Check, dot, 36, GOOD);
                    } else {
                        let now = i == n && self.error.is_empty();
                        ui.c.circle(dot.x + 11, dot.y + 11, 5, if now { WARM } else { RAISED_HI });
                    }
                    ui.label(Face::Body, rect(b.x + 36, b.y, b.w - 36, b.h), s, if i <= n { TEXT } else { FAINT });
                }
                r.take_top(16);
                ui.progress(r.take_top(8), n as i32 * 1000 / STEPS.len() as i32);
                r.take_top(14);
                if !self.error.is_empty() {
                    ui.paragraph(Face::Body, r, &self.error, DANGER);
                    if ui.button(back, "Back", Button::Normal) {
                        self.page = Page::Confirm;
                    }
                }
            }
            Page::Done => {
                let who = self.name.text.trim();
                let t = format!("Remove the installation media and restart. You can then sign in as {who}.");
                ui.paragraph(Face::Body, r, &t, DIM);
                if ui.button(next, "Restart", Button::Primary) || ui.pressed(ui::code::ENTER) {
                    let _ = self.sys.power(true);
                }
            }
        }
    }
}

impl Installer {
    fn draw_disks(&mut self, ui: &mut Ui, mut r: Rect, next: Rect, foot: Rect) {
        if self.disks.is_empty() {
            let t = "No usable disk was found. Orion 0.1 supports NVMe and SATA (AHCI) disks with 512-byte sectors. \
                     Laptops set to Intel RST or RAID mode need to be switched to AHCI or NVMe in the firmware settings.";
            ui.paragraph(Face::Body, r, t, DIM);
            if ui.button(next, "Look again", Button::Normal) {
                self.disks = scan(&self.reg);
            }
            return;
        }
        for (i, d) in self.disks.iter().enumerate() {
            let c = r.take_top(74);
            r.take_top(10);
            ui.card(c);
            let on = i == self.pick;
            if on {
                ui.c.rborder(c, RADIUS + 2, ACCENT);
                ui.c.rborder(c.inset(1), RADIUS + 1, ACCENT);
            }
            icons::draw(ui.c, Icon::Disk, rect(c.x + 16, c.y + 19, 36, 36), 34, if on { ACCENT } else { DIM });
            ui.text(Face::Bold, c.x + 68, c.y + 16, &d.model, TEXT);
            let has = match d.parts.len() {
                0 => "no partitions found".into(),
                n => format!("{n} partition{}: {}", if n == 1 { "" } else { "s" }, d.parts.join(", ")),
            };
            let line = format!("{}  ·  {has}", size(d.sectors * 512));
            ui.label(Face::Small, rect(c.x + 68, c.y + 38, c.w - 90, 20), &line, DIM);
            if ui.clicked(c) {
                self.pick = i;
            }
        }
        let big = self.disks.get(self.pick).is_some_and(|d| d.sectors >= MIN_SECTORS);
        if !big {
            ui.label(Face::Body, foot, "  This disk is too small (512 MB needed).", DANGER);
        }
        if ui.button_if(next, "Continue", Button::Primary, big) || (big && ui.pressed(ui::code::ENTER)) {
            self.page = Page::Account;
        }
    }

    fn draw_account(&mut self, ui: &mut Ui, mut r: Rect, next: Rect, back: Rect) {
        let mut row = |ui: &mut Ui, e: &mut TextEdit, label: &str, hint, secret| {
            let f = r.take_top(50);
            ui.label(Face::Body, rect(f.x, f.y, 150, 40), label, DIM);
            ui.field(rect(f.x + 150, f.y, 300, 40), e, hint, secret)
        };
        let mut enter = row(ui, &mut self.name, "User name", "ada", false);
        enter |= row(ui, &mut self.password, "Password", "At least 4 characters", true);
        enter |= row(ui, &mut self.again, "Repeat password", "", true);
        enter |= row(ui, &mut self.host, "Computer name", "orion", false);
        let problem = self.account_problem();
        if let Some(p) = problem.filter(|_| !self.again.text.is_empty()) {
            ui.label(Face::Body, r.take_top(24), p, DANGER);
        }
        if ui.button(back, "Back", Button::Normal) {
            self.page = Page::Disk;
        }
        if (ui.button_if(next, "Continue", Button::Primary, problem.is_none()) || enter) && problem.is_none() {
            self.page = Page::Confirm;
        }
    }

    fn draw_confirm(&mut self, ui: &mut Ui, mut r: Rect, next: Rect, back: Rect) {
        let d = &self.disks[self.pick];
        let c = r.take_top(96);
        ui.c.rrect(c, RADIUS, alpha(DANGER, 28));
        ui.c.rborder(c, RADIUS, alpha(DANGER, 130));
        ui.text(Face::Bold, c.x + 18, c.y + 16, &format!("Everything on {} will be erased", d.model), TEXT);
        let lost = match d.parts.len() {
            0 => String::from("No partitions were recognised on it, but it may still contain data."),
            _ => format!("This includes: {}.", d.parts.join(", ")),
        };
        let t = format!("{} ({}). {lost} This cannot be undone.", d.name, size(d.sectors * 512));
        ui.paragraph(Face::Body, rect(c.x + 18, c.y + 42, c.w - 36, 0), &t, DIM);
        r.take_top(18);
        let b = r.take_top(30);
        let tick = rect(b.x, b.y + 4, 22, 22);
        ui.c.rrect(tick, 5, if self.sure { ACCENT } else { FIELD });
        ui.c.rborder(tick, 5, if self.sure { ACCENT } else { FAINT });
        if self.sure {
            icons::draw(ui.c, Icon::Check, tick.inset(3), 34, INK);
        }
        ui.label(Face::Body, rect(b.x + 34, b.y, b.w - 34, b.h), "Yes, erase this disk and install Orion", TEXT);
        if ui.clicked(b) {
            self.sure = !self.sure;
        }
        if ui.button(back, "Back", Button::Normal) {
            self.page = Page::Account;
        }
        if ui.button_if(next, "Erase & install", Button::Danger, self.sure) {
            println!("installing to {}", d.name);
            self.error.clear();
            self.page = Page::Working(0);
        }
    }
}
