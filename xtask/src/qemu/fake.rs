//! In-memory QMP peers for tests (and the hidden `__fake-qemu` process).
//!
//! A scripted peer lets the supervisor and the input helpers be tested against
//! interleaved events, split writes, hangs and early exits without a real VM.

use super::qmp::Transport;
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Write end of an in-memory pipe.
pub struct PipeWriter(Sender<Vec<u8>>);

/// Read end of an in-memory pipe. Reads block until data or end of stream.
pub struct PipeReader {
    rx: Receiver<Vec<u8>>,
    pending: Vec<u8>,
}

/// Create a connected pipe.
pub fn pipe() -> (PipeWriter, PipeReader) {
    let (tx, rx) = mpsc::channel();
    (
        PipeWriter(tx),
        PipeReader {
            rx,
            pending: vec![],
        },
    )
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .send(buf.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "peer closed"))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for PipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pending.is_empty() {
            match self.rx.recv() {
                Ok(v) => self.pending = v,
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.pending.len());
        out[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        Ok(n)
    }
}

/// One scripted action of a fake peer.
pub enum Act {
    /// Write these bytes.
    Raw(Vec<u8>),
    /// Pause.
    Sleep(Duration),
    /// Close the connection.
    Close,
    /// Stop responding until the test ends.
    Hang,
}

impl Act {
    /// Raw text.
    pub fn raw(s: impl Into<String>) -> Act {
        Act::Raw(s.into().into_bytes())
    }
}

/// `{"return":{},"id":…}` acknowledging `cmd`.
pub fn ok_reply(cmd: &Value) -> Vec<Act> {
    vec![Act::raw(format!(
        "{{\"return\":{{}},\"id\":{}}}\n",
        cmd["id"]
    ))]
}

/// Handle for a running fake peer.
pub struct FakePeer {
    received: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
}

fn run_script(acts: Vec<Act>, out: &mut PipeWriter, stop: &AtomicBool) -> bool {
    for a in acts {
        match a {
            Act::Raw(b) => {
                if out.write_all(&b).is_err() {
                    return false;
                }
            }
            Act::Sleep(d) => thread::sleep(d),
            Act::Close => return false,
            Act::Hang => {
                while !stop.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(10));
                }
                return false;
            }
        }
    }
    true
}

impl FakePeer {
    /// Start a peer that sends `greeting`, then answers each command through `handler`.
    pub fn start(
        greeting: Vec<Act>,
        mut handler: impl FnMut(&Value) -> Vec<Act> + Send + 'static,
    ) -> (Transport, FakePeer) {
        let (to_peer, from_sup) = pipe();
        let (to_sup, from_peer) = pipe();
        let received = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (rec, stp) = (Arc::clone(&received), Arc::clone(&stop));
        thread::spawn(move || {
            let mut out = to_sup;
            if !run_script(greeting, &mut out, &stp) {
                return;
            }
            for line in BufReader::new(from_sup).lines() {
                let Ok(line) = line else { return };
                let Ok(cmd) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                rec.lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(cmd.clone());
                if !run_script(handler(&cmd), &mut out, &stp) {
                    return;
                }
            }
        });
        (
            Transport::bare(Box::new(from_peer), Box::new(to_peer)),
            FakePeer { received, stop },
        )
    }

    /// Commands received so far.
    pub fn received(&self) -> Vec<Value> {
        self.received
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

impl Drop for FakePeer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Body of the hidden `xtask __fake-qemu <mode>` process: a stand-in for QEMU's QMP stdio.
///
/// Modes: `ok`, `hang`, `early-exit`, `split`, `garbage`.
pub fn fake_qemu_main(mode: &str) -> i32 {
    let mut out = io::stdout();
    let greeting = "{\"QMP\":{\"version\":{\"qemu\":{\"major\":11}},\"capabilities\":[]}}\n";
    match mode {
        "garbage" => {
            let _ = out.write_all(b"this is not json\n");
            let _ = out.flush();
            thread::sleep(Duration::from_secs(30));
            return 0;
        }
        "early-exit" => {
            let _ = out.write_all(greeting.as_bytes());
            let _ = out.flush();
            eprintln!("fake-qemu: pretend firmware failure");
            return 7;
        }
        _ => {}
    }
    let _ = out.write_all(greeting.as_bytes());
    let _ = out.flush();
    let stdin = io::stdin();
    for line in BufReader::new(stdin.lock()).lines() {
        let Ok(line) = line else { return 1 };
        let Ok(cmd) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if mode == "hang" && cmd["execute"] != "qmp_capabilities" {
            eprintln!("fake-qemu: hanging on {}", cmd["execute"]);
            thread::sleep(Duration::from_secs(60));
            return 0;
        }
        let reply = match cmd["execute"].as_str() {
            Some("query-status") => format!(
                "{{\"return\":{{\"status\":\"running\",\"running\":true}},\"id\":{}}}\n",
                cmd["id"]
            ),
            _ => format!("{{\"return\":{{}},\"id\":{}}}\n", cmd["id"]),
        };
        if mode == "split" {
            for chunk in reply.as_bytes().chunks(3) {
                let _ = out.write_all(chunk);
                let _ = out.flush();
                thread::sleep(Duration::from_millis(5));
            }
        } else {
            let _ = out.write_all(reply.as_bytes());
            let _ = out.flush();
        }
        if cmd["execute"] == "quit" {
            return 0;
        }
    }
    0
}
