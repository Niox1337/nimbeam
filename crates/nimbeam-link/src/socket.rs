//! Packets over TCP, for the app as they are and for a browser or a relay in a WebSocket.

use crate::tls::Tls;
use sha1::{Digest, Sha1};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
    time::{Duration, Instant},
};

/// The most bytes of a request for the page.
const HEAD: usize = 8192;
/// How long a relay may take to answer.
const REACH: Duration = Duration::from_secs(8);
/// How long the first lines of a request or an answer may take.
const HEAD_LIMIT: Duration = Duration::from_secs(15);
/// The codes with which a relay passes on that the other side has hung up or is out of reach.
pub(crate) const HUNG_UP: u16 = 4000;
pub(crate) const LOST: u16 = 4001;
pub(crate) const MAGIC: &[u8; 4] = b"NIM1";

/// How packets are told apart.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Way {
    /// By their length, as the apps do.
    Plain,
    /// In the WebSocket of a browser.
    Browser,
    /// In a WebSocket that this side has opened to a relay.
    Relay,
}

pub(crate) enum Stream {
    Open(Arc<TcpStream>),
    Tls(Tls),
}

impl Stream {
    pub fn socket(&self) -> &TcpStream {
        match self {
            Self::Open(stream) => stream,
            Self::Tls(tls) => tls.stream.socket(),
        }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Self::Open(stream) => Self::Open(stream.clone()),
            Self::Tls(tls) => Self::Tls(tls.try_clone()?),
        })
    }
}

impl Read for Stream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Open(stream) => (&**stream).read(bytes),
            Self::Tls(tls) => tls.read(bytes),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Open(stream) => (&**stream).write(bytes),
            Self::Tls(tls) => tls.write(bytes),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) struct Input {
    stream: Stream,
    way: Way,
    /// Bytes that came with the head of the request.
    early: Vec<u8>,
    /// The frames of a message that is not complete yet.
    begun: Vec<u8>,
}

/// What comes in a WebSocket.
pub(crate) enum Heard {
    Packet(Vec<u8>),
    /// The other side wants these bytes back.
    Ping(Vec<u8>),
}

pub(crate) struct Output {
    stream: Stream,
    way: Way,
}

/// The two directions of a connection.
pub(crate) fn halves(stream: Stream, way: Way, early: Vec<u8>) -> io::Result<(Input, Output)> {
    let output = Output {
        stream: stream.try_clone()?,
        way,
    };
    let input = Input {
        stream,
        way,
        early,
        begun: vec![],
    };
    Ok((input, output))
}

impl Read for Input {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.early.is_empty() {
            return self.stream.read(bytes);
        }
        let n = self.early.len().min(bytes.len());
        bytes[..n].copy_from_slice(&self.early[..n]);
        self.early.drain(..n);
        Ok(n)
    }
}

impl Input {
    pub fn stream(&self) -> io::Result<TcpStream> {
        self.stream.socket().try_clone()
    }

    pub fn packet(&mut self) -> io::Result<Vec<u8>> {
        if self.way != Way::Plain {
            loop {
                if let Heard::Packet(packet) = self.heard()? {
                    return Ok(packet);
                }
            }
        }
        let mut length = [0; 2];
        self.read_exact(&mut length)?;
        let mut packet = vec![0; u16::from_be_bytes(length).into()];
        self.read_exact(&mut packet)?;
        Ok(packet)
    }

    /// The next message of a WebSocket, which can come in several frames.
    pub fn heard(&mut self) -> io::Result<Heard> {
        loop {
            let mut head = [0; 2];
            self.read_exact(&mut head)?;
            let length = match head[1] & 0x7f {
                126 => {
                    let mut bytes = [0; 2];
                    self.read_exact(&mut bytes)?;
                    u16::from_be_bytes(bytes).into()
                }
                127 => return Err(ErrorKind::InvalidData.into()),
                n => usize::from(n),
            };
            // The side that has opened the WebSocket always masks what it sends.
            let masked = head[1] & 0x80 != 0;
            if masked != (self.way == Way::Browser)
                || self.begun.len() + length > crate::noise::PACKET
            {
                return Err(ErrorKind::InvalidData.into());
            }
            let mut mask = [0; 4];
            if masked {
                self.read_exact(&mut mask)?
            }
            let mut body = vec![0; length];
            self.read_exact(&mut body)?;
            for (i, byte) in body.iter_mut().enumerate() {
                *byte ^= mask[i % 4]
            }
            match head[0] & 0x0f {
                0 | 2 => {
                    self.begun.append(&mut body);
                    if head[0] & 0x80 != 0 {
                        return Ok(Heard::Packet(std::mem::take(&mut self.begun)));
                    }
                }
                9 if length < 126 => return Ok(Heard::Ping(body)),
                10 => {}
                8 if body.starts_with(&HUNG_UP.to_be_bytes()) => {
                    return Err(ErrorKind::PermissionDenied.into());
                }
                _ => return Err(ErrorKind::ConnectionAborted.into()),
            }
        }
    }
}

