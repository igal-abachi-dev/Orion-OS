//! RIG-A2: acknowledged input injection and masked screenshot checks.

use crate::qemu::qmp::{Qmp, QmpError};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// Default deadline for one acknowledged input command.
pub const ACK: Duration = Duration::from_secs(5);

/// Keyboard and pointer helper. Every event is acknowledged before the next is sent,
/// and a failure releases every key that is still held.
pub struct Input<'a> {
    qmp: &'a mut Qmp,
    held: Vec<String>,
    buttons: Vec<String>,
}

impl<'a> Input<'a> {
    /// Wrap a session.
    pub fn new(qmp: &'a mut Qmp) -> Input<'a> {
        Input {
            qmp,
            held: vec![],
            buttons: vec![],
        }
    }

    fn send(&mut self, events: Vec<Value>) -> Result<(), QmpError> {
        self.qmp
            .execute("input-send-event", Some(json!({ "events": events })), ACK)
            .map(|_| ())
    }

    fn key_event(qcode: &str, down: bool) -> Value {
        json!({"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": qcode}}})
    }

    /// Press a key.
    pub fn key_down(&mut self, qcode: &str) -> Result<(), QmpError> {
        self.send(vec![Input::key_event(qcode, true)])?;
        self.held.push(qcode.to_string());
        Ok(())
    }

    /// Release a key.
    pub fn key_up(&mut self, qcode: &str) -> Result<(), QmpError> {
        self.send(vec![Input::key_event(qcode, false)])?;
        self.held.retain(|k| k != qcode);
        Ok(())
    }

    /// Release everything still held. Best effort: used on every failure path.
    pub fn release_all(&mut self) {
        for k in std::mem::take(&mut self.held).into_iter().rev() {
            let _ = self.send(vec![Input::key_event(&k, false)]);
        }
        for b in std::mem::take(&mut self.buttons) {
            let _ = self.send(vec![
                json!({"type": "btn", "data": {"down": false, "button": b}}),
            ]);
        }
    }

    /// Press the keys in order, then release them in reverse. Releases on failure.
    pub fn chord(&mut self, keys: &[&str]) -> Result<(), QmpError> {
        let run = |this: &mut Input<'_>| -> Result<(), QmpError> {
            for k in keys {
                this.key_down(k)?;
            }
            for k in keys.iter().rev() {
                this.key_up(k)?;
            }
            Ok(())
        };
        let r = run(self);
        if r.is_err() {
            self.release_all();
        }
        r
    }

    /// Type a single key (press and release).
    pub fn tap(&mut self, qcode: &str) -> Result<(), QmpError> {
        self.chord(&[qcode])
    }

    /// Relative pointer motion.
    pub fn move_rel(&mut self, dx: i32, dy: i32) -> Result<(), QmpError> {
        self.send(vec![
            json!({"type": "rel", "data": {"axis": "x", "value": dx}}),
            json!({"type": "rel", "data": {"axis": "y", "value": dy}}),
        ])
    }

    /// Absolute pointer position on the 0..=32767 scale.
    pub fn move_abs(&mut self, x: u16, y: u16) -> Result<(), QmpError> {
        if x > 32767 || y > 32767 {
            return Err(QmpError::Protocol(
                "absolute coordinates are 0..=32767".into(),
            ));
        }
        self.send(vec![
            json!({"type": "abs", "data": {"axis": "x", "value": x}}),
            json!({"type": "abs", "data": {"axis": "y", "value": y}}),
        ])
    }

    /// Click a button (`left`, `right`, `middle`).
    pub fn click(&mut self, button: &str) -> Result<(), QmpError> {
        let ev = |down: bool| json!({"type": "btn", "data": {"down": down, "button": button}});
        self.send(vec![ev(true)])?;
        self.buttons.push(button.to_string());
        let r = self.send(vec![ev(false)]);
        if r.is_ok() {
            self.buttons.retain(|b| b != button);
        } else {
            self.release_all();
        }
        r
    }
}

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Left.
    pub x: usize,
    /// Top.
    pub y: usize,
    /// Width.
    pub w: usize,
    /// Height.
    pub h: usize,
}

/// An RGB frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Width.
    pub w: usize,
    /// Height.
    pub h: usize,
    /// `w * h * 3` bytes.
    pub rgb: Vec<u8>,
}

impl Frame {
    /// Solid-colour frame.
    pub fn solid(w: usize, h: usize, c: [u8; 3]) -> Frame {
        Frame {
            w,
            h,
            rgb: c.iter().copied().cycle().take(w * h * 3).collect(),
        }
    }

    /// Set one pixel.
    pub fn set(&mut self, x: usize, y: usize, c: [u8; 3]) {
        let i = (y * self.w + x) * 3;
        self.rgb[i..i + 3].copy_from_slice(&c);
    }

