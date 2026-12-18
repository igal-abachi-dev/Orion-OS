//! The network stack: one process with no hardware access at all. It talks to
//! the NIC driver through a pair of packet rings and gives clients TCP
//! connections by host name, subject to each capability's allow-list.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};
use ostd::{Client, Error, Event, Mapping, Mem, Notif, Reply, Request, Result, Server, println, time};
use proto::net::{CHUNK, Req, Status};
use proto::nic::{self, RX, SLOT, TX};
use proto::reg::{Registry, class_of};
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{dhcpv4, dns, tcp};
use smoltcp::time::{Duration, Instant};
use smoltcp::wire::{DnsQueryType, EthernetAddress, HardwareAddress, IpAddress, IpCidr, Ipv4Address};

ostd::entry!(main);

const CLASS_FULL: u16 = 1;
const TCP_RX: usize = 128 * 1024;
const TCP_TX: usize = 64 * 1024;

// ----- packet rings as a smoltcp device -------------------------------------------

struct Card {
    ring: Mapping,
    _mem: Mem,
    kick: Notif,
    kick_bits: u64,
    _client: Client,
    sent: bool,
    rx_bytes: u64,
    tx_bytes: u64,
}
struct Rx([u8; SLOT], usize);
struct Tx<'a>(&'a mut Card);

impl RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0[..self.1])
    }
}
impl TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut b = [0; SLOT];
        let r = f(&mut b[..len]);
        TX.push(&self.0.ring, &b[..len]);
        self.0.sent = true;
        self.0.tx_bytes += len as u64;
        r
    }
}
impl Device for Card {
    type RxToken<'a> = Rx;
    type TxToken<'a> = Tx<'a>;
    fn receive(&mut self, _: Instant) -> Option<(Rx, Tx<'_>)> {
        if TX.is_full(&self.ring) {
            return None;
        }
        let mut b = [0; SLOT];
        let n = RX.pop(&self.ring, &mut b)?;
        self.rx_bytes += n as u64;
        Some((Rx(b, n), Tx(self)))
    }
    fn transmit(&mut self, _: Instant) -> Option<Tx<'_>> {
        (!TX.is_full(&self.ring)).then_some(Tx(self))
    }
    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = 1514;
        c
    }
}

// ----- clients ------------------------------------------------------------------------

struct Conn {
    socket: SocketHandle,
    wake: Option<Notif>,
    /// What the client was last told about; a change triggers a wake-up.
    seen: (usize, bool, bool),
    starved: bool,
}

/// Work that is waiting for the network.
enum Job {
    Resolve { q: dns::QueryHandle, reply: Reply },
    Lookup { q: dns::QueryHandle, port: u16, reply: Reply, wake: Option<Notif> },
    Connect { socket: SocketHandle, reply: Reply, wake: Option<Notif> },
}

struct Netd {
    srv: Server,
    card: Card,
    iface: Interface,
    sockets: SocketSet<'static>,
    dhcp: SocketHandle,
    dns: SocketHandle,
    mac: [u8; 6],
    status: Status,
    policies: BTreeMap<u64, Vec<String>>,
    conns: BTreeMap<u64, Conn>,
    closing: Vec<SocketHandle>,
    jobs: Vec<Job>,
    next: u64,
}

fn now() -> Instant {
    Instant::from_micros((time::now() / 1000) as i64)
}

fn main() {
    let reg = Registry::get();
    let _ = reg.open("devices");
    let srv = Server::new().expect("endpoint");
    reg.publish("net", CLASS_FULL, srv.client(0).expect("client")).expect("publish");
    let have = reg.list("nic").is_ok_and(|l| !l.is_empty());
    match have.then(|| attach(&reg, &srv)) {
        Some(Ok((card, mac))) => Netd::new(srv, card, mac).run(),
        other => {
            println!("no network card{}", if other.is_some() { " that works" } else { "" });
            offline(srv)
        }
    }
}

