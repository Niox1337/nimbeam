//! An HTTP proxy of this program. It passes connections on to the chosen proxy, whatever its kind.

use super::proxy::upstream;
use crate::{percent_decode, push_base64, random_key};
use std::{
    io::{self, Read, Write},
    net::{
        IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
    },
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

const HEAD_BYTES: usize = 65536;
const CONNECT_LIMIT: Duration = Duration::from_secs(15);
const ANSWER_LIMIT: Duration = Duration::from_secs(60);
const LOOKUP_LIMIT: Duration = Duration::from_secs(3);
const USER: &str = "nimbeam";

pub(crate) fn bridge_address(port: u16, key: &str) -> String {
    format!("http://{USER}:{key}@127.0.0.1:{port}")
}

/// The host and the port in an address of a bridge.
pub(super) fn bridge_place(address: &str) -> Option<&str> {
    let login = address.strip_prefix("http://")?.strip_prefix(USER)?;
    login.strip_prefix(':')?.split_once('@').map(|(_, at)| at)
}

/// Listens on this computer until the program ends. Returns the address for other programs.
pub(super) fn start() -> io::Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let key = random_key()?;
    let address = bridge_address(listener.local_addr()?.port(), &key);
    thread::Builder::new().spawn(move || {
        each_client(&listener, |client| {
            let key = key.clone();
            let _ = thread::Builder::new().spawn(move || bridge(client, &key, false));
        })
    })?;
    Ok(address)
}