impl Output {
    pub fn is_relayed(&self) -> bool {
        self.way == Way::Relay
    }

    pub fn packet(&mut self, packet: &[u8]) -> io::Result<()> {
        self.frame(0x82, packet)
    }

    /// A sign of life for a relay.
    pub fn ping(&mut self) -> io::Result<()> {
        self.frame(0x89, &[])
    }

    /// The answer to a sign of life.
    pub fn pong(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.frame(0x8a, bytes)
    }

    /// Tells the other side why the connection ends.
    pub fn close(&mut self, code: u16) -> io::Result<()> {
        self.frame(0x88, &code.to_be_bytes())
    }

    fn frame(&mut self, kind: u8, packet: &[u8]) -> io::Result<()> {
        let length = packet.len() as u16;
        let mask = if self.way == Way::Relay { 0x80 } else { 0 };
        let mut bytes = Vec::with_capacity(packet.len() + 8);
        if self.way != Way::Plain {
            bytes.push(kind);
            bytes.push(mask | if length < 126 { length as u8 } else { 126 })
        }
        if self.way == Way::Plain || length >= 126 {
            bytes.extend_from_slice(&length.to_be_bytes())
        }
        if self.way == Way::Relay {
            let mask: [u8; 4] = crate::random()?;
            bytes.extend_from_slice(&mask);
            bytes.extend(
                packet
                    .iter()
                    .enumerate()
                    .map(|(i, byte)| byte ^ mask[i % 4]),
            )
        } else {
            bytes.extend_from_slice(packet)
        }
        self.stream.write_all(&bytes)
    }
}

/// Gives the address of the proxy that leads to a host, or `None` when none does.
pub type Proxies = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Splits a host from its port. An IPv6 address loses its brackets.
fn split_port(place: &str, port: u16) -> io::Result<(&str, u16)> {
    let (host, port) = match place.rsplit_once(':') {
        Some((host, own)) if !own.ends_with(']') => {
            (host, own.parse().map_err(|_| ErrorKind::InvalidInput)?)
        }
        _ => (place, port),
    };
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    Ok((bare.unwrap_or(host), port))
}

fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    // A network without a way for IPv4 says so at once, one without IPv6 often does not.
    let mut found: Vec<_> = (host, port).to_socket_addrs()?.collect();
    found.sort_by_key(|to| to.is_ipv6());
    let mut last = ErrorKind::HostUnreachable.into();
    for to in found {
        match TcpStream::connect_timeout(&to, REACH) {
            Ok(stream) => {
                stream.set_nodelay(true)?;
                stream.set_read_timeout(Some(REACH))?;
                stream.set_write_timeout(Some(REACH))?;
                return Ok(stream);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Reaches a host through an HTTP proxy, which only passes bytes on.
fn tunnel(proxy: &str, host: &str, port: u16) -> io::Result<Stream> {
    let (scheme, rest) = proxy.split_once("://").unwrap_or(("http", proxy));
    let own = match scheme {
        "http" => 1080,
        "https" => 443,
        _ => return Err(ErrorKind::Unsupported.into()),
    };
    let rest = rest.split('/').next().unwrap_or_default();
    let (login, place) = rest.rsplit_once('@').unwrap_or(("", rest));
    let (name, own) = split_port(place, own)?;
    let mut stream = Stream::Open(connect(name, own)?.into());
    if scheme == "https" {
        stream = Stream::Tls(Tls::new(stream, name)?)
    }
    let login = if login.is_empty() {
        String::new()
    } else {
        let (name, word) = login.split_once(':').unwrap_or((login, ""));
        let login = base64(&percent_decode(&format!("{name}:{word}")));
        format!("Proxy-Authorization: Basic {login}\r\n")
    };
    let ask = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n{login}\r\n");
    stream.write_all(ask.as_bytes())?;
    let (head, early) = head(&mut stream)?;
    let status = head.split(' ').nth(1).unwrap_or_default();
    if !status.starts_with('2') || !early.is_empty() {
        return Err(ErrorKind::HostUnreachable.into());
    }
    Ok(stream)
}

fn percent_decode(text: &str) -> Vec<u8> {
    let mut parts = text.split('%');
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        match part.get(..2).and_then(crate::from_hex) {
            Some(byte) => {
                out.extend(byte);
                out.extend(&part.as_bytes()[2..])
            }
            None => {
                out.push(b'%');
                out.extend(part.as_bytes())
            }
        }
    }
    out
}

/// Opens a WebSocket at a relay. A relay without a way to the computer answers at once.
pub(crate) fn dial(relay: &str, path: &str, proxies: &Proxies) -> io::Result<(Input, Output)> {
    let (scheme, host) = relay.split_once("://").ok_or(ErrorKind::InvalidInput)?;
    let tls = scheme == "https";
    let (name, port) = split_port(host, if tls { 443 } else { 80 })?;
    let mut stream = match proxies(name) {
        Some(proxy) => tunnel(&proxy, name, port)?,
        None => Stream::Open(connect(name, port)?.into()),
    };
    if tls {
        stream = Stream::Tls(Tls::new(stream, name)?)
    }
    let key = base64(&crate::random::<16>()?);
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nUser-Agent: nimbeam\r\n\r\n"
    )?;
    let (head, early) = head(&mut stream)?;
    if !head.starts_with("HTTP/1.1 101 ")
        || field(&head, "Sec-WebSocket-Accept") != Some(&accept(&key))
    {
        return Err(ErrorKind::HostUnreachable.into());
    }
    halves(stream, Way::Relay, early)
}

/// The first lines of a request or an answer, and the bytes that came after them.
pub(crate) fn head(stream: &mut impl Read) -> io::Result<(String, Vec<u8>)> {
    let mut head = Vec::new();
    let begun = Instant::now();
    let end = loop {
        if let Some(at) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if begun.elapsed() > HEAD_LIMIT {
            return Err(ErrorKind::TimedOut.into());
        }
        if head.len() > HEAD {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut bytes = [0; 1024];
        let n = stream.read(&mut bytes)?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        head.extend_from_slice(&bytes[..n])
    };
    let early = head.split_off(end);
    Ok((String::from_utf8_lossy(&head).into_owned(), early))
}

pub(crate) fn field<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// The proof that the other side speaks the protocol of WebSockets.
fn accept(key: &str) -> String {
    let mark = Sha1::new_with_prefix(key).chain_update("258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64(&mark.finalize())
}

/// Answers a browser. Returns the bytes after the head when it opens a WebSocket.
pub(crate) fn browser(
    stream: &mut TcpStream,
    page: &[u8],
    icon: &[u8],
) -> io::Result<Option<Vec<u8>>> {
    let (head, early) = head(stream)?;
    // The word GET has been read before.
    let path = head.split([' ', '?']).next().unwrap_or_default();
    if path == "/link"
        && let Some(key) = field(&head, "Sec-WebSocket-Key")
    {
        // Only the page of this computer may connect.
        let origin = field(&head, "Origin").and_then(|origin| origin.split_once("://"));
        if origin.map(|(_, host)| host) != field(&head, "Host") {
            return Err(ErrorKind::PermissionDenied.into());
        }
        upgrade(stream, key)?;
        return Ok(Some(early));
    }
    show(stream, path, page, icon)?;
    Ok(None)
}

/// Turns a request into a WebSocket.
pub(crate) fn upgrade(mut stream: impl Write, key: &str) -> io::Result<()> {
    let accept = accept(key);
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    )
}

/// Answers a request for the page or its icon.
pub(crate) fn show(stream: impl Write, path: &str, page: &[u8], icon: &[u8]) -> io::Result<()> {
    let (status, kind, body) = match path {
        "/" => ("200 OK", "text/html; charset=utf-8", page),
        "/icon.png" | "/apple-touch-icon.png" | "/favicon.ico" => ("200 OK", "image/png", icon),
        _ => ("404 Not Found", "text/plain", &b"Not found"[..]),
    };
    answer(stream, status, kind, body)
}

pub(crate) fn answer(
    mut stream: impl Write,
    status: &str,
    kind: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let byte = |i: usize| u32::from(three.get(i).copied().unwrap_or_default());
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            if i <= three.len() {
                text.push(DIGITS[(bits >> (18 - 6 * i) & 63) as usize].into())
            } else {
                text.push('=')
            }
        }
    }
    text
}