/// Keep answering, so that clients get an error instead of hanging.
fn offline(mut srv: Server) -> ! {
    loop {
        if let Event::Request(r) = srv.next(time::FOREVER) {
            match r.decode::<Req>() {
                Ok(Req::Status) => r.reply.ok(&Status::default()),
                _ => r.reply.err(Error::NotFound),
            }
        }
    }
}

fn attach(reg: &Registry, srv: &Server) -> Result<(Card, [u8; 6])> {
    let c = reg.open("nic")?;
    let info: nic::Info = c.call(&nic::Req::Info)?;
    let mem = Mem::new(nic::MEM_SIZE as u64)?;
    let ring = mem.map()?;
    let (kick_bits, mut h) = c.call_with(&nic::Req::Attach, vec![mem.0.dup()?, srv.notif.sender()?])?;
    let kick = Notif(h.pop().ok_or(Error::Protocol)?);
    Ok((Card { ring, _mem: mem, kick, kick_bits, _client: c, sent: false, rx_bytes: 0, tx_bytes: 0 }, info.mac))
}

impl Netd {
    fn new(srv: Server, mut card: Card, mac: [u8; 6]) -> Netd {
        let mut cfg = Config::new(HardwareAddress::Ethernet(EthernetAddress(mac)));
        let mut seed = [0; 8];
        ostd::random(&mut seed);
        cfg.random_seed = u64::from_le_bytes(seed);
        let iface = Interface::new(cfg, &mut card, now());
        let mut sockets = SocketSet::new(Vec::new());
        let dhcp = sockets.add(dhcpv4::Socket::new());
        let dns = sockets.add(dns::Socket::new(&[], Vec::new()));
        Netd {
            srv,
            card,
            iface,
            sockets,
            dhcp,
            dns,
            mac,
            status: Status::default(),
            policies: BTreeMap::new(),
            conns: BTreeMap::new(),
            closing: Vec::new(),
            jobs: Vec::new(),
            next: 1,
        }
    }

    fn run(&mut self) -> ! {
        loop {
            self.iface.poll(now(), &mut self.card, &mut self.sockets);
            self.configure();
            self.advance();
            // Finishing a job may have queued new packets.
            self.iface.poll(now(), &mut self.card, &mut self.sockets);
            self.wake_clients();
            if core::mem::take(&mut self.card.sent) {
                self.card.kick.signal(self.card.kick_bits);
            }
            let wait = self.iface.poll_delay(now(), &self.sockets);
            let deadline = wait.map_or(time::FOREVER, |d| time::after(d.total_micros().max(200) * 1000));
            match self.srv.next(deadline) {
                Event::Request(r) => self.request(r),
                Event::Closed(b) => {
                    self.policies.remove(&b);
                    if let Some(c) = self.conns.remove(&b) {
                        self.sockets.get_mut::<tcp::Socket>(c.socket).close();
                        self.closing.push(c.socket);
                    }
                }
                _ => {}
            }
        }
    }

    fn configure(&mut self) {
        let Some(ev) = self.sockets.get_mut::<dhcpv4::Socket>(self.dhcp).poll() else { return };
        match ev {
            dhcpv4::Event::Configured(c) => {
                let addr = c.address;
                let servers: Vec<IpAddress> = c.dns_servers.iter().map(|a| IpAddress::Ipv4(*a)).collect();
                self.status.addr = Some(addr.address().octets());
                self.status.gateway = c.router.map(|r| r.octets());
                self.status.dns = c.dns_servers.first().map(|d| d.octets());
                if let Some(r) = c.router {
                    let _ = self.iface.routes_mut().add_default_ipv4_route(r);
                }
                self.iface.update_ip_addrs(|a| {
                    a.clear();
                    let _ = a.push(IpCidr::Ipv4(addr));
                });
                self.sockets.get_mut::<dns::Socket>(self.dns).update_servers(&servers);
                println!("address {addr}");
            }
            dhcpv4::Event::Deconfigured => {
                (self.status.addr, self.status.gateway, self.status.dns) = (None, None, None);
                self.iface.update_ip_addrs(|a| a.clear());
                self.iface.routes_mut().remove_default_ipv4_route();
            }
        }
    }