pub(crate) fn each_client(listener: &TcpListener, mut take: impl FnMut(TcpStream)) {
    loop {
        match listener.accept() {
            Ok((client, _)) => take(client),
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Serves one connection of a program that shows `key`. One on a host never gets to this computer or
/// its networks, and does not learn about them.
pub(crate) fn bridge(mut client: TcpStream, key: &str, far: bool) {
    let refuse = |client: &mut TcpStream, status: &str, text: &str| {
        let size = text.len();
        let _ = write!(
            client,
            "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{text}"
        );
    };
    let _ = client.set_read_timeout(Some(ANSWER_LIMIT));
    let Ok(head) = read_head(&mut client) else {
        return;
    };
    let Some(request) = Request::read(&head) else {
        return refuse(&mut client, "400 Bad Request", "");
    };
    if request.credentials != Some(&basic(&format!("{USER}:{key}"))) {
        let status =
            "407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"Nimbeam\"";
        return refuse(&mut client, status, "");
    }
    let proxy = upstream(request.tunnel);
    let found = far.then(|| outside(request.host, request.port, proxy.is_none()));
    if let Some(None) = found {
        return refuse(&mut client, "403 Forbidden", "");
    }
    match request.send(proxy.as_deref(), found.flatten()) {
        Ok(server) => {
            if request.tunnel {
                let _ = client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n");
            }
            let _ = join(client, server);
        }
        Err(_) if far => refuse(&mut client, "502 Bad Gateway", ""),
        Err(e) => refuse(&mut client, "502 Bad Gateway", &format!("Nimbeam: {e}\n")),
    }
}

/// Whether an address is one of this computer or of a private network.
fn is_near(ip: IpAddr) -> bool {
    let private = match ip.to_canonical() {
        IpAddr::V4(ip) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || matches!(ip.octets(), [0, ..] | [100, 64..=127, ..])
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
        }
    };
    // Only an address of this computer can be bound.
    private || UdpSocket::bind((ip, 0)).is_ok()
}

/// The addresses of a host that is neither this computer nor in its networks. A proxy looks up a name
/// again and may find another address, so there a name only counts with the ports of the web.
fn outside(host: &str, port: u16, direct: bool) -> Option<Vec<IpAddr>> {
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    if let Ok(ip) = name.parse() {
        return (!is_near(ip)).then(|| vec![ip]);
    }
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
    let local = [".localhost", ".local"]
        .iter()
        .any(|end| name.ends_with(end));
    let usual = direct || matches!(port, 80 | 443);
    // No name ends in a number, but a proxy can read 127.1 as an address.
    let end = name.rsplit('.').next().unwrap_or_default();
    let number = end.starts_with(|c: char| c.is_ascii_digit());
    if local || number || !name.contains('.') || !name.bytes().all(plain) || !usual {
        return None;
    }
    let (tx, found) = mpsc::channel();
    let _ = thread::Builder::new().spawn(move || {
        let found = (name, 0).to_socket_addrs();
        let _ = tx.send(found.map_or(vec![], |all| all.map(|a| a.ip()).collect()));
    });
    let found: Vec<IpAddr> = found.recv_timeout(LOOKUP_LIMIT).unwrap_or_default();
    (!found.iter().copied().any(is_near)).then_some(found)
}

fn basic(credentials: &str) -> String {
    let mut out = "Basic ".to_owned();
    push_base64(&mut out, credentials.as_bytes());
    out
}

/// Reads up to the empty line after the headers and nothing of what follows.
fn read_head(stream: &mut TcpStream) -> io::Result<String> {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() == HEAD_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        stream.read_exact(&mut byte)?;
        head.push(byte[0])
    }
    String::from_utf8(head).map_err(io::Error::other)
}

/// Splits `host:port`, where the host can be an address in brackets.
fn split_host(text: &str, port: Option<u16>) -> Option<(&str, u16)> {
    let (host, port) = match text.rsplit_once(':') {
        Some((host, own)) if !own.ends_with(']') => (host, own.parse().ok()?),
        _ => (text, port?),
    };
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    let host = bare.unwrap_or(host);
    (!host.is_empty()).then_some((host, port))
}

fn place(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

struct Request<'a> {
    tunnel: bool,
    host: &'a str,
    port: u16,
    method: &'a str,
    /// What follows the host in the address.
    path: &'a str,
    /// The headers that are meant for the server.
    headers: Vec<&'a str>,
    credentials: Option<&'a str>,
}

impl<'a> Request<'a> {
    fn read(head: &'a str) -> Option<Self> {
        let mut lines = head.trim_end().split("\r\n");
        // Some servers take a single one for the end of a line.
        if lines.clone().any(|line| line.contains(['\r', '\n'])) {
            return None;
        }
        let mut words = lines.next()?.split(' ');
        let (method, target) = (words.next()?, words.next()?);
        let tunnel = method == "CONNECT";
        let (place, path) = if tunnel {
            (target, "")
        } else {
            let (scheme, rest) = target.split_once("://")?;
            if !scheme.eq_ignore_ascii_case("http") {
                return None;
            }
            rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()))
        };
        let (host, port) = split_host(place, (!tunnel).then_some(80))?;
        let (mut headers, mut credentials) = (vec![], None);
        for line in lines {
            let (name, value) = line.split_once(':')?;
            match name.to_ascii_lowercase().as_str() {
                "proxy-authorization" => credentials = Some(value.trim()),
                "proxy-connection" | "connection" | "keep-alive" => {}
                _ => headers.push(line),
            }
        }
        Some(Self {
            tunnel,
            host,
            port,
            method,
            path,
            headers,
            credentials,
        })
    }

    /// Reaches the server and passes the head of the request on. Without a proxy it only tries the
    /// addresses that were found before, if there are any.
    fn send(&self, proxy: Option<&str>, found: Option<Vec<IpAddr>>) -> io::Result<TcpStream> {
        let proxy = proxy.map(Proxy::read).transpose()?;
        let (host, port) = (self.host, self.port);
        let mut server = match (&proxy, found) {
            (Some(proxy), _) => proxy.connect(host, port, self.tunnel)?,
            (None, Some(found)) => reach(host, found.into_iter().map(|ip| (ip, port).into()))?,
            (None, None) => connect(host, port)?,
        };
        if !self.tunnel {
            let place = place(host, port);
            let slash = if self.path.starts_with('/') { "" } else { "/" };
            let path = format!("{slash}{}", self.path);
            let (method, headers) = (self.method, self.headers.join("\r\n"));
            let (target, login) = match &proxy {
                Some(p) if p.socks.is_none() => (format!("http://{place}{path}"), p.login()),
                _ => (path, String::new()),
            };
            write!(
                server,
                "{method} {target} HTTP/1.1\r\n{headers}\r\n{login}Connection: close\r\n\r\n"
            )?
        }
        Ok(server)
    }
}

fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    reach(host, (host, port).to_socket_addrs()?)
}

fn reach(host: &str, addresses: impl Iterator<Item = SocketAddr>) -> io::Result<TcpStream> {
    let mut last = io::Error::other(format!("{host} was not found"));
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_LIMIT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last = e,
        }
    }
    Err(last)
}

struct Proxy {
    /// The version of SOCKS, or `None` for an HTTP proxy.
    socks: Option<u8>,
    host: String,
    port: u16,
    /// The name and the password.
    login: Option<(String, String)>,
}

