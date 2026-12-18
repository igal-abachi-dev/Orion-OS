//! Just enough Markdown to show a model's answers well: headings, lists,
//! code blocks, bold and inline code. Layout is cached by the caller.
use alloc::{string::String, vec::Vec};
use ui::theme::*;
use ui::{Face, Fonts, Rect, Ui, rect};

/// A run of text in one style.
struct Span {
    text: String,
    face: Face,
    color: u32,
}

pub struct Line {
    spans: Vec<Span>,
    indent: i32,
    height: i32,
    /// Part of a code block: draw on a darker background.
    code: bool,
}

/// Break `src` into styled lines that fit `width`.
pub fn layout(f: &Fonts, src: &str, width: i32, color: u32) -> Vec<Line> {
    let mut out = Vec::new();
    let mut code = false;
    for raw in src.lines() {
        let t = raw.trim_start();
        if t.starts_with("```") {
            code = !code;
            out.push(Line { spans: Vec::new(), indent: 0, height: 6, code: false });
            continue;
        }
        if code {
            let h = f.line(Face::Mono);
            for r in f.wrap(Face::Mono, raw, width - 24) {
                let s = Span { text: raw[r].into(), face: Face::Mono, color: TEXT };
                out.push(Line { spans: [s].into(), indent: 12, height: h, code: true });
            }
            continue;
        }
        if t.is_empty() {
            out.push(Line { spans: Vec::new(), indent: 0, height: 8, code: false });
            continue;
        }
        let depth = ((raw.len() - t.len()) as i32 / 2).min(4) * 16;
        let hashes = t.bytes().take_while(|b| *b == b'#').count();
        let (mut indent, mut lead, body, face) = if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            (0, None, t[hashes..].trim(), if hashes <= 2 { Face::Title } else { Face::Bold })
        } else if let Some(b) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            (depth + 16, Some(String::from("•")), b, Face::Body)
        } else if let Some((n, b)) = t.split_once(". ").filter(|(n, _)| n.len() <= 3 && n.bytes().all(|c| c.is_ascii_digit())) {
            (depth + 24, Some(alloc::format!("{n}.")), b, Face::Body)
        } else {
            (0, None, t, Face::Body)
        };
        indent = indent.min(width / 2);
        let spans = inline(body, face, color);
        for l in flow(f, spans, width - indent) {
            let height = f.line(face).max(f.line(Face::Mono)) + 2;
            let mut line = Line { spans: l, indent, height, code: false };
            if let Some(mark) = lead.take() {
                // Draw the marker in the margin by starting further left.
                let w = f.width(Face::Body, &mark) + 6;
                line.indent = indent - w;
                let pad = Span { text: mark + " ", face: Face::Body, color: WARM };
                let extra = w - f.width(Face::Body, &pad.text);
                line.indent += extra;
                line.spans.insert(0, pad);
            }
            out.push(line);
        }
    }
    out
}

/// Split a paragraph into spans at `**` and backticks.
fn inline(s: &str, face: Face, color: u32) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut push = |t: &str, bold: bool, code: bool| {
        if !t.is_empty() {
            let (face, color) = if code {
                (Face::Mono, ACCENT_HI)
            } else if bold && face == Face::Body {
                (Face::Bold, color)
            } else {
                (face, color)
            };
            out.push(Span { text: t.into(), face, color });
        }
    };
    let (mut bold, mut rest) = (false, s);
    while let Some(i) = rest.find(['*', '`']) {
        let tail = &rest[i..];
        if let Some(t) = tail.strip_prefix("**") {
            push(&rest[..i], bold, false);
            bold = !bold;
            rest = t;
        } else if let Some((c, t)) = tail.strip_prefix('`').and_then(|t| t.split_once('`')) {
            push(&rest[..i], bold, false);
            push(c, bold, true);
            rest = t;
        } else {
            push(&rest[..i + 1], bold, false);
            rest = &rest[i + 1..];
        }
    }
    push(rest, bold, false);
    out
}

/// Word-wrap a sequence of spans.
fn flow(f: &Fonts, spans: Vec<Span>, width: i32) -> Vec<Vec<Span>> {
    let mut lines = Vec::new();
    let (mut cur, mut x): (Vec<Span>, i32) = (Vec::new(), 0);
    for s in spans {
        for word in s.text.split_inclusive(' ') {
            let mut word = word;
            let w = f.width(s.face, word.trim_end());
            if x > 0 && x + w > width {
                lines.push(core::mem::take(&mut cur));
                x = 0;
            }
            while f.width(s.face, word.trim_end()) > width {
                let r = f.wrap(s.face, word, width).first().map_or(0, |r| r.end);
                if r == 0 || r >= word.len() {
                    break;
                }
                lines.push([Span { text: word[..r].into(), face: s.face, color: s.color }].into());
                word = &word[r..];
            }
            x += f.width(s.face, word);
            match cur.last_mut() {
                Some(l) if l.face == s.face && l.color == s.color => l.text.push_str(word),
                _ => cur.push(Span { text: word.into(), face: s.face, color: s.color }),
            }
        }
    }
    lines.push(cur);
    lines
}

pub fn height(lines: &[Line]) -> i32 {
    lines.iter().map(|l| l.height).sum()
}

pub fn draw(ui: &mut Ui, r: Rect, lines: &[Line]) {
    let mut y = r.y;
    for l in lines {
        if y + l.height > ui.c.clip.y && y < ui.c.clip.bottom() {
            if l.code {
                ui.c.fill(rect(r.x, y, r.w, l.height), FIELD);
            }
            let mut x = r.x + l.indent;
            for s in &l.spans {
                let dy = (l.height - ui.f.line(s.face)) / 2;
                x = ui.text(s.face, x, y + dy, &s.text, s.color);
            }
        }
        y += l.height;
    }
}
