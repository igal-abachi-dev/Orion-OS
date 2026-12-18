use alloc::{vec, vec::Vec};

/// `0xAARRGGBB`. Colours without an alpha byte in the theme are opaque via
/// [`rgb`].
pub type Color = u32;
pub const fn rgb(c: u32) -> Color {
    c | 0xFF00_0000
}
pub const fn alpha(c: Color, a: u32) -> Color {
    c & 0x00FF_FFFF | a << 24
}

/// Blend `src` over `dst` with extra coverage `cov` (0..=255).
#[inline]
pub fn blend(dst: u32, src: Color, cov: u32) -> u32 {
    let a = (src >> 24) * cov;
    let a = (a + (a >> 8) + 1) >> 8; // divide by 255, rounding to nearest-ish
    if a == 0 {
        return dst;
    }
    if a >= 255 {
        return src | 0xFF00_0000;
    }
    let (inv, m) = (256 - a - (a >> 7), 0x00FF_00FF);
    let a = a + (a >> 7);
    let rb = ((src & m) * a + (dst & m) * inv) >> 8 & m;
    let g = ((src >> 8 & 0xFF) * a + (dst >> 8 & 0xFF) * inv) & 0xFF00;
    0xFF00_0000 | rb | g
}

/// Mix two colours; `t` from 0 (a) to 256 (b).
pub fn mix(a: Color, b: Color, t: u32) -> Color {
    let ch = |s: u32| ((a >> s & 0xFF) * (256 - t) + (b >> s & 0xFF) * t) >> 8;
    ch(24) << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
pub const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.right().min(o.right()) - x).max(0), (self.bottom().min(o.bottom()) - y).max(0))
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        rect(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    pub fn inset(&self, n: i32) -> Rect {
        rect(self.x + n, self.y + n, self.w - 2 * n, self.h - 2 * n)
    }
    pub fn shift(&self, dx: i32, dy: i32) -> Rect {
        rect(self.x + dx, self.y + dy, self.w, self.h)
    }
    /// Cut a strip off one side, returning it.
    pub fn take_top(&mut self, h: i32) -> Rect {
        let r = rect(self.x, self.y, self.w, h.min(self.h));
        (self.y, self.h) = (self.y + r.h, self.h - r.h);
        r
    }
    pub fn take_bottom(&mut self, h: i32) -> Rect {
        let h = h.min(self.h);
        self.h -= h;
        rect(self.x, self.y + self.h, self.w, h)
    }
    pub fn take_left(&mut self, w: i32) -> Rect {
        let r = rect(self.x, self.y, w.min(self.w), self.h);
        (self.x, self.w) = (self.x + r.w, self.w - r.w);
        r
    }
    pub fn take_right(&mut self, w: i32) -> Rect {
        let w = w.min(self.w);
        self.w -= w;
        rect(self.x + self.w, self.y, w, self.h)
    }
    pub fn center(&self, w: i32, h: i32) -> Rect {
        rect(self.x + (self.w - w) / 2, self.y + (self.h - h) / 2, w, h)
    }
}

