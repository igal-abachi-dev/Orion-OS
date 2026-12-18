//! TLS 1.2/1.3 by rustls with pure-Rust cryptography, adapted to our
//! non-blocking sockets. Certificates are checked against Mozilla's roots.
use alloc::{string::String, sync::Arc, vec, vec::Vec};
use core::time::Duration;
use ostd::time;
use rustls::client::UnbufferedClientConnection;
use rustls::pki_types::{ServerName, UnixTime};
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{ConnectionState, EncodeError, EncryptError, InsufficientSizeError, UnbufferedStatus};
use rustls::{ClientConfig, RootCertStore};

#[derive(Debug)]
struct Clock;
impl TimeProvider for Clock {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(Duration::from_secs(time::unix_ns() / time::SEC)))
    }
}

pub fn config() -> Arc<ClientConfig> {
    let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let c = ClientConfig::builder_with_details(Arc::new(rustls_rustcrypto::provider()), Arc::new(Clock))
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(c)
}

pub struct Tls {
    conn: UnbufferedClientConnection,
    incoming: Vec<u8>,
    /// Plain text waiting for the handshake to finish.
    unsent: Vec<u8>,
    pub closed: bool,
}

impl Tls {
    pub fn new(cfg: Arc<ClientConfig>, host: &str, request: Vec<u8>) -> Result<Tls, String> {
        let name = ServerName::try_from(String::from(host)).map_err(|_| "invalid host name")?;
        let conn = UnbufferedClientConnection::new(cfg, name).map_err(|e| alloc::format!("{e}"))?;
        Ok(Tls { conn, incoming: Vec::new(), unsent: request, closed: false })
    }

    /// Feed received bytes; appends bytes to transmit to `wire` and decrypted
    /// data to `plain`.
    pub fn advance(&mut self, data: &[u8], wire: &mut Vec<u8>, plain: &mut Vec<u8>) -> Result<(), String> {
        self.incoming.extend_from_slice(data);
        let text = |e: rustls::Error| alloc::format!("{e}");
        loop {
            let UnbufferedStatus { mut discard, state, .. } = self.conn.process_tls_records(&mut self.incoming);
            let mut more = true;
            match state.map_err(text)? {
                ConnectionState::ReadTraffic(mut t) => {
                    while let Some(r) = t.next_record() {
                        let r = r.map_err(text)?;
                        discard += r.discard;
                        plain.extend_from_slice(r.payload);
                    }
                }
                ConnectionState::EncodeTlsData(mut t) => {
                    let mut b = vec![0; 1024];
                    let n = match t.encode(&mut b) {
                        Err(EncodeError::InsufficientSize(InsufficientSizeError { required_size })) => {
                            b.resize(required_size, 0);
                            t.encode(&mut b)
                        }
                        r => r,
                    };
                    wire.extend_from_slice(&b[..n.map_err(|e| alloc::format!("{e}"))?]);
                }
                ConnectionState::TransmitTlsData(t) => t.done(),
                ConnectionState::WriteTraffic(mut t) if !self.unsent.is_empty() => {
                    let mut b = vec![0; self.unsent.len() + 1024];
                    let n = match t.encrypt(&self.unsent, &mut b) {
                        Err(EncryptError::InsufficientSize(InsufficientSizeError { required_size })) => {
                            b.resize(required_size, 0);
                            t.encrypt(&self.unsent, &mut b)
                        }
                        r => r,
                    };
                    wire.extend_from_slice(&b[..n.map_err(|e| alloc::format!("{e}"))?]);
                    self.unsent.clear();
                }
                ConnectionState::PeerClosed | ConnectionState::Closed => {
                    self.closed = true;
                    more = false;
                }
                // Waiting for the peer, or idle.
                _ => more = false,
            }
            self.incoming.drain(..discard);
            if !more {
                return Ok(());
            }
        }
    }
}
