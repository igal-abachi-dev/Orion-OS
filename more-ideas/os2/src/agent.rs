//! Small no-alloc guest SDK. Encapsulate one HTTP message per experimental
//! Ethernet frame on a private point-to-point link. TLS terminates at the relay.
pub const GUEST: [u8; 6] = [0x52, 0x54, 0, 0x4f, 0x53, 0x32];
const RELAY: [u8; 6] = [2, 0, 0, 0, 0, 1];
const TYPE: [u8; 2] = [0x88, 0xb5];
pub const MAX_REPLY: usize = 1024;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider {
    Claude,
    Codex,
}
impl Provider {
    pub fn toggle(&mut self) {
        *self = match self {
            Self::Claude => Self::Codex,
            Self::Codex => Self::Claude,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
        }
    }
}

pub fn request<'a>(
    out: &'a mut [u8; 1514],
    id: u32,
    p: Provider,
    prompt: &[u8],
) -> Option<&'a [u8]> {
    if prompt.is_empty() || prompt.len() > 192 || !prompt.iter().all(|b| (32..=126).contains(b)) {
        return None;
    }
    let mut pos = 0;
    let mut put = |s: &[u8]| {
        out[pos..pos + s.len()].copy_from_slice(s);
        pos += s.len()
    };
    put(&RELAY);
    put(&GUEST);
    put(&TYPE);
    put(&id.to_be_bytes());
    put(b"POST /");
    put(p.name().as_bytes());
    put(b" HTTP/1.1\r\nHost: relay.orion\r\nContent-Type: text/plain\r\nContent-Length: ");
    let n = prompt.len();
    if n >= 100 {
        put(&[b'0' + (n / 100) as u8])
    }
    if n >= 10 {
        put(&[b'0' + (n / 10 % 10) as u8])
    }
    put(&[b'0' + (n % 10) as u8]);
    put(b"\r\n\r\n");
    put(prompt);
    Some(&out[..pos])
}
pub fn response(frame: &[u8], expected: u32) -> Option<&[u8]> {
    if frame.get(..6)? != GUEST
        || frame.get(6..12)? != RELAY
        || frame.get(12..14)? != TYPE
        || frame.get(14..18)? != expected.to_be_bytes()
    {
        return None;
    }
    let http = frame
        .get(18..)?
        .strip_prefix(b"HTTP/1.1 200 OK\r\nContent-Length: ")?;
    let end = http.windows(4).position(|w| w == b"\r\n\r\n")?;
    let len = core::str::from_utf8(&http[..end])
        .ok()?
        .parse::<usize>()
        .ok()?;
    if !(1..=MAX_REPLY).contains(&len) {
        return None;
    }
    let body = http.get(end + 4..end + 4 + len)?;
    body.iter().all(|b| (32..=126).contains(b)).then_some(body)
}
#[test]
fn wire_format() {
    let mut buf = [0; 1514];
    let packet = request(&mut buf, 42, Provider::Claude, b"hello").unwrap();
    assert!(packet.ends_with(b"Content-Length: 5\r\n\r\nhello"));
    assert!(request(&mut buf, 42, Provider::Codex, b"\r\nx").is_none());
    let msg = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi";
    buf[..6].copy_from_slice(&GUEST);
    buf[6..12].copy_from_slice(&RELAY);
    buf[18..18 + msg.len()].copy_from_slice(msg);
    assert_eq!(response(&buf, 42), Some(&b"hi"[..]));
    assert_eq!(response(&buf, 43), None);
    for n in 0..18 + msg.len() {
        assert_eq!(response(&buf[..n], 42), None)
    }
}