    /// Parse a binary PPM (P6, maxval 255), the screendump format used here.
    pub fn from_ppm(bytes: &[u8]) -> Result<Frame, String> {
        let mut pos = 0;
        let mut token = || -> Option<String> {
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            let s = pos;
            while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            (s < pos).then(|| String::from_utf8_lossy(&bytes[s..pos]).into_owned())
        };
        if token().as_deref() != Some("P6") {
            return Err("not a P6 PPM".into());
        }
        let w: usize = token().and_then(|t| t.parse().ok()).ok_or("bad width")?;
        let h: usize = token().and_then(|t| t.parse().ok()).ok_or("bad height")?;
        if token().as_deref() != Some("255") {
            return Err("only maxval 255 is supported".into());
        }
        let data = &bytes[(pos + 1).min(bytes.len())..];
        if w == 0 || h == 0 || w > 16384 || h > 16384 || data.len() != w * h * 3 {
            return Err(format!("PPM {w}x{h} has {} pixel bytes", data.len()));
        }
        Ok(Frame {
            w,
            h,
            rgb: data.to_vec(),
        })
    }

    /// Encode as binary PPM.
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        out.extend_from_slice(&self.rgb);
        out
    }

    /// Copy with every pixel inside `masks` blacked out.
    pub fn masked(&self, masks: &[Rect]) -> Frame {
        let mut f = self.clone();
        for m in masks {
            for y in m.y..(m.y + m.h).min(f.h) {
                for x in m.x..(m.x + m.w).min(f.w) {
                    f.set(x, y, [0, 0, 0]);
                }
            }
        }
        f
    }
}

/// Result of comparing two frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diff {
    /// Pixels whose channel difference exceeds the tolerance.
    pub pixels: usize,
}

/// Compare after masking both frames. Size mismatch is a failure.
pub fn compare(
    actual: &Frame,
    expected: &Frame,
    masks: &[Rect],
    tolerance: u8,
) -> Result<(), Diff> {
    if (actual.w, actual.h) != (expected.w, expected.h) {
        return Err(Diff { pixels: usize::MAX });
    }
    let (a, e) = (actual.masked(masks), expected.masked(masks));
    let bad = a
        .rgb
        .chunks(3)
        .zip(e.rgb.chunks(3))
        .filter(|(p, q)| {
            p.iter()
                .zip(q.iter())
                .any(|(x, y)| x.abs_diff(*y) > tolerance)
        })
        .count();
    if bad == 0 {
        Ok(())
    } else {
        Err(Diff { pixels: bad })
    }
}

/// Take a screendump into private scratch, export only the masked frame, delete the raw dump.
pub fn capture_masked(
    qmp: &mut Qmp,
    scratch_raw: &Path,
    export: &Path,
    masks: &[Rect],
) -> Result<Frame, String> {
    qmp.execute(
        "screendump",
        Some(json!({"filename": scratch_raw.display().to_string(), "format": "ppm"})),
        ACK,
    )
    .map_err(|e| e.to_string())?;
    let raw = std::fs::read(scratch_raw).map_err(|e| format!("{}: {e}", scratch_raw.display()))?;
    let frame = Frame::from_ppm(&raw)?;
    let safe = frame.masked(masks);
    std::fs::write(export, safe.to_ppm()).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(scratch_raw);
    Ok(safe)
}

/// Semantic UI state published by a guest as `[STATE] key=value` lines; the last value wins.
pub fn parse_state(serial: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for line in serial.lines() {
        if let Some(rest) = line.trim().strip_prefix("[STATE] ") {
            for kv in rest.split_whitespace() {
                if let Some((k, v)) = kv.split_once('=') {
                    m.insert(k.to_string(), v.to_string());
                }
            }
        }
    }
    m
}