    fn allowed(&self, badge: u64, host: &str, port: u16) -> bool {
        if class_of(badge) == CLASS_FULL {
            return true;
        }
        let want = format!("{}:{port}", host.to_ascii_lowercase());
        self.policies.get(&badge).is_some_and(|l| {
            l.iter().any(|p| match p.strip_prefix('*') {
                Some(end) => want.ends_with(end),
                None => *p == want,
            })
        })
    }

    fn query(&mut self, host: &str) -> Result<dns::QueryHandle> {
        if self.status.dns.is_none() {
            return Err(Error::NotFound);
        }
        let d = self.sockets.get_mut::<dns::Socket>(self.dns);
        d.start_query(self.iface.context(), host, DnsQueryType::A).map_err(|_| Error::BadArg)
    }

    fn connect(&mut self, ip: Ipv4Address, port: u16) -> Result<SocketHandle> {
        let buf = |n| tcp::SocketBuffer::new(vec![0; n]);
        let mut s = tcp::Socket::new(buf(TCP_RX), buf(TCP_TX));
        s.set_timeout(Some(Duration::from_secs(60)));
        s.set_keep_alive(Some(Duration::from_secs(20)));
        s.set_nagle_enabled(false);
        let mut r = [0; 2];
        ostd::random(&mut r);
        let local = 49152 + u16::from_le_bytes(r) % 16000;
        s.connect(self.iface.context(), (IpAddress::Ipv4(ip), port), local).map_err(|_| Error::NotFound)?;
        Ok(self.sockets.add(s))
    }

    fn request(&mut self, mut r: Request) {
        let Ok(q) = r.decode::<Req>() else { return r.reply.err(Error::Protocol) };
        let badge = r.badge;
        match q {
            Req::Status => {
                let s = Status { present: true, mac: self.mac, rx_bytes: self.card.rx_bytes, tx_bytes: self.card.tx_bytes, ..self.status.clone() };
                r.reply.ok(&s)
            }
            Req::Connect { host, port } => {
                if !self.allowed(badge, &host, port) {
                    println!("denied: connection to {host}:{port}");
                    return r.reply.err(Error::Denied);
                }
                let wake = r.take_notif().ok();
                if let Some(ip) = literal(&host) {
                    return match self.connect(ip, port) {
                        Ok(socket) => self.jobs.push(Job::Connect { socket, reply: r.reply, wake }),
                        Err(e) => r.reply.err(e),
                    };
                }
                match self.query(&host) {
                    Ok(q) => self.jobs.push(Job::Lookup { q, port, reply: r.reply, wake }),
                    Err(e) => r.reply.err(e),
                }
            }
            Req::Resolve { host } => {
                // Looking a name up already tells the outside world something.
                if class_of(badge) != CLASS_FULL {
                    return r.reply.err(Error::Denied);
                }
                match literal(&host) {
                    Some(ip) => r.reply.ok(&ip.octets()),
                    None => match self.query(&host) {
                        Ok(q) => self.jobs.push(Job::Resolve { q, reply: r.reply }),
                        Err(e) => r.reply.err(e),
                    },
                }
            }
            Req::Derive { allow } => {
                let fits = |p: &String| {
                    let host = p.rsplit_once(':');
                    class_of(badge) == CLASS_FULL
                        || host.is_some_and(|(h, n)| n.parse().is_ok_and(|n| self.allowed(badge, h, n)))
                };
                if !allow.iter().all(fits) {
                    return r.reply.err(Error::Denied);
                }
                self.next += 1;
                match self.srv.client(self.next) {
                    Ok(h) => {
                        self.policies.insert(self.next, allow.iter().map(|a| a.to_ascii_lowercase()).collect());
                        r.reply.ok_with(&(), vec![h])
                    }
                    Err(e) => r.reply.err(e),
                }
            }
            Req::Send { data } => {
                let Some(c) = self.conns.get_mut(&badge) else { return r.reply.err(Error::BadHandle) };
                let s = self.sockets.get_mut::<tcp::Socket>(c.socket);
                let n = s.send_slice(&data);
                c.starved = n.as_ref().is_ok_and(|n| *n < data.len());
                r.reply.result(n.map(|n| n as u32).map_err(|_| Error::PeerClosed))
            }
            Req::Recv => {
                let Some(c) = self.conns.get_mut(&badge) else { return r.reply.err(Error::BadHandle) };
                let s = self.sockets.get_mut::<tcp::Socket>(c.socket);
                let mut b = vec![0; s.recv_queue().min(CHUNK)];
                match s.recv_slice(&mut b) {
                    Ok(n) => {
                        b.truncate(n);
                        c.seen.0 = s.recv_queue();
                        r.reply.ok(&b)
                    }
                    Err(_) if s.may_recv() || s.state() == tcp::State::SynSent => r.reply.ok(&Vec::<u8>::new()),
                    Err(_) => r.reply.err(Error::PeerClosed),
                }
            }
        }
    }

