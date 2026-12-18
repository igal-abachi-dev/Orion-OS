//! HTTP/1.1 and server-sent events, as far as one streaming POST needs them.
use alloc::{format, string::String, vec::Vec};

/// Where a provider lives. `http://` is accepted for local test servers.
#[derive(Clone, Debug)]
pub struct Base {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}
impl Base {
    pub fn parse(url: &str) -> Option<Base> {
        let (tls, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
            (Some(r), _) => (true, r),
            (_, Some(r)) => (false, r),
            _ => return None,
        };
        let (auth, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p.trim_end_matches('/')));
        let (host, port) = match auth.rsplit_once(':') {
            Some((h, p)) => (h, p.parse().ok()?),
            None => (auth, if tls { 443 } else { 80 }),
        };
        let path = if path.is_empty() { String::new() } else { format!("/{path}") };
        (!host.is_empty()).then(|| Base { tls, host: host.into(), port, path })
    }
    pub fn rule(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

pub fn post(base: &Base, path: &str, headers: &[(&str, &str)], body: &str) -> Vec<u8> {
    let mut h = format!(
        "POST {}{path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: orion-os/{}\r\nContent-Type: application/json\r\nAccept: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
        base.path,
        base.host,
        env!("CARGO_PKG_VERSION"),
        body.len()
    );
    for (k, v) in headers {
        h += &format!("{k}: {v}\r\n");
    }
    h += "\r\n";
    let mut v = h.into_bytes();
    v.extend_from_slice(body.as_bytes());
    v
}

#[derive(Default)]
enum Body {
    #[default]
    Headers,
    Length(usize),
    ChunkSize,
    Chunk(usize),
    ChunkEnd,
    UntilClose,
    Done,
}

/// Incremental response parser.
#[derive(Default)]
pub struct Response {
    raw: Vec<u8>,
    state: Body,
    pub status: u16,
    pub retry_after: Option<u64>,
}

const MAX_HEAD: usize = 64 * 1024;

impl Response {
    fn line(&mut self) -> Option<String> {
        let i = self.raw.windows(2).position(|w| w == b"\r\n")?;
        let l = String::from_utf8_lossy(&self.raw[..i]).into_owned();
        self.raw.drain(..i + 2);
        Some(l)
    }
    fn take(&mut self, n: usize, out: &mut Vec<u8>) -> usize {
        let n = n.min(self.raw.len());
        out.extend(self.raw.drain(..n));
        n
    }
    pub fn done(&self) -> bool {
        matches!(self.state, Body::Done)
    }
    /// Whether the body legitimately ends when the connection does.
    pub fn may_close(&self) -> bool {
        matches!(self.state, Body::Done | Body::UntilClose)
    }

    /// Add received bytes; returns decoded body bytes.
    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<u8>, &'static str> {
        self.raw.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            match self.state {
                Body::Headers => {
                    let Some(end) = self.raw.windows(4).position(|w| w == b"\r\n\r\n") else {
                        return if self.raw.len() > MAX_HEAD { Err("response header too large") } else { Ok(out) };
                    };
                    let head = String::from_utf8_lossy(&self.raw[..end]).into_owned();
                    self.raw.drain(..end + 4);
                    let mut lines = head.split("\r\n");
                    let code = lines.next().and_then(|l| l.split(' ').nth(1)).and_then(|c| c.parse().ok());
                    self.status = code.ok_or("not an HTTP response")?;
                    self.state = Body::UntilClose;
                    for (k, v) in lines.filter_map(|l| l.split_once(':')) {
                        let v = v.trim();
                        if k.eq_ignore_ascii_case("transfer-encoding") && v.eq_ignore_ascii_case("chunked") {
                            self.state = Body::ChunkSize;
                        } else if k.eq_ignore_ascii_case("content-length") && !matches!(self.state, Body::ChunkSize) {
                            self.state = Body::Length(v.parse().map_err(|_| "bad content length")?);
                        } else if k.eq_ignore_ascii_case("retry-after") {
                            self.retry_after = v.parse().ok();
                        }
                    }
                    if (100..200).contains(&self.status) {
                        self.state = Body::Headers; // interim response
                    }
                }
                Body::Length(0) => self.state = Body::Done,
                Body::Length(n) => match self.take(n, &mut out) {
                    0 => return Ok(out),
                    got => self.state = Body::Length(n - got),
                },
                Body::ChunkSize => {
                    let Some(l) = self.line() else { return Ok(out) };
                    let hex = l.split(';').next().unwrap_or("").trim();
                    let n = usize::from_str_radix(hex, 16).map_err(|_| "bad chunk")?;
                    self.state = if n == 0 { Body::Done } else { Body::Chunk(n) };
                }
                Body::Chunk(n) => match self.take(n, &mut out) {
                    0 => return Ok(out),
                    got if got == n => self.state = Body::ChunkEnd,
                    got => self.state = Body::Chunk(n - got),
                },
                Body::ChunkEnd => {
                    if self.line().is_none() {
                        return Ok(out);
                    }
                    self.state = Body::ChunkSize;
                }
                Body::UntilClose => {
                    let n = self.raw.len();
                    self.take(n, &mut out);
                    return Ok(out);
                }
                Body::Done => return Ok(out),
            }
        }
    }
}

/// Splits a byte stream into the payloads of its `data:` lines.
#[derive(Default)]
pub struct Sse {
    buf: Vec<u8>,
}
impl Sse {
    pub fn feed(&mut self, data: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(n) = self.buf[at..].iter().position(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(&self.buf[at..at + n]);
            if let Some(d) = line.trim_end_matches('\r').strip_prefix("data:") {
                out.push(d.trim_start().into());
            }
            at += n + 1;
        }
        self.buf.drain(..at);
        out
    }
}
