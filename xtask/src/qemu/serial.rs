//! RIG-A1: match serial events with deadlines.
//!
//! A pass requires the *intended transcript*: every ordered marker, from a fresh
//! sink, for the right run, with a single boot and no unexpected panic, even after
//! readiness. The matcher is a pure state machine driven by byte chunks and an
//! explicit clock, so replays are deterministic.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

/// What a transcript must contain.
#[derive(Clone, Debug)]
pub struct Expectation {
    /// Boot identity. Any `run=<x>` token that differs marks a stale or foreign line.
    pub run_id: Option<String>,
    /// Line fragment that starts each boot. A second occurrence is a duplicate boot.
    pub boot_start: Option<String>,
    /// Ordered line fragments that must each appear, in order.
    pub markers: Vec<String>,
    /// For an intentional-fault exit: the line that proves the planned fault happened.
    /// It is required after every marker and is the only line allowed to look like a panic.
    pub fault: Option<String>,
    /// Case-insensitive fragments that always indicate a crash.
    pub panic_patterns: Vec<String>,
    /// Total time allowed to reach readiness.
    pub deadline: Duration,
    /// Maximum silence before progress is considered lost.
    pub progress_timeout: Duration,
    /// Time to keep watching after readiness so a late panic is still caught.
    pub quiet_period: Duration,
}

impl Expectation {
    /// Sensible defaults around a list of markers.
    pub fn new(markers: &[&str]) -> Expectation {
        Expectation {
            run_id: None,
            boot_start: None,
            markers: markers.iter().map(|m| m.to_string()).collect(),
            fault: None,
            panic_patterns: ["panic", "double fault", "triple fault", "kernel fault"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            deadline: Duration::from_secs(120),
            progress_timeout: Duration::from_secs(60),
            quiet_period: Duration::from_millis(500),
        }
    }
}

/// Why a transcript failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The deadline passed before all markers appeared.
    Timeout {
        /// First marker never seen.
        missing: String,
    },
    /// No output for too long.
    NoProgress {
        /// First marker never seen.
        missing: String,
    },
    /// A later marker arrived before an earlier one.
    OutOfOrder {
        /// The marker that arrived early.
        got: String,
        /// The marker that was expected.
        expected: String,
    },
    /// The boot-start line appeared again.
    DuplicateBoot {
        /// Number of boots seen.
        boots: u32,
    },
    /// The boot restarted before readiness: the guest is in a reset loop.
    ResetLoop {
        /// Number of boots seen.
        boots: u32,
    },
    /// A crash line outside an intentional fault.
    Panic {
        /// The offending line.
        line: String,
        /// True if every marker had already been seen.
        after_ready: bool,
    },
    /// A line carrying another run's identity.
    StaleRun {
        /// Identity found.
        found: String,
        /// Identity expected.
        expected: String,
    },
    /// The guest ended before readiness.
    ExitedEarly {
        /// First marker never seen.
        missing: String,
    },
}

/// Current verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Still waiting.
    Running,
    /// The intended transcript was observed.
    Pass,
    /// The transcript can no longer pass.
    Fail(Failure),
}

/// Where each marker matched, for evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matched {
    /// Marker text.
    pub marker: String,
    /// 1-based line number in the transcript.
    pub line: usize,
    /// Time since the start of the run.
    pub at: Duration,
}

/// The matcher.
pub struct SerialMatcher {
    exp: Expectation,
    partial: Vec<u8>,
    lines: usize,
    next: usize,
    fault_seen: bool,
    boots: u32,
    last_data: Duration,
    ready_at: Option<Duration>,
    matched: Vec<Matched>,
    verdict: Verdict,
}

impl SerialMatcher {
    /// Start at time zero.
    pub fn new(exp: Expectation) -> SerialMatcher {
        SerialMatcher {
            exp,
            partial: vec![],
            lines: 0,
            next: 0,
            fault_seen: false,
            boots: 0,
            last_data: Duration::ZERO,
            ready_at: None,
            matched: vec![],
            verdict: Verdict::Running,
        }
    }

    /// Markers matched so far.
    pub fn matched(&self) -> &[Matched] {
        &self.matched
    }

    /// Number of boots observed.
    pub fn boots(&self) -> u32 {
        self.boots
    }

    fn failed(&mut self, f: Failure) {
        if !matches!(self.verdict, Verdict::Fail(_)) {
            self.verdict = Verdict::Fail(f);
        }
    }

