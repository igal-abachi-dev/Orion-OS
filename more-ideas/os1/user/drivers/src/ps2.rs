//! PS/2 keyboard and mouse: the built-in keyboard (and often the touchpad) of
//! most laptops, and QEMU's defaults.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::vec::Vec;
use ostd::{Client, Irq, Notif, Ports, env, println, time};
use proto::input::{Event, key};
use proto::reg::Registry;

ostd::entry!(main);

struct Ps2 {
    data: Ports,
    cmd: Ports,
}

impl Ps2 {
    /// Wait for the controller to accept a byte.
    fn idle(&self) -> bool {
        drivers::wait_until(50, || self.cmd.r8(0) & 2 == 0)
    }
    fn command(&self, c: u8) {
        self.idle();
        self.cmd.w8(0, c);
    }
    fn write(&self, v: u8) {
        self.idle();
        self.data.w8(0, v);
    }
    /// Next byte and whether it came from the mouse port.
    fn read(&self) -> Option<(u8, bool)> {
        let s = self.cmd.r8(0);
        (s != 0xFF && s & 1 != 0).then(|| (self.data.r8(0), s & 0x20 != 0))
    }
    fn read_wait(&self, ms: u64) -> Option<u8> {
        let mut got = None;
        drivers::wait_until(ms, || {
            got = self.read().map(|b| b.0);
            got.is_some()
        });
        got
    }
    fn mouse(&self, v: u8) -> bool {
        self.command(0xD4);
        self.write(v);
        self.read_wait(50) == Some(0xFA)
    }
}

fn main() {
    let port = |n| Ports(env::take(n).expect(n));
    let p = Ps2 { data: port("data"), cmd: port("command") };
    let ready = Notif(env::take("ready").expect("ready"));
    let bit: u32 = env::arg("bit").and_then(|b| b.parse().ok()).unwrap_or(0);
    if p.cmd.r8(0) == 0xFF {
        return println!("no i8042 controller");
    }
    // Quiet both ports, drain stale bytes, then configure: translation to scan
    // code set 1 on, interrupts off until the mouse is set up.
    p.command(0xAD);
    p.command(0xA7);
    while p.read().is_some() {}
    p.command(0x20);
    let cfg = p.read_wait(50).unwrap_or(0x45);
    p.command(0x60);
    p.write(cfg & !0x33 | 0x40);
    p.command(0xAE);
    p.command(0xA8);
    p.write(0xF4); // keyboard: start scanning
    p.read_wait(50);
    let mut wheel = false;
    let mouse = p.mouse(0xF6) && {
        // The "magic knock" that turns on the scroll wheel.
        for rate in [200, 100, 80] {
            p.mouse(0xF3);
            p.mouse(rate);
        }
        p.mouse(0xF2);
        wheel = p.read_wait(50) == Some(3);
        p.mouse(0xF3);
        p.mouse(100);
        p.mouse(0xF4)
    };
    let n = Notif::new().expect("notification");
    let (k, m) = (Irq(env::take("irq-key").expect("irq")), Irq(env::take("irq-mouse").expect("irq")));
    k.bind(&n, 1).expect("irq");
    m.bind(&n, 2).expect("irq");
    p.command(0x60);
    p.write(cfg & !0x30 | 0x40 | 1 | (mouse as u8) << 1);
    println!("keyboard ready, mouse {}", if !mouse { "absent" } else if wheel { "with wheel" } else { "ready" });
    ready.signal(1 << bit);

    let out = Registry::get().open("input").expect("input service");
    let (mut ext, mut pkt, mut buttons) = (false, Vec::new(), 0u8);
    let mut last = 0;
    loop {
        let mut ev = Vec::new();
        while let Some((b, from_mouse)) = p.read() {
            if from_mouse {
                // Resynchronise after a pause or a first byte without bit 3.
                if time::now() - last > 200 * time::MS {
                    pkt.clear();
                }
                last = time::now();
                if pkt.is_empty() && b & 8 == 0 {
                    continue;
                }
                pkt.push(b);
                if pkt.len() == 3 + wheel as usize {
                    motion(&pkt, &mut buttons, &mut ev);
                    pkt.clear();
                }
            } else if b == 0xE0 || b == 0xE1 {
                ext = true;
            } else {
                if let Some(code) = usage(b & 0x7F, core::mem::take(&mut ext)) {
                    ev.push(Event::Key { code, down: b & 0x80 == 0 });
                }
            }
        }
        if !ev.is_empty() {
            send(&out, ev);
        } else {
            // The timeout rescues us should an edge ever be lost.
            let _ = n.wait(time::after(500 * time::MS));
        }
    }
}

fn send(out: &Client, ev: Vec<Event>) {
    let _ = out.call::<Vec<Event>, ()>(&ev);
}

fn motion(p: &[u8], buttons: &mut u8, ev: &mut Vec<Event>) {
    if p[0] & 0xC0 == 0 {
        let dx = p[1] as i32 - if p[0] & 0x10 != 0 { 256 } else { 0 };
        let dy = p[2] as i32 - if p[0] & 0x20 != 0 { 256 } else { 0 };
        if (dx, dy) != (0, 0) {
            ev.push(Event::Move { dx, dy: -dy });
        }
    }
    if p[0] & 7 != *buttons {
        *buttons = p[0] & 7;
        ev.push(Event::Buttons(*buttons));
    }
    if let Some(w) = p.get(3).map(|w| ((*w << 4) as i8 >> 4) as i32).filter(|w| *w != 0) {
        ev.push(Event::Wheel(-w));
    }
}

/// Scan code set 1 to USB HID usage.
fn usage(c: u8, ext: bool) -> Option<u8> {
    if ext {
        return Some(match c {
            0x1C => 0x58,
            0x1D => key::RCTRL,
            0x35 => 0x54,
            0x38 => key::RALT,
            0x47 => key::HOME,
            0x48 => key::UP,
            0x49 => key::PGUP,
            0x4B => key::LEFT,
            0x4D => key::RIGHT,
            0x4F => key::END,
            0x50 => key::DOWN,
            0x51 => key::PGDN,
            0x52 => 0x49,
            0x53 => key::DELETE,
            0x5B => key::LSUPER,
            0x5C => key::RSUPER,
            _ => return None,
        });
    }
    const MAP: [u8; 0x59] = [
        0, 0x29, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E, 0x2A, 0x2B, // 00
        0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30, 0x28, 0xE0, 0x04, 0x16, // 10
        0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x35, 0xE1, 0x31, 0x1D, 0x1B, 0x06, 0x19, // 20
        0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0xE5, 0x55, 0xE2, 0x2C, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, // 30
        0x3F, 0x40, 0x41, 0x42, 0x43, 0x53, 0x47, 0x5F, 0x60, 0x61, 0x56, 0x5C, 0x5D, 0x5E, 0x57, 0x59, // 40
        0x5A, 0x5B, 0x62, 0x63, 0, 0, 0x64, 0x44, 0x45, // 50
    ];
    MAP.get(c as usize).copied().filter(|u| *u != 0)
}

