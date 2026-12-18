//! Remote control for the VM. One command per line:
//!
//! ```text
//! wait 500             sleep for milliseconds
//! waitlog 20 text      wait up to 20 s for text to appear in the serial log
//! type hello world     type characters (\n for Enter, \t for Tab)
//! key ctrl+l           press a key or combination
//! move 640 400         move the pointer to a position
//! click | rclick       press and release a button
//! drag 100 200         hold the left button while moving to a position
//! wheel -3             scroll
//! shot name.png        save a screenshot
//! app term             start an application through the launcher
//! waitexit 20          expect the guest to power off or reset within 20 s
//! quit                 stop the VM abruptly, like pulling the plug
//! ```
use crate::{dev::Devices, vm::Machine};
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

type Dev = Arc<Mutex<Devices>>;

fn scan(c: char) -> Option<(u8, bool)> {
    let rows = [(0x02, "1234567890-=", "!@#$%^&*()_+"), (0x10, "qwertyuiop[]", "QWERTYUIOP{}"), (0x1E, "asdfghjkl;'`", "ASDFGHJKL:\"~"), (0x2B, "\\zxcvbnm,./", "|ZXCVBNM<>?")];
    for (base, lower, upper) in rows {
        if let Some(i) = lower.find(c) {
            return Some((base + i as u8, false));
        }
        if let Some(i) = upper.find(c) {
            return Some((base + i as u8, true));
        }
    }
    match c {
        ' ' => Some((0x39, false)),
        '\n' => Some((0x1C, false)),
        '\t' => Some((0x0F, false)),
        _ => None,
    }
}

fn named(k: &str) -> Option<Vec<u8>> {
    let one = |c| Some(vec![c]);
    let ext = |c| Some(vec![0xE0, c]);
    match k {
        "enter" => one(0x1C),
        "esc" => one(0x01),
        "tab" => one(0x0F),
        "backspace" => one(0x0E),
        "space" => one(0x39),
        "ctrl" => one(0x1D),
        "shift" => one(0x2A),
        "alt" => one(0x38),
        "super" => ext(0x5B),
        "up" => ext(0x48),
        "down" => ext(0x50),
        "left" => ext(0x4B),
        "right" => ext(0x4D),
        "home" => ext(0x47),
        "end" => ext(0x4F),
        "pgup" => ext(0x49),
        "pgdn" => ext(0x51),
        "del" => ext(0x53),
        _ if k.len() > 1 && k.starts_with('f') => one(0x3A + k[1..].parse::<u8>().ok()?),
        _ => scan(k.chars().next()?).map(|s| vec![s.0]),
    }
}
fn release(codes: &[u8]) -> Vec<u8> {
    codes.iter().map(|c| if *c == 0xE0 { *c } else { c | 0x80 }).collect()
}

fn send(d: &Dev, codes: &[u8]) {
    d.lock().unwrap().key(codes);
    drain(d);
}
/// Wait for the guest to consume input so that nothing is ever dropped.
fn drain(d: &Dev) {
    let t = Instant::now();
    while !d.lock().unwrap().input_idle() && t.elapsed() < Duration::from_secs(2) {
        sleep(Duration::from_millis(1));
    }
}

/// Press and release a key or a combination such as `ctrl+l`.
fn tap(d: &Dev, keys: &str) {
    let keys: Vec<Vec<u8>> = keys.split('+').map(|k| named(k).unwrap_or_else(|| panic!("unknown key {k}"))).collect();
    keys.iter().for_each(|k| send(d, k));
    keys.iter().rev().for_each(|k| send(d, &release(k)));
}

pub fn type_text(d: &Dev, s: &str) {
    for c in s.chars() {
        let Some((code, shift)) = scan(c) else { continue };
        let mut v = vec![];
        if shift {
            v.push(0x2A);
        }
        v.extend([code, code | 0x80]);
        if shift {
            v.push(0xAA);
        }
        send(d, &v);
        sleep(Duration::from_millis(4));
    }
}

