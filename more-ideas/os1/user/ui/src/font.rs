//! Pre-rendered fonts. The build tool rasterises open-licensed typefaces at
//! the few sizes the interface uses; at run time text is just blending.
use crate::canvas::{Canvas, Color};
use alloc::vec::Vec;
use core::ops::Range;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Face {
    Small,
    Body,
    Bold,
    Title,
    Head,
    Huge,
    Mono,
}
impl Face {
    pub const ALL: [Face; 7] = [Face::Small, Face::Body, Face::Bold, Face::Title, Face::Head, Face::Huge, Face::Mono];
}

#[derive(Clone)]
pub struct Glyph {
    pub ch: char,
    /// Offset of the bitmap from the pen position on the baseline.
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
    /// 1/64 pixel.
    pub advance: u16,
    pub data: Vec<u8>,
}
pub struct FaceData {
    pub ascent: u32,
    pub line: u32,
    pub glyphs: Vec<Glyph>,
}

const MAGIC: &[u8; 4] = b"OFN1";
const FACE: usize = 16;
const GLYPH: usize = 20;

/// Build a font file (used by the build tool).
pub fn encode(faces: &[FaceData]) -> Vec<u8> {
    let mut out = Vec::from(&MAGIC[..]);
    out.extend((faces.len() as u32).to_le_bytes());
    let mut table = 8 + faces.len() * FACE;
    let mut data = table + faces.iter().map(|f| f.glyphs.len() * GLYPH).sum::<usize>();
    for f in faces {
        for v in [f.ascent, f.line, f.glyphs.len() as u32, table as u32] {
            out.extend(v.to_le_bytes());
        }
        table += f.glyphs.len() * GLYPH;
    }
    let mut bits: Vec<u8> = Vec::new();
    for g in faces.iter().flat_map(|f| &f.glyphs) {
        out.extend((g.ch as u32).to_le_bytes());
        for v in [g.x as u16, g.y as u16, g.w, g.h, g.advance, 0] {
            out.extend(v.to_le_bytes());
        }
        out.extend((data as u32).to_le_bytes());
        data += g.data.len();
        bits.extend(&g.data);
    }
    out.extend(bits);
    out
}

#[derive(Clone, Copy)]
pub struct Fonts<'a> {
    raw: &'a [u8],
}

struct Found {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    advance: i32,
    data: usize,
}

impl<'a> Fonts<'a> {
    pub fn new(raw: &'a [u8]) -> Option<Fonts<'a>> {
        let f = Fonts { raw };
        (raw.get(..4)? == MAGIC && f.u32(4) as usize == Face::ALL.len()).then_some(f)
    }
    fn u32(&self, o: usize) -> u32 {
        self.raw.get(o..o + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn face(&self, f: Face, field: usize) -> i32 {
        self.u32(8 + f as usize * FACE + field * 4) as i32
    }
    pub fn ascent(&self, f: Face) -> i32 {
        self.face(f, 0)
    }
    pub fn line(&self, f: Face) -> i32 {
        self.face(f, 1)
    }
    fn glyph(&self, f: Face, ch: char) -> Option<Found> {
        let (n, table) = (self.face(f, 2) as usize, self.face(f, 3) as usize);
        let (mut lo, mut hi) = (0, n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let at = table + mid * GLYPH;
            match self.u32(at).cmp(&(ch as u32)) {
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
                core::cmp::Ordering::Equal => {
                    let s = |i: usize| (self.u32(at + 4 + i / 2 * 4) >> (16 * (i % 2))) as u16;
                    return Some(Found {
                        x: s(0) as i16 as i32,
                        y: s(1) as i16 as i32,
                        w: s(2) as i32,
                        h: s(3) as i32,
                        advance: s(4) as i32,
                        data: self.u32(at + 16) as usize,
                    });
                }
            }
        }
        None
    }
    /// The glyph to draw for a character, substituting what we lack.
    fn resolve(&self, f: Face, ch: char) -> Option<Found> {
        let alt = match ch {
            '\t' | '\u{2009}' | '\u{202F}' => ' ',
            '\u{2011}' | '\u{2010}' | '\u{2212}' => '-',
            '\r' | '\u{200B}'..='\u{200F}' | '\u{FE00}'..='\u{FE0F}' => return None,
            c => c,
        };
        self.glyph(f, alt).or_else(|| self.glyph(f, '\u{25A1}')).or_else(|| self.glyph(f, '?'))
    }

    /// Width in 1/64 pixels.
    fn measure(&self, f: Face, s: &str) -> i32 {
        s.chars().map(|c| self.resolve(f, c).map_or(0, |g| g.advance)).sum()
    }
    pub fn width(&self, f: Face, s: &str) -> i32 {
        (self.measure(f, s) + 63) >> 6
    }

    /// Draw text with its line box's top-left corner at (x, y). Returns the
    /// x coordinate where the text ends.
    pub fn draw(&self, c: &mut Canvas, f: Face, x: i32, y: i32, s: &str, color: Color) -> i32 {
        let base = y + self.ascent(f);
        let mut pen = x << 6;
        for ch in s.chars() {
            let Some(g) = self.resolve(f, ch) else { continue };
            let (gx, gy) = (((pen + 32) >> 6) + g.x, base + g.y);
            for row in 0..g.h {
                let at = g.data + (row * g.w) as usize;
                let Some(line) = self.raw.get(at..at + g.w as usize) else { break };
                for (i, &a) in line.iter().enumerate().filter(|(_, a)| **a != 0) {
                    c.dot(gx + i as i32, gy + row, color, a as u32);
                }
            }
            pen += g.advance;
        }
        (pen + 63) >> 6
    }

    /// Break text into lines no wider than `width`, at spaces where possible.
    pub fn wrap(&self, f: Face, s: &str, width: i32) -> Vec<Range<usize>> {
        let limit = width << 6;
        let mut out = Vec::new();
        let (mut start, mut w, mut space) = (0, 0, None);
        for (i, ch) in s.char_indices() {
            if ch == '\n' {
                out.push(start..i);
                (start, w, space) = (i + 1, 0, None);
                continue;
            }
            let a = self.resolve(f, ch).map_or(0, |g| g.advance);
            if w + a > limit && ch != ' ' && i > start {
                let cut = space.filter(|c| *c > start).unwrap_or(i);
                out.push(start..cut);
                start = cut;
                w = self.measure(f, &s[start..i]);
                space = None;
            }
            w += a;
            if ch == ' ' {
                space = Some(i + 1);
            }
        }
        out.push(start..s.len());
        out
    }

    /// Shorten text with an ellipsis so that it fits.
    pub fn fit(&self, f: Face, s: &str, width: i32) -> alloc::string::String {
        if self.width(f, s) <= width {
            return s.into();
        }
        let mut t = alloc::string::String::new();
        for c in s.chars() {
            t.push(c);
            if self.width(f, &t) + self.width(f, "…") > width {
                t.pop();
                break;
            }
        }
        t.push('…');
        t
    }
}
