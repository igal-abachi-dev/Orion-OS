//! RIG-A4: an isolated network fixture.
//!
//! One private loopback listener per case speaks QEMU's `-netdev socket` framing
//! (4-byte big-endian length, then an Ethernet frame). The synthetic peer answers ARP
//! for its own address and drops everything else. It owns no other sockets, so nothing
//! can be forwarded to the host network, and two cases get distinct ports.

use crate::qemu::argv::{NetSpec, validate_argv};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The synthetic peer's address on the private link.
pub const PEER_IP: Ipv4Addr = Ipv4Addr::new(10, 0, 2, 2);
/// The synthetic peer's MAC.
pub const PEER_MAC: [u8; 6] = [0x52, 0x55, 0x00, 0x00, 0x00, 0x02];
/// Largest accepted frame.
pub const MAX_FRAME: usize = 2048;

/// What the peer did with a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Answered it.
    Replied,
    /// Discarded it. Forwarding is always denied.
    Dropped(String),
}

/// A recorded packet summary (never the payload).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// Ethertype.
    pub ethertype: u16,
    /// Source MAC.
    pub src: [u8; 6],
    /// Frame length.
    pub len: usize,
    /// Short description such as `arp who-has 10.0.2.2` or `ipv4 proto 6 -> 8.8.8.8`.
    pub what: String,
    /// Peer action.
    pub action: Action,
}

/// Build the reply for a frame, or the reason it is dropped.
pub fn handle_frame(frame: &[u8]) -> (Summary, Option<Vec<u8>>) {
    let mut s = Summary {
        ethertype: 0,
        src: [0; 6],
        len: frame.len(),
        what: String::new(),
        action: Action::Dropped("runt frame".into()),
    };
    if frame.len() < 14 {
        return (s, None);
    }
    s.src.copy_from_slice(&frame[6..12]);
    s.ethertype = u16::from_be_bytes([frame[12], frame[13]]);
    match s.ethertype {
        0x0806 if frame.len() >= 42 => {
            let op = u16::from_be_bytes([frame[20], frame[21]]);
            let target = Ipv4Addr::new(frame[38], frame[39], frame[40], frame[41]);
            s.what = format!("arp op {op} who-has {target}");
            if op == 1 && target == PEER_IP {
                let mut r = Vec::with_capacity(42);
                r.extend_from_slice(&frame[6..12]);
                r.extend_from_slice(&PEER_MAC);
                r.extend_from_slice(&[0x08, 0x06, 0, 1, 8, 0, 6, 4, 0, 2]);
                r.extend_from_slice(&PEER_MAC);
                r.extend_from_slice(&PEER_IP.octets());
                r.extend_from_slice(&frame[22..28]);
                r.extend_from_slice(&frame[28..32]);
                s.action = Action::Replied;
                return (s, Some(r));
            }
            s.action = Action::Dropped("arp for a non-fixture address".into());
            (s, None)
        }
        0x0800 if frame.len() >= 34 => {
            let dst = Ipv4Addr::new(frame[30], frame[31], frame[32], frame[33]);
            s.what = format!("ipv4 proto {} -> {dst}", frame[23]);
            s.action = Action::Dropped(if dst == PEER_IP {
                "no service on the fixture peer".into()
            } else {
                "forwarding denied: non-fixture destination".into()
            });
            (s, None)
        }
        t => {
            s.what = format!("ethertype {t:#06x}");
            s.action = Action::Dropped("unsupported ethertype".into());
            (s, None)
        }
    }
}

