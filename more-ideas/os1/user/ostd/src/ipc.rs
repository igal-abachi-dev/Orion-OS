//! Typed request/reply messaging. Messages are `postcard`-encoded; a reply is
//! one status byte followed by the encoded value. Capabilities travel beside
//! the bytes, and moving a [`Handle`] into a message really moves it.
use crate::sys::call;
use crate::{Handle, Mem, Notif, time};
use abi::{Error, IpcBuf, MAX_MSG, MAX_MSG_HANDLES, Result, event, nr, rights};
use alloc::{vec, vec::Vec};
use core::cell::RefCell;
use serde::{Serialize, de::DeserializeOwned};

fn attach(buf: &mut IpcBuf, handles: Vec<Handle>) -> Result<()> {
    if handles.len() > MAX_MSG_HANDLES {
        return Err(Error::TooBig);
    }
    buf.tx_n = handles.len() as u32;
    for (slot, h) in buf.tx_h.iter_mut().zip(handles) {
        *slot = h.into_raw(); // consumed by the kernel even if the call fails
    }
    Ok(())
}
fn detach(buf: &IpcBuf) -> Vec<Handle> {
    buf.rx_h[..(buf.rx_n as usize).min(MAX_MSG_HANDLES)].iter().map(|&h| Handle::from_raw(h)).collect()
}

/// The sending side of an endpoint: a capability to ask a server for things.
pub struct Client {
    h: Handle,
    rx: RefCell<Vec<u8>>,
}

impl Client {
    pub fn new(h: Handle) -> Client {
        Client { h, rx: RefCell::new(Vec::new()) }
    }
    pub fn handle(&self) -> &Handle {
        &self.h
    }
    /// Another client with the same identity at the server.
    pub fn dup(&self) -> Result<Client> {
        self.h.dup().map(Client::new)
    }

    pub fn call_until<Q: Serialize, R: DeserializeOwned>(
        &self,
        q: &Q,
        handles: Vec<Handle>,
        deadline: u64,
    ) -> Result<(R, Vec<Handle>)> {
        let tx = postcard::to_allocvec(q).map_err(|_| Error::Protocol)?;
        let mut rx = self.rx.borrow_mut();
        rx.resize(MAX_MSG, 0);
        let mut b = IpcBuf {
            tx_ptr: tx.as_ptr() as u64,
            tx_len: tx.len() as u32,
            rx_ptr: rx.as_mut_ptr() as u64,
            rx_cap: MAX_MSG as u32,
            ..Default::default()
        };
        attach(&mut b, handles)?;
        call(nr::CALL, [self.h.raw() as u64, &raw mut b as u64, deadline, 0, 0, 0])?;
        let got = detach(&b);
        match rx.get(..b.rx_len as usize) {
            Some([0, body @ ..]) => Ok((postcard::from_bytes(body).map_err(|_| Error::Protocol)?, got)),
            Some([e, ..]) => Err(Error::from_raw(-(*e as i64))),
            _ => Err(Error::Protocol),
        }
    }
    pub fn call_with<Q: Serialize, R: DeserializeOwned>(&self, q: &Q, h: Vec<Handle>) -> Result<(R, Vec<Handle>)> {
        self.call_until(q, h, time::FOREVER)
    }
    pub fn call<Q: Serialize, R: DeserializeOwned>(&self, q: &Q) -> Result<R> {
        self.call_with(q, Vec::new()).map(|r| r.0)
    }
}

/// A one-shot right to answer. Dropping it unanswered wakes the caller with
/// `PeerClosed`; keeping it lets a server finish the request later.
pub struct Reply(Option<Handle>);
impl Reply {
    fn send(&mut self, data: &[u8], handles: Vec<Handle>) {
        let Some(h) = self.0.take() else { return };
        let mut b = IpcBuf { tx_ptr: data.as_ptr() as u64, tx_len: data.len() as u32, ..Default::default() };
        if attach(&mut b, handles).is_ok() {
            let _ = call(nr::REPLY, [h.into_raw() as u64, &raw mut b as u64, 0, 0, 0, 0]);
        }
    }
    pub fn ok_with<R: Serialize>(mut self, r: &R, handles: Vec<Handle>) {
        match postcard::to_extend(r, vec![0u8]) {
            Ok(v) if v.len() <= MAX_MSG => self.send(&v, handles),
            _ => self.send(&[Error::TooBig as u8], Vec::new()),
        }
    }
    pub fn ok<R: Serialize>(self, r: &R) {
        self.ok_with(r, Vec::new())
    }
    pub fn err(mut self, e: Error) {
        self.send(&[e as u8], Vec::new())
    }
    pub fn result<R: Serialize>(self, r: Result<R>) {
        match r {
            Ok(v) => self.ok(&v),
            Err(e) => self.err(e),
        }
    }
}

pub struct Request {
    /// Identifies the client capability that was used; unforgeable.
    pub badge: u64,
    pub data: Vec<u8>,
    pub handles: Vec<Handle>,
    pub reply: Reply,
}
impl Request {
    pub fn decode<Q: DeserializeOwned>(&self) -> Result<Q> {
        postcard::from_bytes(&self.data).map_err(|_| Error::Protocol)
    }
    pub fn take_handle(&mut self) -> Result<Handle> {
        if self.handles.is_empty() { Err(Error::BadArg) } else { Ok(self.handles.remove(0)) }
    }
    pub fn take_mem(&mut self) -> Result<Mem> {
        self.take_handle().map(Mem)
    }
    pub fn take_notif(&mut self) -> Result<Notif> {
        self.take_handle().map(Notif)
    }
}

pub enum Event {
    Request(Request),
    /// Bits from the server's own notification (interrupts, peers, timers).
    Notify(u64),
    /// The client with this badge dropped its last capability.
    Closed(u64),
    Timeout,
}

/// The receiving side of an endpoint, with a bound notification so one thread
/// can serve clients and react to hardware or other servers.
pub struct Server {
    ep: Handle,
    pub notif: Notif,
    rx: Vec<u8>,
}

impl Server {
    pub fn new() -> Result<Server> {
        let ep = call(nr::EP_CREATE, [0; 6]).map(|h| Handle::from_raw(h as u32))?;
        Ok(Server { ep, notif: Notif::new()?, rx: vec![0; MAX_MSG] })
    }
    /// Capability for a client. Badge 0 makes one that can still be badged,
    /// which is what the registry expects from a published service.
    pub fn client(&self, badge: u64) -> Result<Handle> {
        self.ep.mint(rights::SEND | rights::DUP | rights::GRANT, badge)
    }
    pub fn next(&mut self, deadline: u64) -> Event {
        let mut b =
            IpcBuf { rx_ptr: self.rx.as_mut_ptr() as u64, rx_cap: self.rx.len() as u32, ..Default::default() };
        let a = [self.ep.raw() as u64, self.notif.0.raw() as u64, &raw mut b as u64, deadline, 0, 0];
        match call(nr::RECV, a) {
            Err(Error::TimedOut) => Event::Timeout,
            Err(e) => panic!("receive failed: {e:?}"),
            Ok(_) => match b.kind {
                event::NOTIFY => Event::Notify(b.bits),
                event::CLOSED => Event::Closed(b.badge),
                _ => Event::Request(Request {
                    badge: b.badge,
                    data: self.rx[..b.rx_len as usize].to_vec(),
                    handles: detach(&b),
                    reply: Reply(Some(Handle::from_raw(b.reply))),
                }),
            },
        }
    }
}
