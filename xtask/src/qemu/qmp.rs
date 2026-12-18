//! LAB-C2: a QMP supervisor that controls, and always reaps, exactly one VM.
//!
//! The protocol is: read the greeting, negotiate capabilities, then issue one
//! ID-tagged command at a time while demultiplexing asynchronous events. Every wait
//! has a deadline. Any fatal failure terminates and reaps the child so a hung VM can
//! never outlive its test.

use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAX_FRAME: usize = 1 << 20;
const STDERR_CAP: usize = 256 * 1024;

/// Incremental splitter for a stream of JSON values.
#[derive(Default)]
pub struct Framer {
    buf: Vec<u8>,
}

impl Framer {
    /// Append bytes received from the peer.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Next complete value, `Ok(None)` if more bytes are needed.
    pub fn next_value(&mut self) -> Result<Option<Value>, String> {
        let start = self
            .buf
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .unwrap_or(self.buf.len());
        self.buf.drain(..start);
        if self.buf.is_empty() {
            return Ok(None);
        }
        if self.buf.len() > MAX_FRAME {
            return Err(format!("QMP frame exceeds {MAX_FRAME} bytes"));
        }
        let mut stream = serde_json::Deserializer::from_slice(&self.buf).into_iter::<Value>();
        match stream.next() {
            Some(Ok(v)) => {
                let used = stream.byte_offset();
                self.buf.drain(..used);
                if v.is_object() {
                    Ok(Some(v))
                } else {
                    Err(format!("QMP message is not an object: {v}"))
                }
            }
            Some(Err(e)) if e.is_eof() => Ok(None),
            Some(Err(e)) => Err(format!("invalid JSON from QEMU: {e}")),
            None => Ok(None),
        }
    }

    /// True if undecoded bytes remain (a truncated message at end of stream).
    pub fn has_partial(&self) -> bool {
        self.buf.iter().any(|b| !b.is_ascii_whitespace())
    }
}

/// Why a QMP operation failed.
#[derive(Debug, Clone)]
pub enum QmpError {
    /// A deadline passed.
    Timeout {
        /// What was awaited.
        what: String,
        /// How long was allowed.
        waited: Duration,
        /// Captured stderr tail.
        stderr: String,
    },
    /// The peer closed its output or the process exited.
    PeerExited {
        /// What was awaited.
        what: String,
        /// Exit status if known.
        status: Option<String>,
        /// Captured stderr tail.
        stderr: String,
    },
    /// Malformed or unexpected protocol traffic.
    Protocol(String),
    /// QEMU rejected a command.
    Remote {
        /// Error class from QEMU.
        class: String,
        /// Description from QEMU.
        desc: String,
    },
    /// Local I/O failed.
    Io(String),
}

impl fmt::Display for QmpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tail = |s: &str| {
            if s.is_empty() {
                String::new()
            } else {
                format!("\n--- qemu stderr ---\n{s}")
            }
        };
        match self {
            QmpError::Timeout {
                what,
                waited,
                stderr,
            } => write!(
                f,
                "timed out after {waited:?} waiting for {what}{}",
                tail(stderr)
            ),
            QmpError::PeerExited {
                what,
                status,
                stderr,
            } => {
                write!(
                    f,
                    "QEMU exited ({}) while waiting for {what}{}",
                    status.as_deref().unwrap_or("status unknown"),
                    tail(stderr)
                )
            }
            QmpError::Protocol(m) => write!(f, "QMP protocol error: {m}"),
            QmpError::Remote { class, desc } => write!(f, "QMP command failed: {class}: {desc}"),
            QmpError::Io(m) => write!(f, "QMP I/O error: {m}"),
        }
    }
}

impl std::error::Error for QmpError {}

enum Item {
    Msg(Value),
    Eof { truncated: bool },
    Bad(String),
}

/// Byte streams to and from a QMP peer, plus the child (if any) to reap.
pub struct Transport {
    /// Bytes from the peer.
    pub reader: Box<dyn Read + Send>,
    /// Bytes to the peer.
    pub writer: Box<dyn Write + Send>,
    /// Owned child process, killed and reaped on fatal errors.
    pub child: Option<Child>,
    /// Shared stderr capture.
    pub stderr: Arc<Mutex<Vec<u8>>>,
}