/// A running fixture.
pub struct NetFixture {
    port: u16,
    mac: String,
    log: Arc<Mutex<Vec<Summary>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl NetFixture {
    /// Listen on an ephemeral loopback port.
    pub fn start() -> Result<NetFixture, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (l, st) = (Arc::clone(&log), Arc::clone(&stop));
        let handle = thread::spawn(move || {
            // Exactly one guest connection is served; extra connections are refused.
            let mut served = false;
            while !st.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((conn, peer)) if !served && peer.ip().is_loopback() => {
                        served = true;
                        serve(conn, &l, &st);
                    }
                    Ok(_) => {}
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        let mut mac = [0x52, 0x54, 0x00, 0, 0, 0];
        mac[3..].copy_from_slice(&crate::util::random_bytes(3));
        let mac = mac
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(":");
        Ok(NetFixture {
            port,
            mac,
            log,
            stop,
            handle: Some(handle),
        })
    }

    /// Link description for `LaunchSpec::net`.
    pub fn spec(&self) -> NetSpec {
        NetSpec {
            port: self.port,
            mac: self.mac.clone(),
        }
    }

    /// Packet summaries so far.
    pub fn summaries(&self) -> Vec<Summary> {
        self.log.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Refuse any argument vector whose network setup is not exactly this fixture's link.
    pub fn check_args(&self, args: &[OsString]) -> Result<(), String> {
        validate_argv(args)?;
        let text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let want = format!("socket,id=net0,connect=127.0.0.1:{}", self.port);
        let netdevs: Vec<&String> = text
            .windows(2)
            .filter(|w| w[0] == "-netdev")
            .map(|w| &w[1])
            .collect();
        if netdevs.len() != 1 || *netdevs[0] != want {
            return Err(format!(
                "unexpected NIC arguments {netdevs:?}; this case may only use `{want}`"
            ));
        }
        Ok(())
    }
}

fn serve(mut conn: TcpStream, log: &Arc<Mutex<Vec<Summary>>>, stop: &AtomicBool) {
    let _ = conn.set_nonblocking(false);
    let _ = conn.set_read_timeout(Some(Duration::from_millis(50)));
    let mut pending: Vec<u8> = vec![];
    let mut buf = [0u8; 4096];
    while !stop.load(Ordering::Relaxed) {
        match conn.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => pending.extend_from_slice(&buf[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
        while pending.len() >= 4 {
            let len = u32::from_be_bytes([pending[0], pending[1], pending[2], pending[3]]) as usize;
            if len > MAX_FRAME {
                return; // Oversized frame: drop the link rather than buffer it.
            }
            if pending.len() < 4 + len {
                break;
            }
            let frame: Vec<u8> = pending[4..4 + len].to_vec();
            pending.drain(..4 + len);
            let (summary, reply) = handle_frame(&frame);
            log.lock().unwrap_or_else(|p| p.into_inner()).push(summary);
            if let Some(r) = reply {
                let mut out = (r.len() as u32).to_be_bytes().to_vec();
                out.extend_from_slice(&r);
                if conn.write_all(&out).is_err() {
                    return;
                }
            }
        }
    }
}

impl Drop for NetFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qemu::argv::{Arch, LaunchSpec, build_argv};
    use std::time::Instant;

    fn arp_request(target: Ipv4Addr) -> Vec<u8> {
        let mut f = vec![0xff; 6];
        f.extend_from_slice(&[0x52, 0x54, 0, 1, 2, 3]);
        f.extend_from_slice(&[0x08, 0x06, 0, 1, 8, 0, 6, 4, 0, 1]);
        f.extend_from_slice(&[0x52, 0x54, 0, 1, 2, 3, 10, 0, 2, 15]);
        f.extend_from_slice(&[0; 6]);
        f.extend_from_slice(&target.octets());
        f
    }

    fn ipv4_to(dst: Ipv4Addr) -> Vec<u8> {
        let mut f = vec![0u8; 14 + 20];
        f[12] = 0x08;
        f[23] = 6;
        f[30..34].copy_from_slice(&dst.octets());
        f
    }

    fn send(c: &mut TcpStream, frame: &[u8]) {
        let mut m = (frame.len() as u32).to_be_bytes().to_vec();
        m.extend_from_slice(frame);
        c.write_all(&m).unwrap();
    }

    fn wait_for(f: &NetFixture, n: usize) {
        let end = Instant::now() + Duration::from_secs(3);
        while f.summaries().len() < n && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn rig_a4_peer_answers_arp_and_drops_foreign_destinations() {
        let f = NetFixture::start().unwrap();
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, f.spec().port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        send(&mut c, &arp_request(PEER_IP));
        let mut len = [0u8; 4];
        c.read_exact(&mut len).unwrap();
        let mut reply = vec![0u8; u32::from_be_bytes(len) as usize];
        c.read_exact(&mut reply).unwrap();
        assert_eq!(&reply[6..12], &PEER_MAC);
        assert_eq!(&reply[28..32], &PEER_IP.octets());
        send(&mut c, &ipv4_to(Ipv4Addr::new(8, 8, 8, 8)));
        wait_for(&f, 2);
        let s = f.summaries();
        assert_eq!(s[0].action, Action::Replied);
        assert!(
            matches!(&s[1].action, Action::Dropped(why) if why.contains("forwarding denied")),
            "{s:?}"
        );
        assert_eq!(s[1].what, "ipv4 proto 6 -> 8.8.8.8");
    }

    #[test]
    fn rig_a4_parallel_fixtures_cannot_exchange_packets() {
        let (a, b) = (NetFixture::start().unwrap(), NetFixture::start().unwrap());
        assert_ne!(a.spec().port, b.spec().port);
        assert_ne!(a.spec().mac, b.spec().mac);
        let mut ca = TcpStream::connect((Ipv4Addr::LOCALHOST, a.spec().port)).unwrap();
        send(&mut ca, &arp_request(PEER_IP));
        wait_for(&a, 1);
        thread::sleep(Duration::from_millis(100));
        assert_eq!(a.summaries().len(), 1);
        assert!(b.summaries().is_empty(), "fixture B saw A's traffic");
    }

    #[test]
    fn rig_a4_oversized_and_runt_frames_are_contained() {
        let (s, r) = handle_frame(&[1, 2, 3]);
        assert!(r.is_none() && matches!(s.action, Action::Dropped(_)));
        let f = NetFixture::start().unwrap();
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, f.spec().port)).unwrap();
        c.write_all(&(1_000_000u32).to_be_bytes()).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut b = [0u8; 1];
        assert_eq!(
            c.read(&mut b).unwrap_or(0),
            0,
            "link is closed on an oversized frame"
        );
        assert!(f.summaries().is_empty());
    }

    #[test]
    fn rig_a4_setup_fails_on_unexpected_nic_arguments() {
        let f = NetFixture::start().unwrap();
        let mut spec = LaunchSpec::baseline(
            Arch::X86_64,
            "/c.fd".into(),
            "/v.fd".into(),
            "/s.log".into(),
        );
        spec.net = Some(f.spec());
        f.check_args(&build_argv(&spec)).unwrap();
        // Wrong port, extra user-mode NIC, or no link at all are refused.
        spec.net = Some(NetSpec {
            port: f.spec().port.wrapping_add(1),
            mac: f.spec().mac,
        });
        assert!(f.check_args(&build_argv(&spec)).is_err());
        let mut extra = build_argv(&LaunchSpec {
            net: Some(f.spec()),
            ..LaunchSpec::baseline(
                Arch::X86_64,
                "/c.fd".into(),
                "/v.fd".into(),
                "/s.log".into(),
            )
        });
        extra.push("-nic".into());
        extra.push("user".into());
        assert!(f.check_args(&extra).is_err());
        let none = build_argv(&LaunchSpec::baseline(
            Arch::X86_64,
            "/c.fd".into(),
            "/v.fd".into(),
            "/s.log".into(),
        ));
        assert!(f.check_args(&none).is_err());
    }
}
