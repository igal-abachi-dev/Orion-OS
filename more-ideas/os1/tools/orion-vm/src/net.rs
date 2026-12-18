//! User-mode networking: the guest sees a small private network with a router
//! at 10.0.2.2 and a name server at 10.0.2.3; its TCP connections are carried
//! by ordinary sockets of this process. 10.0.2.2 reaches the host itself.
use crate::dev::{Devices, MAC};
use std::collections::{HashMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ROUTER: [u8; 4] = [10, 0, 2, 2];
const DNS: [u8; 4] = [10, 0, 2, 3];
const GUEST: [u8; 4] = [10, 0, 2, 15];
const ROUTER_MAC: [u8; 6] = [0x52, 0x55, 10, 0, 2, 2];
const MSS: usize = 1460;

type Key = (u16, [u8; 4], u16);

struct Conn {
    s: TcpStream,
    /// Next sequence number to send, oldest unacknowledged, next expected.
    snd: u32,
    una: u32,
    rcv: u32,
    win: u32,
    to_host: VecDeque<u8>,
    eof: bool,
    fin_sent: bool,
    guest_fin: bool,
}

enum Back {
    Frame(Vec<u8>),
    Connected(Key, u32, Option<TcpStream>),
}

fn sum(data: &[&[u8]]) -> u16 {
    let mut s = 0u32;
    for d in data {
        for c in d.chunks(2) {
            s += u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]) as u32;
        }
    }
    while s >> 16 != 0 {
        s = (s & 0xFFFF) + (s >> 16);
    }
    !(s as u16)
}

fn ip(src: [u8; 4], proto: u8, payload: &[u8]) -> Vec<u8> {
    let mut h = vec![0x45, 0];
    h.extend((20 + payload.len() as u16).to_be_bytes());
    h.extend([0, 0, 0x40, 0, 64, proto, 0, 0]);
    h.extend(src);
    h.extend(GUEST);
    let c = sum(&[&h]);
    h[10..12].copy_from_slice(&c.to_be_bytes());
    let mut f = MAC.to_vec();
    f.extend(ROUTER_MAC);
    f.extend([8, 0]);
    f.extend(h);
    f.extend(payload);
    f
}
fn pseudo(src: [u8; 4], proto: u8, len: usize) -> Vec<u8> {
    [&src[..], &GUEST, &[0, proto], &(len as u16).to_be_bytes()].concat()
}
fn udp(src: [u8; 4], sport: u16, dport: u16, data: &[u8]) -> Vec<u8> {
    let mut u = [sport.to_be_bytes(), dport.to_be_bytes(), (8 + data.len() as u16).to_be_bytes(), [0, 0]].concat();
    u.extend(data);
    let c = sum(&[&pseudo(src, 17, u.len()), &u]);
    u[6..8].copy_from_slice(&c.to_be_bytes());
    ip(src, 17, &u)
}
fn tcp(k: &Key, seq: u32, ack: u32, flags: u8, win: u16, data: &[u8]) -> Vec<u8> {
    let mut t = [k.2.to_be_bytes(), k.0.to_be_bytes()].concat();
    t.extend(seq.to_be_bytes());
    t.extend(ack.to_be_bytes());
    let syn = flags & 2 != 0;
    t.extend([if syn { 0x60 } else { 0x50 }, flags]);
    t.extend(win.to_be_bytes());
    t.extend([0; 4]);
    if syn {
        t.extend([2, 4]);
        t.extend((MSS as u16).to_be_bytes());
    }
    t.extend(data);
    let c = sum(&[&pseudo(k.1, 6, t.len()), &t]);
    t[16..18].copy_from_slice(&c.to_be_bytes());
    ip(k.1, 6, &t)
}

fn dhcp(q: &[u8]) -> Option<Vec<u8>> {
    let kind = q.get(240..)?.windows(3).find(|w| w[0] == 53 && w[1] == 1)?[2];
    let answer = match kind {
        1 => 2,
        3 => 5,
        _ => return None,
    };
    let mut r = q[..240].to_vec();
    r[0] = 2;
    r[16..20].copy_from_slice(&GUEST);
    r[20..24].copy_from_slice(&ROUTER);
    r.extend([53, 1, answer, 54, 4]);
    r.extend(ROUTER);
    r.extend([51, 4, 0, 1, 0x51, 0x80, 1, 4, 255, 255, 255, 0, 3, 4]);
    r.extend(ROUTER);
    r.extend([6, 4]);
    r.extend(DNS);
    r.push(255);
    Some(udp(ROUTER, 67, 68, &r))
}