impl Proxy {
    fn read(address: &str) -> io::Result<Self> {
        let unknown = || io::Error::other("This kind of proxy is not supported.");
        let (scheme, rest) = address.split_once("://").unwrap_or(("http", address));
        let socks = match scheme {
            "http" => None,
            "socks4" | "socks4a" => Some(4),
            "socks" | "socks5" | "socks5h" => Some(5),
            _ => return Err(unknown()),
        };
        let rest = rest.split('/').next().unwrap_or_default();
        let (login, place) = rest.rsplit_once('@').unwrap_or(("", rest));
        let port = if socks.is_some() { 1080 } else { 80 };
        let (host, port) = split_host(place, Some(port)).ok_or_else(unknown)?;
        let (name, password) = login.split_once(':').unwrap_or((login, ""));
        Ok(Self {
            socks,
            host: host.into(),
            port,
            login: (!login.is_empty()).then(|| (percent_decode(name), percent_decode(password))),
        })
    }

    fn login(&self) -> String {
        self.login.as_ref().map_or(String::new(), |(name, word)| {
            let credentials = basic(&format!("{name}:{word}"));
            format!("Proxy-Authorization: {credentials}\r\n")
        })
    }

    /// Connects through the proxy. An HTTP one takes requests without a tunnel as they are.
    fn connect(&self, host: &str, port: u16, tunnel: bool) -> io::Result<TcpStream> {
        let mut stream = connect(&self.host, self.port).map_err(|e| {
            let text = format!("the proxy {}:{} does not answer: {e}", self.host, self.port);
            io::Error::new(e.kind(), text)
        })?;
        stream.set_read_timeout(Some(ANSWER_LIMIT))?;
        if self.socks == Some(4) {
            ask_socks_4(&mut stream, host, port)?
        } else if self.socks.is_some() {
            self.ask_socks_5(&mut stream, host, port)?
        } else if tunnel {
            let place = place(host, port);
            let login = self.login();
            write!(
                stream,
                "CONNECT {place} HTTP/1.1\r\nHost: {place}\r\n{login}\r\n"
            )?;
            let head = read_head(&mut stream)?;
            let line = head.lines().next().unwrap_or_default();
            if line.split(' ').nth(1).is_none_or(|s| !s.starts_with('2')) {
                return Err(io::Error::other(format!("the proxy answered {line}")));
            }
        }
        Ok(stream)
    }

    /// The proxy looks up the name of the host itself.
    fn ask_socks_5(&self, stream: &mut TcpStream, host: &str, port: u16) -> io::Result<()> {
        let refused = |what: &str| io::Error::other(format!("the proxy {what}"));
        stream.write_all(match self.login {
            Some(_) => &[5, 2, 0, 2],
            None => &[5, 1, 0],
        })?;
        let mut answer = [0; 2];
        stream.read_exact(&mut answer)?;
        let login = match (answer, &self.login) {
            ([5, 0], _) => None,
            ([5, 2], Some(login)) => Some(login),
            _ => return Err(refused("wants another way to sign in")),
        };
        let sized = |out: &mut Vec<u8>, text: &str| -> io::Result<()> {
            out.push(u8::try_from(text.len()).map_err(io::Error::other)?);
            out.extend(text.as_bytes());
            Ok(())
        };
        if let Some((name, password)) = login {
            let mut login = vec![1];
            sized(&mut login, name)?;
            sized(&mut login, password)?;
            stream.write_all(&login)?;
            stream.read_exact(&mut answer)?;
            if answer[1] != 0 {
                return Err(refused("did not accept the password"));
            }
        }
        let mut order = vec![5, 1, 0];
        match host.parse() {
            Ok(IpAddr::V4(ip)) => {
                order.push(1);
                order.extend(ip.octets())
            }
            Ok(IpAddr::V6(ip)) => {
                order.push(4);
                order.extend(ip.octets())
            }
            Err(_) => {
                order.push(3);
                sized(&mut order, host)?
            }
        }
        order.extend(port.to_be_bytes());
        stream.write_all(&order)?;
        let mut head = [0; 5];
        stream.read_exact(&mut head)?;
        if head[1] != 0 {
            return Err(refused(match head[1] {
                2 => "does not allow this connection",
                3 | 4 => "could not reach the host",
                5 => "was refused by the host",
                _ => "could not connect to the host",
            }));
        }
        // The rest of the address that the proxy uses, and its port.
        let rest = match head[3] {
            1 => 5,
            4 => 17,
            _ => usize::from(head[4]) + 2,
        };
        stream.read_exact(&mut vec![0; rest])
    }
}