/// Check that every expected key has the expected value.
pub fn expect_state(
    actual: &BTreeMap<String, String>,
    expected: &[(&str, &str)],
) -> Result<(), String> {
    let bad: Vec<String> = expected
        .iter()
        .filter(|(k, v)| actual.get(*k).map(String::as_str) != Some(*v))
        .map(|(k, v)| format!("{k}: expected {v}, got {:?}", actual.get(*k)))
        .collect();
    if bad.is_empty() {
        Ok(())
    } else {
        Err(bad.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qemu::fake::{Act, FakePeer, ok_reply};

    fn greeting() -> Vec<Act> {
        vec![Act::raw("{\"QMP\":{}}\n")]
    }

    fn events_of(peer: &FakePeer) -> Vec<(String, bool)> {
        let mut out = vec![];
        for c in peer.received() {
            if c["execute"] == "input-send-event" {
                for e in c["arguments"]["events"].as_array().unwrap() {
                    if e["type"] == "key" {
                        out.push((
                            e["data"]["key"]["data"].as_str().unwrap().to_string(),
                            e["data"]["down"].as_bool().unwrap(),
                        ));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn rig_a2_chord_presses_in_order_and_releases_in_reverse() {
        let (t, peer) = FakePeer::start(greeting(), ok_reply);
        let mut q = Qmp::connect(t, ACK).unwrap();
        Input::new(&mut q)
            .chord(&["ctrl", "alt", "delete"])
            .unwrap();
        assert_eq!(
            events_of(&peer),
            [
                ("ctrl".into(), true),
                ("alt".into(), true),
                ("delete".into(), true),
                ("delete".into(), false),
                ("alt".into(), false),
                ("ctrl".into(), false)
            ]
        );
    }

    #[test]
    fn rig_a2_failure_releases_every_held_key() {
        let mut downs = 0;
        let handler = move |v: &Value| -> Vec<Act> {
            if v["execute"] == "input-send-event"
                && v["arguments"]["events"][0]["data"]["down"] == true
            {
                downs += 1;
                if downs == 3 {
                    return vec![Act::raw(format!(
                        "{{\"error\":{{\"class\":\"GenericError\",\"desc\":\"boom\"}},\"id\":{}}}\n",
                        v["id"]
                    ))];
                }
            }
            ok_reply(v)
        };
        let (t, peer) = FakePeer::start(greeting(), handler);
        let mut q = Qmp::connect(t, ACK).unwrap();
        assert!(
            Input::new(&mut q)
                .chord(&["ctrl", "alt", "delete"])
                .is_err()
        );
        let ev = events_of(&peer);
        assert!(
            ev.contains(&("alt".into(), false)) && ev.contains(&("ctrl".into(), false)),
            "{ev:?}"
        );
        let downs: Vec<_> = ev.iter().filter(|(_, d)| *d).collect();
        let ups: Vec<_> = ev.iter().filter(|(_, d)| !*d).collect();
        assert_eq!(
            downs.len() - 1,
            ups.len(),
            "every acknowledged press was released: {ev:?}"
        );
    }

    #[test]
    fn rig_a2_pointer_events_and_range_check() {
        let (t, peer) = FakePeer::start(greeting(), ok_reply);
        let mut q = Qmp::connect(t, ACK).unwrap();
        let mut i = Input::new(&mut q);
        i.move_rel(5, -3).unwrap();
        i.move_abs(100, 200).unwrap();
        i.click("left").unwrap();
        assert!(i.move_abs(40000, 0).is_err());
        let last = peer.received().last().unwrap().clone();
        assert_eq!(last["arguments"]["events"][0]["data"]["down"], false);
    }

    #[test]
    fn rig_a2_ppm_round_trip_and_rejects_bad_input() {
        let mut f = Frame::solid(4, 3, [1, 2, 3]);
        f.set(2, 1, [9, 9, 9]);
        assert_eq!(Frame::from_ppm(&f.to_ppm()).unwrap(), f);
        assert!(Frame::from_ppm(b"P3\n1 1\n255\n").is_err());
        assert!(Frame::from_ppm(b"P6\n2 2\n255\nabc").is_err());
    }

    #[test]
    fn rig_a2_changed_canary_fails_comparison_but_masked_changes_do_not() {
        let base = Frame::solid(16, 16, [10, 20, 30]);
        let mut changed = base.clone();
        changed.set(3, 3, [200, 20, 30]);
        assert_eq!(compare(&changed, &base, &[], 0), Err(Diff { pixels: 1 }));
        assert!(
            compare(
                &changed,
                &base,
                &[Rect {
                    x: 0,
                    y: 0,
                    w: 8,
                    h: 8
                }],
                0
            )
            .is_ok(),
            "pixel is inside the masked region"
        );
        assert!(
            compare(&changed, &base, &[], 200).is_ok(),
            "within tolerance"
        );
        assert!(
            compare(&Frame::solid(2, 2, [0; 3]), &base, &[], 0).is_err(),
            "size mismatch"
        );
    }

    #[test]
    fn rig_a2_protected_regions_never_reach_exported_images() {
        let dir = crate::tmp::TempDir::new("screen");
        let mut secret = Frame::solid(8, 8, [0, 0, 0]);
        for x in 2..6 {
            for y in 2..6 {
                secret.set(x, y, [251, 77, 13]);
            }
        }
        let raw = dir.path().join("raw.ppm");
        let export = dir.path().join("export.ppm");
        let ppm = secret.to_ppm();
        let handler = {
            let raw = raw.clone();
            move |v: &Value| -> Vec<Act> {
                if v["execute"] == "screendump" {
                    std::fs::write(&raw, &ppm).unwrap();
                }
                ok_reply(v)
            }
        };
        let (t, _p) = FakePeer::start(greeting(), handler);
        let mut q = Qmp::connect(t, ACK).unwrap();
        let masks = [Rect {
            x: 2,
            y: 2,
            w: 4,
            h: 4,
        }];
        let safe = capture_masked(&mut q, &raw, &export, &masks).unwrap();
        let written = std::fs::read(&export).unwrap();
        assert_eq!(Frame::from_ppm(&written).unwrap(), safe);
        assert!(
            !written.windows(3).skip(12).any(|w| w == [251, 77, 13]),
            "secret pixel value leaked"
        );
        assert!(!raw.exists(), "unmasked dump must be deleted");
    }

    #[test]
    fn rig_a2_semantic_state_is_compared_alongside_pixels() {
        let s = parse_state("noise\n[STATE] window=Files focused=true\n[STATE] focused=false\n");
        assert!(expect_state(&s, &[("window", "Files"), ("focused", "false")]).is_ok());
        assert!(
            expect_state(&s, &[("window", "Editor")])
                .unwrap_err()
                .contains("expected Editor")
        );
    }
}