    fn all_markers_seen(&self) -> bool {
        self.next >= self.exp.markers.len()
    }

    fn missing(&self) -> String {
        match self.exp.markers.get(self.next) {
            Some(m) => m.clone(),
            None => self.exp.fault.clone().unwrap_or_else(|| "(none)".into()),
        }
    }

    fn line(&mut self, text: &str, now: Duration) {
        self.lines += 1;
        let lower = text.to_ascii_lowercase();
        let is_fault_line = self.exp.fault.as_deref().is_some_and(|f| text.contains(f));
        let looks_like_panic = self
            .exp
            .panic_patterns
            .iter()
            .any(|p| lower.contains(&p.to_ascii_lowercase()));

        if looks_like_panic {
            if is_fault_line && self.all_markers_seen() && !self.fault_seen {
                self.fault_seen = true;
            } else if !(is_fault_line && self.fault_seen) {
                let after_ready = self.all_markers_seen();
                self.failed(Failure::Panic {
                    line: text.to_string(),
                    after_ready,
                });
                return;
            }
        } else if is_fault_line && self.all_markers_seen() {
            self.fault_seen = true;
        }

        if let Some(want) = &self.exp.run_id {
            let mut present = false;
            for token in text
                .split_ascii_whitespace()
                .filter_map(|s| s.strip_prefix("run="))
            {
                let found = token.trim_end_matches(']');
                if present || found != want {
                    self.failed(Failure::StaleRun {
                        found: found.into(),
                        expected: want.clone(),
                    });
                    return;
                }
                present = true;
            }
            if !present && (is_fault_line || self.exp.markers.iter().any(|m| text.contains(m))) {
                self.failed(Failure::StaleRun {
                    found: String::new(),
                    expected: want.clone(),
                });
                return;
            }
        }

        if let Some(start) = &self.exp.boot_start {
            if text.contains(start.as_str()) {
                self.boots += 1;
                if self.boots >= 2 {
                    let boots = self.boots;
                    // Restarting before readiness is a reset loop; afterwards it is a second boot.
                    if self.all_markers_seen() {
                        self.failed(Failure::DuplicateBoot { boots });
                    } else {
                        self.failed(Failure::ResetLoop { boots });
                    }
                    return;
                }
            }
        }

        if let Some(expected) = self.exp.markers.get(self.next).cloned() {
            if text.contains(&expected) {
                self.matched.push(Matched {
                    marker: expected,
                    line: self.lines,
                    at: now,
                });
                self.next += 1;
            } else if let Some(early) = self.exp.markers[self.next + 1..]
                .iter()
                .find(|m| text.contains(m.as_str()))
                .cloned()
            {
                self.failed(Failure::OutOfOrder {
                    got: early,
                    expected,
                });
                return;
            }
        }
        if self.ready_at.is_none()
            && self.all_markers_seen()
            && (self.exp.fault.is_none() || self.fault_seen)
        {
            self.ready_at = Some(now);
        }
    }

    /// Feed bytes that arrived at `now` (time since the start of the run).
    pub fn feed(&mut self, bytes: &[u8], now: Duration) -> Verdict {
        if !bytes.is_empty() {
            self.last_data = now;
        }
        self.partial.extend_from_slice(bytes);
        while let Some(pos) = self.partial.iter().position(|b| *b == b'\n') {
            let raw: Vec<u8> = self.partial.drain(..=pos).collect();
            let text = String::from_utf8_lossy(&raw)
                .trim_end_matches(['\r', '\n'])
                .to_string();
            if self.verdict == Verdict::Running || matches!(self.verdict, Verdict::Pass) {
                self.line(&text, now);
            }
        }
        self.tick(now)
    }

    /// Evaluate deadlines at `now`.
    pub fn tick(&mut self, now: Duration) -> Verdict {
        if self.verdict == Verdict::Running {
            match self.ready_at {
                Some(r) if now >= r + self.exp.quiet_period => self.verdict = Verdict::Pass,
                Some(_) => {}
                None => {
                    if now >= self.exp.deadline {
                        let missing = self.missing();
                        self.failed(Failure::Timeout { missing });
                    } else if now.saturating_sub(self.last_data) >= self.exp.progress_timeout {
                        let missing = self.missing();
                        self.failed(Failure::NoProgress { missing });
                    }
                }
            }
        }
        self.verdict.clone()
    }