    /// Finish lookups and connection attempts whose outcome is known.
    fn advance(&mut self) {
        for job in core::mem::take(&mut self.jobs) {
            match job {
                Job::Resolve { q, reply } => match self.answer(q) {
                    None => self.jobs.push(Job::Resolve { q, reply }),
                    Some(r) => reply.result(r.map(|ip| ip.octets())),
                },
                Job::Lookup { q, port, reply, wake } => match self.answer(q) {
                    None => self.jobs.push(Job::Lookup { q, port, reply, wake }),
                    Some(r) => match r.and_then(|ip| self.connect(ip, port)) {
                        Ok(socket) => self.jobs.push(Job::Connect { socket, reply, wake }),
                        Err(e) => reply.err(e),
                    },
                },
                Job::Connect { socket, reply, wake } => {
                    match self.sockets.get_mut::<tcp::Socket>(socket).state() {
                        tcp::State::SynSent | tcp::State::SynReceived => {
                            self.jobs.push(Job::Connect { socket, reply, wake })
                        }
                        tcp::State::Closed => {
                            self.sockets.remove(socket);
                            reply.err(Error::PeerClosed)
                        }
                        _ => {
                            self.next += 1;
                            match self.srv.client(self.next) {
                                Ok(h) => {
                                    let c = Conn { socket, wake, seen: (0, true, true), starved: false };
                                    self.conns.insert(self.next, c);
                                    reply.ok_with(&(), vec![h])
                                }
                                Err(e) => reply.err(e),
                            }
                        }
                    }
                }
            }
        }
        let sockets = &mut self.sockets;
        self.closing.retain(|&h| {
            let done = matches!(sockets.get_mut::<tcp::Socket>(h).state(), tcp::State::Closed | tcp::State::TimeWait);
            if done {
                sockets.remove(h);
            }
            !done
        });
    }

    fn answer(&mut self, q: dns::QueryHandle) -> Option<Result<Ipv4Address>> {
        match self.sockets.get_mut::<dns::Socket>(self.dns).get_query_result(q) {
            Err(dns::GetQueryResultError::Pending) => None,
            Ok(a) => Some(a.iter().map(|IpAddress::Ipv4(a)| *a).next().ok_or(Error::NotFound)),
            Err(_) => Some(Err(Error::NotFound)),
        }
    }

    fn wake_clients(&mut self) {
        for c in self.conns.values_mut() {
            let s = self.sockets.get_mut::<tcp::Socket>(c.socket);
            let state = (s.recv_queue(), s.may_recv(), s.may_send());
            let room = c.starved && s.send_queue() < TCP_TX / 2;
            if state.0 > c.seen.0 || (state.1, state.2) != (c.seen.1, c.seen.2) || room {
                c.starved &= !room;
                c.seen = state;
                if let Some(w) = &c.wake {
                    w.signal(2);
                }
            }
        }
    }
}

fn literal(host: &str) -> Option<Ipv4Address> {
    host.parse().ok()
}
