//! Small software compositor. All drawing is clipped to a bounded backing store.
use crate::desktop::{Desktop, Screen};
use noto_sans_mono_bitmap::{
    FontWeight as Weight, RasterHeight as Size, get_raster, get_raster_width,
};
const PAPER: u32 = 0xf0f4ff;
const MUTED: u32 = 0x9dabc5;
const INK: u32 = 0x0b1222;
const PANEL: u32 = 0x131e32;
const EDGE: u32 = 0x2b3b55;
const SUN: u32 = 0xffab74;
const SEA: u32 = 0x75e2c7;

pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
}
fn mix(a: u32, b: u32, t: u32) -> u32 {
    let s = 256 - t;
    (((a & 0xff00ff) * s + (b & 0xff00ff) * t) & 0xff00ff00
        | ((a & 0xff00) * s + (b & 0xff00) * t) & 0xff0000)
        >> 8
}
impl Canvas<'_> {
    fn point(&mut self, x: i32, y: i32, c: u32) {
        if (x as usize) < self.width && (y as usize) < self.height {
            self.pixels[y as usize * self.width + x as usize] = c
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let left = x.max(0) as usize;
        let right = (x + w).min(self.width as i32).max(0) as usize;
        if left >= right {
            return;
        }
        for row in y.max(0)..(y + h).min(self.height as i32) {
            let start = row as usize * self.width;
            self.pixels[start + left..start + right].fill(c)
        }
    }
    fn rounded(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.rect(x, y + 7, w, h - 14, c);
        for (i, inset) in [5, 3, 2, 1, 1, 0, 0].into_iter().enumerate() {
            self.rect(x + inset, y + i as i32, w - 2 * inset, 1, c);
            self.rect(x + inset, y + h - 1 - i as i32, w - 2 * inset, 1, c);
        }
    }
    fn text(&mut self, x: i32, y: i32, s: &[u8], color: u32, size: Size, bold: bool) {
        let weight = if bold { Weight::Bold } else { Weight::Regular };
        let advance = get_raster_width(weight, size) as i32 + 1;
        for (i, &b) in s.iter().enumerate() {
            let Some(glyph) = get_raster(b as char, weight, size) else {
                continue;
            };
            let left = x + i as i32 * advance;
            for (dy, row) in glyph.rows().enumerate() {
                for (dx, &a) in row.iter().enumerate() {
                    let (cx, cy) = ((left + dx as i32) as usize, (y + dy as i32) as usize);
                    if a != 0 && cx < self.width && cy < self.height {
                        let pixel = &mut self.pixels[cy * self.width + cx];
                        *pixel = mix(*pixel, color, a as u32)
                    }
                }
            }
        }
    }
    fn label(&mut self, x: i32, y: i32, s: &str, c: u32) {
        self.text(x, y, s.as_bytes(), c, Size::Size16, false)
    }
    fn title(&mut self, x: i32, y: i32, s: &str, c: u32) {
        self.text(x, y, s.as_bytes(), c, Size::Size20, true)
    }
    fn stars(&mut self, x: i32, y: i32, w: i32, h: i32, count: u32) {
        let mut seed = 582738u32;
        for i in 0..count {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let a = x + (seed >> 16) as i32 % w;
            let b = y + (seed & 65535) as i32 % h;
            self.point(a, b, mix(INK, PAPER, (seed >> 8) & 191));
            if i % 48 == 0 {
                self.rect(a - 2, b, 5, 1, MUTED);
                self.rect(a, b - 2, 1, 5, MUTED);
                self.point(a, b, PAPER)
            }
        }
    }
    // A tilted ellipse around a banded sunset planet, rendered entirely in integers.
    fn planet(&mut self, x: i32, y: i32, r: i32) {
        for v in -r..=r {
            for u in -r * 3 / 2..=r * 3 / 2 {
                let d = u * u + v * v;
                let tilt = v + u / 3;
                let ring = (u * u + tilt * tilt * 14) * 100 / (r * r);
                let mut c = None;
                if d <= r * r {
                    let t = (((v * 2 + u) * 78 / r) + 128).clamp(0, 256) as u32;
                    let band = ((v * 3 + u + u * u / (2 * r) + 5 * r) * 21 / r) % 18;
                    let light = mix(0xffda98, 0xfa7758, (t * 2).min(256));
                    let base = mix(light, 0x472854, (t.saturating_sub(110) * 2).min(256));
                    c = Some(mix(base, 0x421839, if band < 3 { 31 } else { 4 }));
                }
                if d > r * r || tilt >= 0 {
                    if (135..=185).contains(&ring) {
                        c = Some(mix(0xd37768, 0xffddb0, (ring - 135) as u32 * 5))
                    }
                    if (197..=201).contains(&ring) {
                        c = Some(SUN)
                    }
                }
                if let Some(c) = c {
                    self.point(x + u, y + v, c)
                }
            }
        }
    }
    fn auth(&mut self, d: &Desktop, firmware: bool) {
        let (x, y) = (self.width as i32 / 2 - 362, self.height as i32 / 2 - 196);
        let auth = matches!(d.screen, Screen::Login | Screen::Install | Screen::Confirm);
        self.rounded(x + 6, y + 10, 724, 392, 0x060e1d);
        self.rounded(x, y, 724, 392, EDGE);
        self.rounded(x + 1, y + 1, 722, 390, PANEL);
        for line in 0..364 {
            self.rect(
                x + 14,
                y + 14 + line,
                266,
                1,
                mix(0x192b4c, 0x412744, line as u32 * 256 / 364),
            )
        }
        self.stars(x + 18, y + 18, 256, 352, 180);
        self.planet(x + 147, y + 178, 81);
        self.label(x + 38, y + 38, "O R I O N    /    0.1", PAPER);
        self.label(x + 38, y + 334, "x86_64   +   UEFI", MUTED);
        let left = x + 318;
        let (title, sub, desc, action) = match d.screen {
            Screen::Install => (
                "Install Orion",
                "64 MiB QEMU disk   /   ORION-SANDBOX",
                "Create a demo password (8-32 characters)",
                "Continue",
            ),
            Screen::Confirm => (
                "Confirm install",
                "Writes Orion to the marked virtual disk.",
                "Repeat password   /   Esc to go back",
                "Install on virtual disk",
            ),
            Screen::Login => (
                "Welcome back",
                "LOCAL ACCOUNT    /    pilot",
                "Password",
                "Sign in",
            ),
            Screen::Live => (
                "Live session",
                "No disk writes. Networking is disabled.",
                if firmware {
                    "F10 starts the native PS/2 kernel."
                } else {
                    "Native mode   /   PS/2 input only"
                },
                "Open desktop",
            ),
            _ => (
                "Disk unavailable",
                "Drive missing, unmarked or damaged.",
                "Check the image before trying again.",
                "Power off the VM",
            ),
        };
        self.text(left, y + 52, title.as_bytes(), PAPER, Size::Size32, true);
        self.label(left, y + 98, sub, MUTED);
        self.label(left, y + 152, desc, if auth { PAPER } else { SUN });
        if auth {
            self.rounded(left, y + 182, 364, 48, SUN);
            self.rounded(left + 1, y + 183, 362, 46, INK);
            let n = d.field.bytes().len() as i32;
            for i in 0..n {
                self.rect(left + 14 + i * 10, y + 204, 5, 5, PAPER)
            }
            self.rect(left + 14 + n * 10, y + 197, 2, 19, SUN);
        } else if firmware {
            self.label(left, y + 185, "Esc returns to firmware.", MUTED);
        }
        self.rounded(left, y + 256, 364, 46, SUN);
        self.title(left + 14, y + 269, action, INK);
        if d.screen != Screen::Error {
            self.label(left + 299, y + 271, "ENTER", INK)
        }
        self.label(left, y + 321, d.status, SEA);
    }
    fn lines(&mut self, x: i32, y: i32, s: &[u8], columns: usize, color: u32, cursor: bool) {
        for (i, line) in s.chunks(columns).enumerate() {
            self.text(x, y + i as i32 * 19, line, color, Size::Size16, false)
        }
        if cursor {
            self.rect(
                x + (s.len() % columns) as i32 * 8,
                y + (s.len() / columns) as i32 * 19 + 1,
                2,
                15,
                SUN,
            )
        }
    }
    fn window(&mut self, d: &Desktop, agent: bool) {
        let w = ((self.width as i32 - 72) / 2).min(502);
        let h = 402;
        let (dx, dy) = d.offsets[agent as usize];
        let x = (self.width as i32 / 2 + if agent { 12 } else { -w - 12 } + dx)
            .clamp(8, self.width as i32 - w - 8);
        let y = (self.height as i32 / 2 - h / 2 + dy).clamp(58, self.height as i32 - h - 64);
        let front = agent == d.agent_focus;
        let accent = if agent { SEA } else { SUN };
        self.rounded(x + 5, y + 9, w, h, 0x070d1a);
        self.rounded(x, y, w, h, if front { accent } else { EDGE });
        self.rounded(x + 1, y + 1, w - 2, h - 2, PANEL);
        self.rect(x + 1, y + 49, w - 2, 1, EDGE);
        self.rect(x + 18, y + 19, 9, 9, if front { accent } else { EDGE });
        self.title(
            x + 39,
            y + 14,
            if agent { "Agent console" } else { "Notes" },
            PAPER,
        );
        self.label(
            x + w - 82,
            y + 16,
            if front { "FOCUSED" } else { "TAB" },
            if front { accent } else { MUTED },
        );
        let left = x + 20;
        let cols = ((w - 44) / 8) as usize;
        if agent {
            self.title(left, y + 67, d.provider.name(), accent);
            self.label(x + w - 118, y + 69, "F3  Switch", MUTED);
            self.rounded(x + 14, y + 103, w - 28, 124, INK);
            if d.answer_len == 0 {
                self.label(
                    left + 4,
                    y + 119,
                    if d.live {
                        "Offline in live mode"
                    } else if d.waiting {
                        "Waiting for the host relay..."
                    } else {
                        "Ask a question below."
                    },
                    MUTED,
                );
                if !d.live && !d.waiting {
                    self.label(
                        left + 4,
                        y + 146,
                        "Start tools/relay.py on the host.",
                        MUTED,
                    )
                }
            } else {
                self.lines(
                    left + 2,
                    y + 111,
                    &d.answer[d.page * 200..d.answer_len.min((d.page + 1) * 200)],
                    cols,
                    SEA,
                    false,
                );
            }
            self.label(
                left,
                y + 242,
                if d.field.bytes().len() == 192 {
                    "PROMPT   /   FULL"
                } else {
                    "PROMPT"
                },
                MUTED,
            );
            self.lines(
                left,
                y + 265,
                d.field.bytes(),
                cols,
                PAPER,
                front && !d.waiting,
            );
            self.label(left, y + 369, "Enter Send    F4 Clear    F6 Page", accent);
        } else {
            self.title(
                left,
                y + 67,
                if d.index == 0 {
                    "notes.txt"
                } else {
                    "ideas.txt"
                },
                accent,
            );
            self.label(x + w - 118, y + 69, "F2  Switch", MUTED);
            self.rounded(x + 14, y + 103, w - 28, 235, INK);
            if d.notes[d.index].bytes().is_empty() && !front {
                self.label(left + 4, y + 119, "Empty file", MUTED)
            }
            self.lines(
                left + 2,
                y + 116,
                d.notes[d.index].bytes(),
                cols,
                PAPER,
                front,
            );
            self.label(left, y + 369, "Enter  Save", accent);
            self.label(
                x + w - 108,
                y + 369,
                if d.notes[d.index].bytes().len() == 192 && d.dirty[d.index] {
                    "Full *"
                } else if d.dirty[d.index] {
                    "Modified"
                } else if d.live {
                    "RAM only"
                } else {
                    "On disk"
                },
                MUTED,
            );
        }
    }
    pub fn draw(&mut self, d: &Desktop, firmware: bool) {
        let (w, h) = (self.width as i32, self.height as i32);
        for y in 0..h {
            self.rect(0, y, w, 1, mix(0x081122, 0x1e2c49, (y * 256 / h) as u32))
        }
        self.stars(6, 52, w - 12, h - 104, 420);
        self.rect(0, 0, w, 45, INK);
        self.rect(0, 45, w, 1, EDGE);
        self.planet(35, 22, 10);
        self.title(62, 12, "ORION", PAPER);
        self.label(
            138,
            14,
            if d.live {
                "LIVE"
            } else if d.screen == Screen::Home {
                "PILOT"
            } else {
                "SYSTEM"
            },
            MUTED,
        );
        let mode = if firmware {
            "UEFI PREVIEW"
        } else if d.live {
            "NATIVE  /  LIVE"
        } else {
            "NATIVE  /  QEMU"
        };
        self.label(w - 155, 14, mode, SEA);
        self.rect(0, h - 44, w, 44, INK);
        if d.screen == Screen::Home {
            self.window(d, !d.agent_focus);
            self.window(d, d.agent_focus);
            self.label(22, h - 30, d.status, PAPER);
            self.label(
                w - 349,
                h - 30,
                "Tab  Focus    Arrows  Move    Esc  Lock",
                MUTED,
            );
        } else {
            self.auth(d, firmware);
            self.label(
                22,
                h - 30,
                if d.live {
                    "Preview   /   Volatile storage"
                } else {
                    "Prototype   /   Use a disposable password only"
                },
                MUTED,
            );
        }
    }
}