fn dns(q: Vec<u8>, port: u16, tx: Sender<Back>) {
    std::thread::spawn(move || {
        let (mut name, mut i) = (String::new(), 12);
        while let Some(&l) = q.get(i).filter(|l| **l != 0) {
            let Some(part) = q.get(i + 1..i + 1 + l as usize) else { return };
            name.push_str(if name.is_empty() { "" } else { "." });
            name.push_str(&String::from_utf8_lossy(part));
            i += 1 + l as usize;
        }
        let Some(question) = q.get(12..i + 5) else { return };
        let is_a = question[question.len() - 4..] == [0, 1, 0, 1];
        let addrs: Vec<Ipv4Addr> = if is_a {
            (name.as_str(), 0).to_socket_addrs().map(|a| a.filter_map(|a| if let SocketAddr::V4(v) = a { Some(*v.ip()) } else { None }).collect()).unwrap_or_default()
        } else {
            vec![]
        };
        let mut r = q[..2].to_vec();
        r.extend([0x81, if is_a && addrs.is_empty() { 0x83 } else { 0x80 }, 0, 1, 0, addrs.len().min(4) as u8, 0, 0, 0, 0]);
        r.extend(question);
        for a in addrs.iter().take(4) {
            r.extend([0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
            r.extend(a.octets());
        }
        let _ = tx.send(Back::Frame(udp(DNS, 53, port, &r)));
    });
}

pub fn run(from_guest: Receiver<Vec<u8>>, dev: Arc<Mutex<Devices>>) {
    let (tx, back) = mpsc::channel::<Back>();
    let mut conns: HashMap<Key, Conn> = HashMap::new();
    let mut queue: VecDeque<Vec<u8>> = VecDeque::new();
    loop {
        match from_guest.recv_timeout(Duration::from_millis(1)) {
            Ok(f) => {
                guest_frame(&f, &mut conns, &mut queue, &tx);
                while let Ok(f) = from_guest.try_recv() {
                    guest_frame(&f, &mut conns, &mut queue, &tx);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(_) => {}
        }
        while let Ok(b) = back.try_recv() {
            match b {
                Back::Frame(f) => queue.push_back(f),
                Back::Connected(k, seq, None) => queue.push_back(tcp(&k, 0, seq, 0x14, 0, &[])),
                Back::Connected(k, seq, Some(s)) => {
                    let iss = 0x1000;
                    queue.push_back(tcp(&k, iss, seq, 0x12, 65535, &[]));
                    let c = Conn { s, snd: iss + 1, una: iss, rcv: seq, win: 0, to_host: VecDeque::new(), eof: false, fin_sent: false, guest_fin: false };
                    conns.insert(k, c);
                }
            }
        }
        conns.retain(|k, c| pump(k, c, &mut queue));
        let mut d = dev.lock().unwrap();
        while let Some(f) = queue.front() {
            if !d.net_rx(f) {
                break; // ring full: try again shortly, nothing is dropped
            }
            queue.pop_front();
        }
    }
}

/// Move data in both directions; false when the connection is finished.
fn pump(k: &Key, c: &mut Conn, out: &mut VecDeque<Vec<u8>>) -> bool {
    while !c.to_host.is_empty() {
        let (a, _) = c.to_host.as_slices();
        match c.s.write(a) {
            Ok(n) => drop(c.to_host.drain(..n)),
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(_) => {
                out.push_back(tcp(k, c.snd, c.rcv, 0x14, 0, &[]));
                return false;
            }
        }
    }
    if c.guest_fin && c.to_host.is_empty() {
        let _ = c.s.shutdown(Shutdown::Write);
    }
    while !c.eof && out.len() < 64 {
        let room = (c.win as usize).saturating_sub(c.snd.wrapping_sub(c.una) as usize).min(MSS);
        if room == 0 {
            break;
        }
        let mut b = [0; MSS];
        match c.s.read(&mut b[..room]) {
            Ok(0) => c.eof = true,
            Ok(n) => {
                out.push_back(tcp(k, c.snd, c.rcv, 0x18, 65535, &b[..n]));
                c.snd = c.snd.wrapping_add(n as u32);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(_) => c.eof = true,
        }
    }
    if c.eof && !c.fin_sent {
        out.push_back(tcp(k, c.snd, c.rcv, 0x11, 65535, &[]));
        c.snd = c.snd.wrapping_add(1);
        c.fin_sent = true;
    }
    !(c.fin_sent && c.guest_fin && c.una == c.snd)
}

fn guest_frame(f: &[u8], conns: &mut HashMap<Key, Conn>, out: &mut VecDeque<Vec<u8>>, tx: &Sender<Back>) {
    if f.len() < 34 {
        return;
    }
    if f[12..14] == [8, 6] && f[20..22] == [0, 1] && f.len() >= 42 && f[38..41] == [10, 0, 2] && f[38..42] != GUEST {
        let mut r = [&MAC[..], &ROUTER_MAC, &[8, 6, 0, 1, 8, 0, 6, 4, 0, 2], &ROUTER_MAC, &f[38..42], &MAC, &f[28..32]].concat();
        r.resize(60, 0);
        return out.push_back(r);
    }
    if f[12..14] != [8, 0] {
        return;
    }
    let p = &f[14..];
    let (hl, total) = ((p[0] & 15) as usize * 4, u16::from_be_bytes([p[2], p[3]]) as usize);
    let Some(b) = p.get(hl..total) else { return };
    let dst: [u8; 4] = p[16..20].try_into().unwrap();
    let port = |o: usize| u16::from_be_bytes([b[o], b[o + 1]]);
    match p[9] {
        1 if b.len() >= 8 && b[0] == 8 => {
            let mut r = b.to_vec();
            r[0] = 0;
            r[2..4].fill(0);
            let c = sum(&[&r]);
            r[2..4].copy_from_slice(&c.to_be_bytes());
            out.push_back(ip(dst, 1, &r));
        }
        17 if b.len() >= 8 => match port(2) {
            67 => out.extend(dhcp(&b[8..])),
            53 => dns(b[8..].to_vec(), port(0), tx.clone()),
            _ => {}
        },
        6 if b.len() >= 20 => {
            let k = (port(0), dst, port(2));
            let d = |o: usize| u32::from_be_bytes(b[o..o + 4].try_into().unwrap());
            let (seq, ack, flags, win) = (d(4), d(8), b[13], port(14) as u32);
            let data = &b[((b[12] >> 4) as usize * 4).min(b.len())..];
            if flags & 2 != 0 {
                conns.remove(&k);
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let host = if dst == ROUTER { Ipv4Addr::LOCALHOST } else { dst.into() };
                    let s = TcpStream::connect_timeout(&SocketAddr::from((host, k.2)), Duration::from_secs(10)).ok();
                    let s = s.filter(|s| s.set_nonblocking(true).is_ok() && s.set_nodelay(true).is_ok());
                    let _ = tx.send(Back::Connected(k, seq.wrapping_add(1), s));
                });
                return;
            }
            let Some(c) = conns.get_mut(&k) else {
                if flags & 4 == 0 {
                    out.push_back(tcp(&k, ack, seq.wrapping_add(data.len() as u32), 0x14, 0, &[]));
                }
                return;
            };
            if flags & 4 != 0 {
                conns.remove(&k);
                return;
            }
            if flags & 16 != 0 {
                (c.una, c.win) = (ack, win);
            }
            let skip = c.rcv.wrapping_sub(seq) as usize;
            let mut answer = false;
            if skip < data.len() {
                c.to_host.extend(&data[skip..]);
                c.rcv = c.rcv.wrapping_add((data.len() - skip) as u32);
                answer = true;
            } else if !data.is_empty() {
                answer = true;
            }
            if flags & 1 != 0 && !c.guest_fin {
                c.rcv = c.rcv.wrapping_add(1);
                c.guest_fin = true;
                answer = true;
            }
            if answer {
                out.push_back(tcp(&k, c.snd, c.rcv, 0x10, 65535, &[]));
            }
        }
        _ => {}
    }
}