/// An in-memory image with a clip rectangle.
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    pub clip: Rect,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        let (w, h) = (w as i32, h as i32);
        Canvas { w, h, px: vec![0xFF00_0000; (w * h) as usize], clip: rect(0, 0, w, h) }
    }
    pub fn bounds(&self) -> Rect {
        rect(0, 0, self.w, self.h)
    }
    /// Run `f` with drawing limited to `r`.
    pub fn clipped(&mut self, r: Rect, f: impl FnOnce(&mut Canvas)) {
        let old = self.clip;
        self.clip = old.intersect(&r);
        f(self);
        self.clip = old;
    }
    pub fn row(&mut self, y: i32, x: i32, n: i32) -> &mut [u32] {
        let at = (y * self.w + x) as usize;
        &mut self.px[at..at + n as usize]
    }
    #[inline]
    pub fn dot(&mut self, x: i32, y: i32, c: Color, cov: u32) {
        if self.clip.contains(x, y) {
            let p = &mut self.px[(y * self.w + x) as usize];
            *p = blend(*p, c, cov);
        }
    }

    pub fn fill(&mut self, r: Rect, c: Color) {
        let r = r.intersect(&self.clip);
        for y in r.y..r.bottom() {
            let row = self.row(y, r.x, r.w);
            if c >> 24 == 255 {
                row.fill(c)
            } else {
                row.iter_mut().for_each(|p| *p = blend(*p, c, 255))
            }
        }
    }

    /// Filled rectangle with anti-aliased round corners.
    pub fn rrect(&mut self, r: Rect, radius: i32, c: Color) {
        self.rrect_gradient(r, radius, c, c);
    }
    pub fn rrect_gradient(&mut self, r: Rect, radius: i32, top: Color, bottom: Color) {
        let rad = radius.min(r.w / 2).min(r.h / 2).max(0);
        for y in r.y.max(self.clip.y)..r.bottom().min(self.clip.bottom()) {
            let c = if top == bottom { top } else { mix(top, bottom, ((y - r.y) * 256 / r.h.max(1)) as u32) };
            let edge = (y - r.y).min(r.bottom() - 1 - y);
            if edge >= rad {
                self.fill(rect(r.x, y, r.w, 1), c);
                continue;
            }
            for i in 0..rad {
                let cov = corner(i, edge, rad);
                self.dot(r.x + i, y, c, cov);
                self.dot(r.right() - 1 - i, y, c, cov);
            }
            self.fill(rect(r.x + rad, y, r.w - 2 * rad, 1), c);
        }
    }
    /// One-pixel outline of a rounded rectangle.
    pub fn rborder(&mut self, r: Rect, radius: i32, c: Color) {
        let rad = radius.min(r.w / 2).min(r.h / 2).max(0);
        self.fill(rect(r.x + rad, r.y, r.w - 2 * rad, 1), c);
        self.fill(rect(r.x + rad, r.bottom() - 1, r.w - 2 * rad, 1), c);
        self.fill(rect(r.x, r.y + rad, 1, r.h - 2 * rad), c);
        self.fill(rect(r.right() - 1, r.y + rad, 1, r.h - 2 * rad), c);
        for y in 0..rad {
            for x in 0..rad {
                let outer = corner(x, y, rad);
                let inner = if x > 0 && y > 0 { corner(x - 1, y - 1, rad - 1) } else { 0 };
                let cov = outer.saturating_sub(inner);
                for (px, py) in [
                    (r.x + x, r.y + y),
                    (r.right() - 1 - x, r.y + y),
                    (r.x + x, r.bottom() - 1 - y),
                    (r.right() - 1 - x, r.bottom() - 1 - y),
                ] {
                    self.dot(px, py, c, cov);
                }
            }
        }
    }
    /// Soft shadow around (not under) a rounded rectangle.
    pub fn shadow(&mut self, r: Rect, radius: i32, spread: i32, strength: u32) {
        let core = r.inset(radius);
        let outer = r.inset(-spread).intersect(&self.clip);
        for y in outer.y..outer.bottom() {
            let dy = (core.y - y).max(y - core.bottom() + 1).max(0);
            for x in outer.x..outer.right() {
                if y >= core.y && y < core.bottom() && x >= r.x && x < r.right() {
                    continue;
                }
                let dx = (core.x - x).max(x - core.right() + 1).max(0);
                let d = isqrt(((dx * dx + dy * dy) * 16) as u32) as i32 - radius * 4;
                if d >= 0 && d < spread * 4 {
                    let t = (spread * 4 - d) as u32;
                    let full = (spread * 4) as u32;
                    self.dot(x, y, 0xFF00_0000, strength * t * t / (full * full));
                }
            }
        }
    }
    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        self.rrect(rect(cx - r, cy - r, 2 * r, 2 * r), r, c);
    }
    /// Anti-aliased line. Coordinates and width are in 1/16 pixels.
    pub fn line16(&mut self, a: (i32, i32), b: (i32, i32), width: i32, c: Color) {
        let pad = width + 16;
        let (x0, x1) = ((a.0.min(b.0) - pad) >> 4, (a.0.max(b.0) + pad) >> 4);
        let (y0, y1) = ((a.1.min(b.1) - pad) >> 4, (a.1.max(b.1) + pad) >> 4);
        let (dx, dy) = ((b.0 - a.0) as i64, (b.1 - a.1) as i64);
        let len2 = (dx * dx + dy * dy).max(1);
        for y in y0.max(self.clip.y)..=y1.min(self.clip.bottom() - 1) {
            for x in x0.max(self.clip.x)..=x1.min(self.clip.right() - 1) {
                let (px, py) = ((x * 16 + 8 - a.0) as i64, (y * 16 + 8 - a.1) as i64);
                let t = (px * dx + py * dy).clamp(0, len2);
                let (ex, ey) = (px - t * dx / len2, py - t * dy / len2);
                let d2 = ex * ex + ey * ey;
                if d2 > (pad as i64 * pad as i64) {
                    continue;
                }
                let d = isqrt((d2 * 256) as u32) as i32; // 1/256 px
                let cov = (width * 8 + 128 - d).clamp(0, 255);
                self.dot(x, y, c, cov as u32);
            }
        }
    }
    pub fn line(&mut self, a: (i32, i32), b: (i32, i32), width: i32, c: Color) {
        self.line16((a.0 * 16, a.1 * 16), (b.0 * 16, b.1 * 16), width * 16, c)
    }
    /// Copy an opaque image.
    pub fn blit(&mut self, src: &[u32], sw: i32, at: Rect, sx: i32, sy: i32) {
        let r = at.intersect(&self.clip);
        for y in r.y..r.bottom() {
            let from = ((y - at.y + sy) * sw + r.x - at.x + sx) as usize;
            let n = r.w;
            self.row(y, r.x, n).copy_from_slice(&src[from..from + n as usize]);
        }
    }
}

/// Coverage of pixel (x, y) in the top-left corner of radius `r`, by 4x4
/// supersampling.
pub fn corner(x: i32, y: i32, r: i32) -> u32 {
    if x >= r || y >= r {
        return 255;
    }
    let r8 = r * 8;
    let (cx, cy) = (r8 - x * 8, r8 - y * 8); // distance to the centre, 1/8 px
    let far = cx * cx + cy * cy;
    if far <= r8 * r8 {
        return 255;
    }
    if (cx - 8) * (cx - 8) + (cy - 8) * (cy - 8) >= r8 * r8 {
        return 0;
    }
    let mut n = 0;
    for j in 0..4 {
        for i in 0..4 {
            let (dx, dy) = (cx - 1 - 2 * i, cy - 1 - 2 * j);
            n += (dx * dx + dy * dy <= r8 * r8) as u32;
        }
    }
    n * 255 / 16
}

pub fn isqrt(n: u32) -> u32 {
    n.isqrt()
}