    /// The guest ended at `now`. A partial last line is processed first.
    pub fn finish(&mut self, now: Duration) -> Verdict {
        if !self.partial.is_empty() {
            let rest = std::mem::take(&mut self.partial);
            let text = String::from_utf8_lossy(&rest).into_owned();
            if !matches!(self.verdict, Verdict::Fail(_)) {
                self.line(&text, now);
            }
        }
        if self.verdict == Verdict::Running {
            if self.ready_at.is_some() {
                self.verdict = Verdict::Pass;
            } else {
                let missing = self.missing();
                self.failed(Failure::ExitedEarly { missing });
            }
        }
        self.verdict.clone()
    }
}

/// Reads appended bytes from a log file that this run created.
pub struct Follower {
    file: File,
    pos: u64,
}

impl Follower {
    /// Open the sink. It must exist (QEMU creates or truncates it).
    pub fn open(path: &Path) -> std::io::Result<Follower> {
        Ok(Follower {
            file: File::open(path)?,
            pos: 0,
        })
    }

    /// New bytes since the last call.
    pub fn read_new(&mut self) -> std::io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(self.pos))?;
        let mut buf = vec![];
        self.file.read_to_end(&mut buf)?;
        self.pos += buf.len() as u64;
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn expect() -> Expectation {
        let mut e = Expectation::new(&["[QZ:ENTRY]", "[QZ:MEM]", "[QZ:BOOT]"]);
        e.run_id = Some("r1".into());
        e.boot_start = Some("[QZ:ENTRY]".into());
        e.quiet_period = ms(100);
        e.deadline = ms(10_000);
        e.progress_timeout = ms(2_000);
        e
    }

    const GOOD: &str =
        "firmware noise\n[QZ:ENTRY] run=r1 build=b\n[QZ:MEM] run=r1 pages=10\n[QZ:BOOT] run=r1\n";

    fn replay(e: Expectation, text: &str) -> Verdict {
        let mut m = SerialMatcher::new(e);
        let mut t = 0;
        for line in text.split_inclusive('\n') {
            t += 10;
            m.feed(line.as_bytes(), ms(t));
        }
        m.tick(ms(t + 500))
    }

    #[test]
    fn rig_a1_missing_or_ambiguous_identity_fails() {
        for bad in ["", "rerun=r1", "run=r1 run=old"] {
            assert!(matches!(
                replay(expect(), &GOOD.replace("run=r1", bad)),
                Verdict::Fail(_)
            ));
        }
    }

    #[test]
    fn rig_a1_late_panic_invalidates_readiness() {
        for suffix in ["panic: late\n", "panic: late"] {
            let mut m = SerialMatcher::new(expect());
            m.feed(GOOD.as_bytes(), ms(1));
            assert_eq!(m.tick(ms(101)), Verdict::Pass);
            m.feed(suffix.as_bytes(), ms(102));
            assert!(matches!(
                m.finish(ms(103)),
                Verdict::Fail(Failure::Panic {
                    after_ready: true,
                    ..
                })
            ));
        }
    }

    #[test]
    fn rig_a1_the_intended_transcript_passes_and_only_that() {
        assert_eq!(replay(expect(), GOOD), Verdict::Pass);
    }

    #[test]
    fn rig_a1_lines_split_at_arbitrary_byte_boundaries() {
        let mut m = SerialMatcher::new(expect());
        for (i, chunk) in GOOD.as_bytes().chunks(3).enumerate() {
            m.feed(chunk, ms(i as u64));
        }
        assert_eq!(m.tick(ms(1_000)), Verdict::Pass);
        assert_eq!(m.matched().len(), 3);
        assert_eq!(m.matched()[1].line, 3);
    }

    #[test]
    fn rig_a1_out_of_order_markers_fail() {
        let text = "[QZ:ENTRY] run=r1\n[QZ:BOOT] run=r1\n[QZ:MEM] run=r1\n";
        assert_eq!(
            replay(expect(), text),
            Verdict::Fail(Failure::OutOfOrder {
                got: "[QZ:BOOT]".into(),
                expected: "[QZ:MEM]".into()
            })
        );
    }

    #[test]
    fn rig_a1_duplicate_boot_and_reset_loop_fail() {
        let twice = format!("{GOOD}[QZ:ENTRY] run=r1\n");
        assert_eq!(
            replay(expect(), &twice),
            Verdict::Fail(Failure::DuplicateBoot { boots: 2 })
        );
        let looped = "[QZ:ENTRY] run=r1\n[QZ:ENTRY] run=r1\n[QZ:ENTRY] run=r1\n";
        assert_eq!(
            replay(expect(), looped),
            Verdict::Fail(Failure::ResetLoop { boots: 2 }),
            "first failure is sticky"
        );
    }

    #[test]
    fn rig_a1_panic_after_readiness_fails_even_in_the_quiet_period() {
        let text = format!("{GOOD}KERNEL PANIC: oops\n");
        match replay(expect(), &text) {
            Verdict::Fail(Failure::Panic { after_ready, line }) => {
                assert!(after_ready);
                assert!(line.contains("oops"));
            }
            other => panic!("{other:?}"),
        }
        let early = "[QZ:ENTRY] run=r1\nthread panicked at x\n";
        assert!(matches!(
            replay(expect(), early),
            Verdict::Fail(Failure::Panic {
                after_ready: false,
                ..
            })
        ));
    }

    #[test]
    fn rig_a1_stale_run_ids_fail() {
        let text = "[QZ:ENTRY] run=old\n";
        assert_eq!(
            replay(expect(), text),
            Verdict::Fail(Failure::StaleRun {
                found: "old".into(),
                expected: "r1".into()
            })
        );
    }

    #[test]
    fn rig_a1_missing_progress_and_deadline_fail() {
        let mut m = SerialMatcher::new(expect());
        m.feed(b"[QZ:ENTRY] run=r1\n", ms(10));
        assert_eq!(m.tick(ms(1_000)), Verdict::Running);
        assert_eq!(
            m.tick(ms(2_100)),
            Verdict::Fail(Failure::NoProgress {
                missing: "[QZ:MEM]".into()
            })
        );
        let mut chatty = expect();
        chatty.progress_timeout = ms(60_000);
        let mut m = SerialMatcher::new(chatty);
        for t in (0..11_000).step_by(500) {
            m.feed(b"noise\n", ms(t));
        }
        assert!(matches!(
            m.tick(ms(10_500)),
            Verdict::Fail(Failure::Timeout { .. })
        ));
    }

    #[test]
    fn rig_a1_exit_before_readiness_is_a_failure_not_a_pass() {
        let mut m = SerialMatcher::new(expect());
        m.feed(b"[QZ:ENTRY] run=r1\n", ms(1));
        assert_eq!(
            m.finish(ms(2)),
            Verdict::Fail(Failure::ExitedEarly {
                missing: "[QZ:MEM]".into()
            })
        );
        let mut m = SerialMatcher::new(expect());
        m.feed(GOOD.as_bytes(), ms(1));
        assert_eq!(m.finish(ms(2)), Verdict::Pass);
    }

    #[test]
    fn rig_a1_intentional_fault_exit_is_distinct_from_a_normal_exit() {
        let mut e = Expectation::new(&["[QZ:ENTRY]"]);
        e.fault = Some("[QZ:FAULT-EXPECTED]".into());
        e.quiet_period = ms(10);
        let planned = "[QZ:ENTRY] run=r1\n[QZ:FAULT-EXPECTED] panic: page fault at 0xdead\n";
        assert_eq!(replay(e.clone(), planned), Verdict::Pass);
        // The same fault text before every marker is not the planned one.
        let unplanned = "KERNEL PANIC page fault\n[QZ:ENTRY]\n";
        assert!(matches!(
            replay(e.clone(), unplanned),
            Verdict::Fail(Failure::Panic { .. })
        ));
        // A normal expectation treats the very same fault line as a failure.
        let normal = Expectation::new(&["[QZ:ENTRY]"]);
        assert!(matches!(
            replay(normal, planned),
            Verdict::Fail(Failure::Panic { .. })
        ));
        // A planned fault that never happens cannot pass.
        let mut m = SerialMatcher::new(e);
        m.feed(b"[QZ:ENTRY] run=r1\n", ms(1));
        assert_eq!(
            m.finish(ms(2)),
            Verdict::Fail(Failure::ExitedEarly {
                missing: "[QZ:FAULT-EXPECTED]".into()
            })
        );
    }

    #[test]
    fn rig_a1_follower_reads_only_new_bytes() {
        let dir = crate::tmp::TempDir::new("follower");
        let p = dir.path().join("serial.log");
        std::fs::write(&p, b"abc").unwrap();
        let mut f = Follower::open(&p).unwrap();
        assert_eq!(f.read_new().unwrap(), b"abc");
        assert_eq!(f.read_new().unwrap(), b"");
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"def")
            .unwrap();
        assert_eq!(f.read_new().unwrap(), b"def");
    }
}