/// The proxy looks up the name, which follows an address that no host has.
fn ask_socks_4(stream: &mut TcpStream, host: &str, port: u16) -> io::Result<()> {
    let [high, low] = port.to_be_bytes();
    let mut order = vec![4, 1, high, low, 0, 0, 0, 1, 0];
    order.extend(host.as_bytes());
    order.push(0);
    stream.write_all(&order)?;
    let mut answer = [0; 8];
    stream.read_exact(&mut answer)?;
    if answer[1] != 90 {
        return Err(io::Error::other("the proxy could not connect to the host"));
    }
    Ok(())
}

/// Passes bytes both ways until both sides are done.
pub(crate) fn join(a: TcpStream, b: TcpStream) -> io::Result<()> {
    let _ = (a.set_nodelay(true), b.set_nodelay(true));
    let half = Arc::new(AtomicBool::new(false));
    let (from, to, done) = (b.try_clone()?, a.try_clone()?, half.clone());
    let back = thread::Builder::new().spawn(move || pass(from, to, &done))?;
    pass(a, b, &half);
    let _ = back.join();
    Ok(())
}

/// Once one way is done, the other ends when nothing arrives for a while.
fn pass(mut from: TcpStream, mut to: TcpStream, half: &AtomicBool) {
    let _ = from.set_read_timeout(Some(ANSWER_LIMIT));
    let mut buffer = vec![0; 32768];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) if to.write_all(&buffer[..n]).is_ok() => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) && !half.load(Ordering::Relaxed) => {}
            _ => {
                let _ = from.shutdown(Shutdown::Both);
                break;
            }
        }
    }
    half.store(true, Ordering::Relaxed);
    let _ = to.shutdown(Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socks_proxies_get_the_password_and_the_name_of_the_host() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut expect = |bytes: &[u8], answer: &[u8]| {
                let mut sent = vec![0; bytes.len()];
                client.read_exact(&mut sent).unwrap();
                assert_eq!(sent, bytes);
                client.write_all(answer).unwrap()
            };
            expect(&[5, 2, 0, 2], &[5, 2]);
            expect(b"\x01\x02me\x04p@ss", &[1, 0]);
            expect(
                b"\x05\x01\x00\x03\x08api.test\x01\xbb",
                b"\x05\x00\x00\x03\x02ab\x00\x01hello",
            );
        });
        let proxy = Proxy::read(&format!("socks5://me:p%40ss@127.0.0.1:{port}")).unwrap();
        let mut stream = proxy.connect("api.test", 443, true).unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        assert_eq!(text, "hello");
        server.join().unwrap()
    }

    #[test]
    fn requests_lose_what_is_meant_for_the_proxy() {
        let head = "GET http://[::1]:81?q HTTP/1.1\r\nHost: x\r\nProxy-Authorization: Basic a\r\nProxy-Connection: keep-alive\r\n\r\n";
        let request = Request::read(head).unwrap();
        assert_eq!(
            (request.host, request.port, request.path),
            ("::1", 81, "?q")
        );
        assert_eq!(request.credentials, Some("Basic a"));
        assert_eq!(request.headers, ["Host: x"]);
        let tunnel = Request::read("CONNECT a.test:443 HTTP/1.1\r\n\r\n").unwrap();
        assert!(tunnel.tunnel && (tunnel.host, tunnel.port) == ("a.test", 443));
        assert!(Request::read("GET / HTTP/1.1\r\n\r\n").is_none());
        let hidden =
            "GET http://a.test/ HTTP/1.1\r\nA: b\n\nGET http://127.0.0.1/ HTTP/1.1\r\n\r\n";
        assert!(Request::read(hidden).is_none())
    }

    #[test]
    fn hosts_do_not_reach_this_computer() {
        for host in [
            "localhost",
            "LOCALHOST.",
            "a.localhost",
            "printer.local",
            "nas",
            "127.0.0.1",
            "127.1",
            "0x7f000001",
            "0.0.0.0",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.100.1.1",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fd00::1",
            "127.0.0.1\0.a.test",
        ] {
            for direct in [false, true] {
                assert_eq!(outside(host, 443, direct), None, "{host}")
            }
        }
        let allowed = |host, port, direct| outside(host, port, direct).is_some();
        assert!(allowed("1.1.1.1", 8443, false) && allowed("2606:4700::1111", 443, false));
        // No server knows names with this end.
        assert!(allowed("api.invalid", 443, false) && !allowed("api.invalid", 5432, false));
        assert!(allowed("api.invalid", 5432, true))
    }
}