impl Transport {
    /// Transport with no child and no stderr (in-memory peers).
    pub fn bare(reader: Box<dyn Read + Send>, writer: Box<dyn Write + Send>) -> Transport {
        Transport {
            reader,
            writer,
            child: None,
            stderr: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

/// A connected QMP session.
pub struct Qmp {
    writer: Box<dyn Write + Send>,
    rx: Receiver<Item>,
    child: Option<Child>,
    stderr: Arc<Mutex<Vec<u8>>>,
    events: VecDeque<Value>,
    seen_events: Vec<Value>,
    next_id: u64,
    exit: Option<ExitStatus>,
    dead: Option<QmpError>,
}

impl Qmp {
    /// Spawn `exe args…` with piped stdio and connect.
    pub fn spawn(
        exe: &Path,
        args: &[std::ffi::OsString],
        handshake: Duration,
    ) -> Result<Qmp, QmpError> {
        let mut child = Command::new(exe)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| QmpError::Io(format!("cannot start {}: {e}", exe.display())))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| QmpError::Io("no stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| QmpError::Io("no stdout".into()))?;
        let mut stderr_pipe = child
            .stderr
            .take()
            .ok_or_else(|| QmpError::Io("no stderr".into()))?;
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&captured);
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = stderr_pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut g = sink.lock().unwrap_or_else(|p| p.into_inner());
                if g.len() < STDERR_CAP {
                    g.extend_from_slice(&buf[..n]);
                }
            }
        });
        Qmp::connect(
            Transport {
                reader: Box::new(stdout),
                writer: Box::new(stdin),
                child: Some(child),
                stderr: captured,
            },
            handshake,
        )
    }

    /// Greeting and capability negotiation over an existing transport.
    pub fn connect(t: Transport, handshake: Duration) -> Result<Qmp, QmpError> {
        let (tx, rx) = mpsc::channel();
        let mut reader = t.reader;
        thread::spawn(move || {
            let mut framer = Framer::default();
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = tx.send(Item::Eof {
                            truncated: framer.has_partial(),
                        });
                        return;
                    }
                    Ok(n) => framer.push(&buf[..n]),
                }
                loop {
                    match framer.next_value() {
                        Ok(Some(v)) => {
                            if tx.send(Item::Msg(v)).is_err() {
                                return;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            let _ = tx.send(Item::Bad(e));
                            return;
                        }
                    }
                }
            }
        });
        let mut q = Qmp {
            writer: t.writer,
            rx,
            child: t.child,
            stderr: t.stderr,
            events: VecDeque::new(),
            seen_events: vec![],
            next_id: 1,
            exit: None,
            dead: None,
        };
        let deadline = Instant::now() + handshake;
        if let Err(e) = q.recv_until(deadline, "the QMP greeting", handshake, |m| {
            m.get("QMP").is_some()
        }) {
            return Err(q.fail(e));
        }
        match q.execute_with("qmp_capabilities", None, handshake) {
            Ok(_) => Ok(q),
            Err(e) => Err(q.fail(e)),
        }
    }

    fn stderr_tail(&self) -> String {
        let g = self.stderr.lock().unwrap_or_else(|p| p.into_inner());
        let s = String::from_utf8_lossy(&g).into_owned();
        let lines: Vec<&str> = s.lines().rev().take(30).collect();
        lines.into_iter().rev().collect::<Vec<_>>().join("\n")
    }

    /// Kill and reap the child. Safe to call repeatedly.
    pub fn terminate(&mut self) {
        if let Some(mut c) = self.child.take() {
            if self.exit.is_none() {
                if let Ok(Some(st)) = c.try_wait() {
                    self.exit = Some(st);
                } else {
                    let _ = c.kill();
                    self.exit = c.wait().ok();
                }
            }
        }
    }

    fn fail(&mut self, e: QmpError) -> QmpError {
        // Give a just-exited process a moment so the exit status makes it into the message.
        let e = match e {
            QmpError::PeerExited {
                what,
                status: None,
                stderr,
            } => {
                let status = self.child.as_mut().and_then(|c| {
                    for _ in 0..20 {
                        if let Ok(Some(st)) = c.try_wait() {
                            return Some(st.to_string());
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                    None
                });
                QmpError::PeerExited {
                    what,
                    status,
                    stderr: if stderr.is_empty() {
                        self.stderr_tail()
                    } else {
                        stderr
                    },
                }
            }
            other => other,
        };
        self.terminate();
        self.dead = Some(e.clone());
        e
    }

    fn recv_until(
        &mut self,
        deadline: Instant,
        what: &str,
        allowed: Duration,
        mut accept: impl FnMut(&Value) -> bool,
    ) -> Result<Value, QmpError> {
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(QmpError::Timeout {
                    what: what.into(),
                    waited: allowed,
                    stderr: self.stderr_tail(),
                });
            }
            match self.rx.recv_timeout(deadline - now) {
                Ok(Item::Msg(m)) => {
                    if m.get("event").is_some() {
                        self.seen_events.push(m.clone());
                        self.events.push_back(m);
                    } else if accept(&m) {
                        return Ok(m);
                    } else {
                        return Err(QmpError::Protocol(format!(
                            "unexpected message while waiting for {what}: {m}"
                        )));
                    }
                }
                Ok(Item::Bad(e)) => return Err(QmpError::Protocol(e)),
                Ok(Item::Eof { truncated }) => {
                    if truncated {
                        return Err(QmpError::Protocol(format!(
                            "stream ended in the middle of a message while waiting for {what}"
                        )));
                    }
                    return Err(QmpError::PeerExited {
                        what: what.into(),
                        status: None,
                        stderr: self.stderr_tail(),
                    });
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(QmpError::Timeout {
                        what: what.into(),
                        waited: allowed,
                        stderr: self.stderr_tail(),
                    });
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(QmpError::PeerExited {
                        what: what.into(),
                        status: None,
                        stderr: self.stderr_tail(),
                    });
                }
            }
        }
    }

    fn execute_with(
        &mut self,
        cmd: &str,
        args: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, QmpError> {
        if let Some(e) = &self.dead {
            return Err(e.clone());
        }
        let id = format!("orion-{}", self.next_id);
        self.next_id += 1;
        let mut msg = json!({ "execute": cmd, "id": id });
        if let Some(a) = args {
            msg["arguments"] = a;
        }
        let mut line = msg.to_string();
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .and_then(|_| self.writer.flush())
            .map_err(|e| QmpError::PeerExited {
                what: format!("`{cmd}` to be written ({e})"),
                status: None,
                stderr: self.stderr_tail(),
            })?;
        let reply = self.recv_until(
            Instant::now() + timeout,
            &format!("the reply to `{cmd}`"),
            timeout,
            |m| m.get("return").is_some() || m.get("error").is_some(),
        )?;
        if reply.get("id").and_then(Value::as_str) != Some(id.as_str()) {
            return Err(QmpError::Protocol(format!(
                "reply id {:?} does not match command id {id}",
                reply.get("id")
            )));
        }
        if let Some(err) = reply.get("error") {
            return Err(QmpError::Remote {
                class: err["class"].as_str().unwrap_or("?").to_string(),
                desc: err["desc"].as_str().unwrap_or("?").to_string(),
            });
        }
        Ok(reply["return"].clone())
    }

    /// Run one command and wait for its acknowledged reply. Fatal failures reap the child.
    pub fn execute(
        &mut self,
        cmd: &str,
        args: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, QmpError> {
        match self.execute_with(cmd, args, timeout) {
            Err(e @ QmpError::Remote { .. }) => Err(e),
            Err(e) => Err(self.fail(e)),
            Ok(v) => Ok(v),
        }
    }

    /// Wait for an asynchronous event by name, returning it. Other events stay queued in order.
    pub fn wait_event(&mut self, name: &str, timeout: Duration) -> Result<Value, QmpError> {
        let deadline = Instant::now() + timeout;
        let what = format!("event {name}");
        loop {
            if let Some(pos) = self.events.iter().position(|e| e["event"] == name) {
                return Ok(self.events.remove(pos).unwrap_or(Value::Null));
            }
            // Events are queued inside `recv_until`; anything else is unexpected here.
            if let Err(e) = self.recv_until(deadline, &what, timeout, |_| false) {
                return Err(self.fail(e));
            }
        }
    }

    /// Every event observed so far, in arrival order.
    pub fn observed_events(&self) -> &[Value] {
        &self.seen_events
    }

    /// Collect events that have already arrived, without waiting.
    pub fn poll_events(&mut self) -> Vec<Value> {
        while let Ok(item) = self.rx.try_recv() {
            if let Item::Msg(m) = item {
                if m.get("event").is_some() {
                    self.seen_events.push(m.clone());
                    self.events.push_back(m);
                }
            }
        }
        self.events.drain(..).collect()
    }

    /// Ask QEMU to quit, then make sure the process is gone.
    pub fn quit(&mut self, grace: Duration) -> Option<ExitStatus> {
        let _ = self.execute_with("quit", None, grace);
        if let Some(c) = self.child.as_mut() {
            let end = Instant::now() + grace;
            while Instant::now() < end {
                if let Ok(Some(st)) = c.try_wait() {
                    self.exit = Some(st);
                    self.child = None;
                    return self.exit;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        self.terminate();
        self.exit
    }

    /// True while the owned child process is still alive.
    pub fn child_running(&mut self) -> bool {
        match self.child.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Process id of the owned child, if it has not been reaped.
    pub fn child_id(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    /// Exit status once the child has been reaped.
    pub fn exit_status(&self) -> Option<ExitStatus> {
        self.exit
    }
}

impl Drop for Qmp {
    fn drop(&mut self) {
        self.terminate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qemu::fake::{Act, FakePeer, ok_reply};

    const T: Duration = Duration::from_secs(5);
    const SHORT: Duration = Duration::from_millis(300);

    fn greeting() -> Vec<Act> {
        vec![Act::raw(
            "{\"QMP\":{\"version\":{\"qemu\":{\"major\":11}},\"capabilities\":[\"oob\"]}}\n",
        )]
    }

    fn standard(v: &Value) -> Vec<Act> {
        match v["execute"].as_str() {
            Some("query-status") => vec![Act::raw(format!(
                "{{\"return\":{{\"status\":\"running\",\"running\":true}},\"id\":{}}}\n",
                v["id"]
            ))],
            _ => ok_reply(v),
        }
    }

    #[test]
    fn lab_c2_framer_handles_split_and_concatenated_json() {
        let mut f = Framer::default();
        f.push(br#"{"a":"#);
        assert_eq!(f.next_value().unwrap(), None);
        f.push(b"1}\n{\"b\":2}{\"c\"");
        assert_eq!(f.next_value().unwrap(), Some(json!({"a":1})));
        assert_eq!(f.next_value().unwrap(), Some(json!({"b":2})));
        assert_eq!(f.next_value().unwrap(), None);
        assert!(f.has_partial());
        f.push(b":3}");
        assert_eq!(f.next_value().unwrap(), Some(json!({"c":3})));
        assert!(!f.has_partial());
    }

    #[test]
    fn lab_c2_framer_rejects_garbage_and_non_objects() {
        let mut f = Framer::default();
        f.push(b"not json\n");
        assert!(f.next_value().unwrap_err().contains("invalid JSON"));
        let mut f = Framer::default();
        f.push(b"[1,2]\n");
        assert!(f.next_value().unwrap_err().contains("not an object"));
    }

    #[test]
    fn lab_c2_handshake_and_ordered_commands() {
        let (t, peer) = FakePeer::start(greeting(), standard);
        let mut q = Qmp::connect(t, T).unwrap();
        let st = q.execute("query-status", None, T).unwrap();
        assert_eq!(st["status"], "running");
        let got: Vec<String> = peer
            .received()
            .iter()
            .map(|v| v["execute"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(got, ["qmp_capabilities", "query-status"]);
        let ids: Vec<String> = peer
            .received()
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids, ["orion-1", "orion-2"]);
    }

    #[test]
    fn lab_c2_wait_for_new_event_keeps_unrelated_events() {
        let (t, _peer) = FakePeer::start(greeting(), |v| {
            let mut acts = standard(v);
            acts.push(Act::raw("{\"event\":\"RESET\"}\n{\"event\":\"STOP\"}\n"));
            acts
        });
        let mut q = Qmp::connect(t, T).unwrap();
        assert_eq!(q.wait_event("STOP", T).unwrap()["event"], "STOP");
        assert_eq!(q.wait_event("RESET", T).unwrap()["event"], "RESET");
        assert!(q.poll_events().is_empty());
        assert_eq!(q.observed_events().len(), 2);
    }

    #[test]
    fn lab_c2_interleaved_events_are_demultiplexed_in_order() {
        let handler = |v: &Value| -> Vec<Act> {
            let mut acts = vec![Act::raw(
                "{\"event\":\"RTC_CHANGE\",\"data\":{\"offset\":0}}\n",
            )];
            acts.extend(standard(v));
            acts.push(Act::raw("{\"event\":\"STOP\"}\n"));
            acts
        };
        let (t, _peer) = FakePeer::start(greeting(), handler);
        let mut q = Qmp::connect(t, T).unwrap();
        assert_eq!(
            q.execute("query-status", None, T).unwrap()["status"],
            "running"
        );
        let stop = q.wait_event("STOP", T).unwrap();
        assert_eq!(stop["event"], "STOP");
        let names: Vec<&str> = q
            .observed_events()
            .iter()
            .map(|e| e["event"].as_str().unwrap())
            .collect();
        assert!(
            names.starts_with(&["RTC_CHANGE"]) && names.contains(&"STOP"),
            "{names:?}"
        );
        let rtc = names.iter().position(|n| *n == "RTC_CHANGE").unwrap();
        let stop_pos = names.iter().rposition(|n| *n == "STOP").unwrap();
        assert!(rtc < stop_pos);
    }

    #[test]
    fn lab_c2_json_split_across_writes_is_reassembled() {
        let handler = |v: &Value| -> Vec<Act> {
            let reply = format!("{{\"return\":{{}},\"id\":{}}}\n", v["id"]);
            let (a, b) = reply.split_at(9);
            vec![
                Act::raw(a.to_string()),
                Act::Sleep(Duration::from_millis(40)),
                Act::raw(b.to_string()),
            ]
        };
        let (t, _p) = FakePeer::start(greeting(), handler);
        let mut q = Qmp::connect(t, T).unwrap();
        assert!(q.execute("anything", None, T).is_ok());
    }

    #[test]
    fn lab_c2_hung_peer_times_out_with_a_diagnostic() {
        let handler = |v: &Value| -> Vec<Act> {
            if v["execute"] == "qmp_capabilities" {
                ok_reply(v)
            } else {
                vec![Act::Hang]
            }
        };
        let (t, _p) = FakePeer::start(greeting(), handler);
        let mut q = Qmp::connect(t, T).unwrap();
        let e = q.execute("query-status", None, SHORT).unwrap_err();
        assert!(matches!(e, QmpError::Timeout { .. }), "{e}");
        assert!(e.to_string().contains("the reply to `query-status`"));
        // The session is dead afterwards; nothing queues behind it.
        assert!(q.execute("query-status", None, SHORT).is_err());
    }

    #[test]
    fn lab_c2_no_greeting_times_out() {
        let (t, _p) = FakePeer::start(vec![Act::Hang], standard);
        let e = Qmp::connect(t, SHORT).err().unwrap();
        assert!(
            matches!(e, QmpError::Timeout { ref what, .. } if what.contains("greeting")),
            "{e}"
        );
    }

    #[test]
    fn lab_c2_early_exit_is_reported_as_peer_exit() {
        let handler = |v: &Value| -> Vec<Act> {
            if v["execute"] == "qmp_capabilities" {
                ok_reply(v)
            } else {
                vec![Act::Close]
            }
        };
        let (t, _p) = FakePeer::start(greeting(), handler);
        let mut q = Qmp::connect(t, T).unwrap();
        let e = q.execute("query-status", None, T).unwrap_err();
        assert!(matches!(e, QmpError::PeerExited { .. }), "{e}");
    }

    #[test]
    fn lab_c2_exit_before_greeting_and_truncated_json() {
        let (t, _p) = FakePeer::start(vec![Act::Close], standard);
        assert!(matches!(
            Qmp::connect(t, T).err().unwrap(),
            QmpError::PeerExited { .. }
        ));
        let (t, _p) = FakePeer::start(vec![Act::raw("{\"QMP\":{\"ver"), Act::Close], standard);
        let e = Qmp::connect(t, T).err().unwrap();
        assert!(
            matches!(e, QmpError::Protocol(ref m) if m.contains("middle of a message")),
            "{e}"
        );
    }

    #[test]
    fn lab_c2_garbage_and_mismatched_ids_are_protocol_errors() {
        let (t, _p) = FakePeer::start(vec![Act::raw("hello\n")], standard);
        assert!(matches!(
            Qmp::connect(t, T).err().unwrap(),
            QmpError::Protocol(_)
        ));
        let handler = |v: &Value| -> Vec<Act> {
            if v["execute"] == "qmp_capabilities" {
                ok_reply(v)
            } else {
                vec![Act::raw("{\"return\":{},\"id\":\"someone-else\"}\n")]
            }
        };
        let (t, _p) = FakePeer::start(greeting(), handler);
        let mut q = Qmp::connect(t, T).unwrap();
        assert!(
            matches!(q.execute("x", None, T).unwrap_err(), QmpError::Protocol(m) if m.contains("does not match"))
        );
    }

    #[test]
    fn lab_c2_remote_errors_do_not_kill_the_session() {
        let handler = |v: &Value| -> Vec<Act> {
            match v["execute"].as_str() {
                Some("bad") => vec![Act::raw(format!(
                    "{{\"error\":{{\"class\":\"GenericError\",\"desc\":\"nope\"}},\"id\":{}}}\n",
                    v["id"]
                ))],
                _ => standard(v),
            }
        };
        let (t, _p) = FakePeer::start(greeting(), handler);
        let mut q = Qmp::connect(t, T).unwrap();
        assert!(
            matches!(q.execute("bad", None, T).unwrap_err(), QmpError::Remote { desc, .. } if desc == "nope")
        );
        assert_eq!(
            q.execute("query-status", None, T).unwrap()["status"],
            "running"
        );
    }
}
