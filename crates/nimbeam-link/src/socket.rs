//! Packets over TCP, for the app as they are and for a browser in a WebSocket.

use sha1::{Digest, Sha1};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::TcpStream,
};

/// The most bytes of a request for the page.
const HEAD: usize = 8192;
pub(crate) const MAGIC: &[u8; 4] = b"NIM1";

pub(crate) struct Input {
    stream: TcpStream,
    web: bool,
    /// Bytes that came with the head of the request.
    early: Vec<u8>,
}

pub(crate) struct Output {
    stream: TcpStream,
    web: bool,
}

/// The two directions of a connection.
pub(crate) fn halves(stream: TcpStream, web: bool, early: Vec<u8>) -> io::Result<(Input, Output)> {
    let output = Output {
        stream: stream.try_clone()?,
        web,
    };
    Ok((Input { stream, web, early }, output))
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
        self.stream.try_clone()
    }

    pub fn packet(&mut self) -> io::Result<Vec<u8>> {
        if self.web {
            return self.frames();
        }
        let mut length = [0; 2];
        self.read_exact(&mut length)?;
        let mut packet = vec![0; u16::from_be_bytes(length).into()];
        self.read_exact(&mut packet)?;
        Ok(packet)
    }

    /// The next binary message of a browser, which can come in several frames.
    fn frames(&mut self) -> io::Result<Vec<u8>> {
        let mut message = Vec::new();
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
            // A browser always masks what it sends.
            if head[1] & 0x80 == 0 || message.len() + length > crate::noise::PACKET {
                return Err(ErrorKind::InvalidData.into());
            }
            let mut mask = [0; 4];
            self.read_exact(&mut mask)?;
            let mut body = vec![0; length];
            self.read_exact(&mut body)?;
            for (i, byte) in body.iter_mut().enumerate() {
                *byte ^= mask[i % 4]
            }
            match head[0] & 0x0f {
                0 | 2 => {
                    message.append(&mut body);
                    if head[0] & 0x80 != 0 {
                        return Ok(message);
                    }
                }
                9 | 10 => {}
                _ => return Err(ErrorKind::ConnectionAborted.into()),
            }
        }
    }
}

impl Output {
    pub fn packet(&mut self, packet: &[u8]) -> io::Result<()> {
        let length = packet.len() as u16;
        let mut bytes = Vec::with_capacity(packet.len() + 4);
        if self.web {
            bytes.push(0x82);
            if length < 126 {
                bytes.push(length as u8)
            } else {
                bytes.push(126)
            }
        }
        if !self.web || length >= 126 {
            bytes.extend_from_slice(&length.to_be_bytes())
        }
        bytes.extend_from_slice(packet);
        self.stream.write_all(&bytes)
    }
}

/// Answers a browser. Returns the bytes after the head when it opens a WebSocket.
pub(crate) fn browser(
    stream: &mut TcpStream,
    page: &[u8],
    icon: &[u8],
) -> io::Result<Option<Vec<u8>>> {
    let mut head = Vec::new();
    let end = loop {
        if let Some(at) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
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
    let head = String::from_utf8_lossy(&head).into_owned();
    // The word GET has been read before.
    let path = head.split([' ', '?']).next().unwrap_or_default();
    let field = |name: &str| {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    if path == "/link"
        && let Some(key) = field("Sec-WebSocket-Key")
    {
        // Only the page of this computer may connect.
        let origin = field("Origin").and_then(|origin| origin.split_once("://"));
        if origin.map(|(_, host)| host) != field("Host") {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let mark = Sha1::new_with_prefix(key).chain_update("258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let accept = base64(&mark.finalize());
        write!(
            stream,
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        )?;
        return Ok(Some(early));
    }
    let (status, kind, body) = match path {
        "/" => ("200 OK", "text/html; charset=utf-8", page),
        "/icon.png" | "/apple-touch-icon.png" | "/favicon.ico" => ("200 OK", "image/png", icon),
        _ => ("404 Not Found", "text/plain", &b"Not found"[..]),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    Ok(None)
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