pub fn run(file: Option<String>, m: Arc<Machine>, d: Dev) {
    let mut pos = (0i32, 0i32);
    let lines: Box<dyn Iterator<Item = String>> = match &file {
        Some(f) => Box::new(
            std::fs::read_to_string(f).expect("cannot read the script").lines().map(String::from).collect::<Vec<_>>().into_iter(),
        ),
        None => Box::new(std::io::stdin().lock().lines().map_while(|l| l.ok())),
    };
    let mut mark = 0;
    let mut lines = lines.peekable();
    while let Some(line) = lines.next() {
        // The command before `waitexit` is the one that turns the guest off.
        // (Peeking would block on an interactive session.)
        if file.is_some() && lines.peek().is_some_and(|l| l.trim_start().starts_with("waitexit")) {
            d.lock().unwrap().may_exit = true;
        }
        let line = line.trim_start();
        let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
        let nums: Vec<i32> = arg.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        let mut go = |x: i32, y: i32, b: u8| {
            // The pointer is relative; pin it to the corner once, then track it.
            if pos == (0, 0) {
                for _ in 0..20 {
                    d.lock().unwrap().mouse(b, -255, -255, 0);
                    drain(&d);
                }
            }
            while pos != (x, y) {
                let (dx, dy) = ((x - pos.0).clamp(-100, 100), (y - pos.1).clamp(-100, 100));
                d.lock().unwrap().mouse(b, dx, dy, 0);
                drain(&d);
                pos = (pos.0 + dx, pos.1 + dy);
            }
        };
        match cmd {
            "" | "#" => {}
            "wait" => sleep(Duration::from_millis(nums[0] as u64)),
            "waitlog" => {
                let (secs, text) = arg.split_once(' ').expect("waitlog <seconds> <text>");
                let t = Instant::now();
                loop {
                    let t8 = text.as_bytes();
                    let found = d.lock().unwrap().log[mark..].windows(t8.len()).position(|w| w == t8);
                    let found = found.map(|i| mark + i + t8.len());
                    if let Some(end) = found {
                        mark = end;
                        break;
                    }
                    if t.elapsed() > Duration::from_secs(secs.parse().expect("seconds")) {
                        println!("[script] TIMEOUT waiting for {text:?}");
                        shot(&m, "build/timeout.png");
                        std::process::exit(4);
                    }
                    sleep(Duration::from_millis(20));
                }
            }
            "type" => type_text(&d, &arg.replace("\\n", "\n").replace("\\t", "\t")),
            "key" => tap(&d, arg),
            "move" => go(nums[0], nums[1], 0),
            "drag" => {
                go(nums[0], nums[1], 1);
                d.lock().unwrap().mouse(0, 0, 0, 0);
            }
            "press" => d.lock().unwrap().mouse(1, 0, 0, 0),
            "click" | "rclick" => {
                if nums.len() == 2 {
                    go(nums[0], nums[1], 0);
                }
                let b = if cmd == "click" { 1 } else { 2 };
                for b in [b, 0] {
                    d.lock().unwrap().mouse(b, 0, 0, 0);
                    drain(&d);
                    sleep(Duration::from_millis(30));
                }
            }
            "wheel" => d.lock().unwrap().mouse(0, 0, 0, nums[0] as i8),
            "shot" => shot(&m, arg),
            "echo" => println!("[script] {arg}"),
            "app" => {
                tap(&d, "super");
                sleep(Duration::from_millis(350));
                type_text(&d, &format!("{arg}\n"));
            }
            "waitexit" => {
                d.lock().unwrap().may_exit = true;
                sleep(Duration::from_secs(nums[0] as u64));
                println!("[script] TIMEOUT: the guest did not turn itself off");
                shot(&m, "build/timeout.png");
                std::process::exit(4);
            }
            "quit" => {
                println!("[vm] stopped by script");
                std::process::exit(0);
            }
            _ => println!("[script] unknown command {cmd:?}"),
        }
    }
    if file.is_some() {
        println!("[vm] script finished");
        std::process::exit(0);
    }
}

/// Minimal PNG writer: stored (uncompressed) deflate blocks.
fn shot(m: &Machine, path: &str) {
    let px = m.screenshot();
    let row = m.width as usize * 3 + 1;
    let mut raw = Vec::with_capacity(row * m.height as usize);
    for line in px.chunks_exact(m.width as usize * 4) {
        raw.push(0);
        raw.extend(line.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
    }
    let mut z = vec![0x78, 1];
    let n = raw.chunks(65535).count();
    for (i, c) in raw.chunks(65535).enumerate() {
        z.push((i + 1 == n) as u8);
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for c in raw.chunks(5000) {
        c.iter().for_each(|x| {
            a += *x as u32;
            b += a;
        });
        (a, b) = (a % 65521, b % 65521);
    }
    z.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [kind, data].concat();
        out.extend(&body);
        out.extend(disk::gpt::crc32(&body).to_be_bytes());
    };
    let mut ihdr = [m.width.to_be_bytes(), m.height.to_be_bytes()].concat();
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    if std::fs::File::create(path).and_then(|mut f| f.write_all(&out)).is_err() {
        println!("[script] cannot write {path}");
    }
}
