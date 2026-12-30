//! A relay, which passes packets between computers and their phones. Both sides encrypt them for
//! each other.

use crate::{
    Identity, KEY_BYTES, from_hex,
    relay::proof,
    socket::{
        HUNG_UP, Heard, Input, LOST, Output, Stream, Way, answer, field, halves, head, show,
        upgrade,
    },
};
use std::{
    collections::HashMap,
    io::{self, ErrorKind},
    net::{IpAddr, Ipv6Addr, Shutdown, TcpListener, TcpStream},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// The most phones of one computer at the same time.
const CROWD: usize = 16;
/// The most of them with the same address.
const SHARE: usize = 8;
/// The most connections in all, and of one address.
const EVERYONE: usize = 900;
const NEIGHBOURS: usize = 64;
/// The most new connections of one address in a minute, of a computer for its phones and others.
const LEGS: u32 = 600;
const VISITS: u32 = 120;
/// How long a stranger may take for its request and its proof.
const GREETING: Duration = Duration::from_secs(10);
/// How long a phone may wait for the computer.
const PATIENCE: Duration = Duration::from_secs(15);
/// A phone that has been here for longer has shown the computer who it is.
const YOUNG: Duration = Duration::from_secs(25);
/// Both sides send signs of life more often than this.
const SILENCE: Duration = Duration::from_secs(60);

type Key = [u8; KEY_BYTES];
type Id = [u8; 16];
/// Counts of an address for computers or phones, and for the connections of a computer to a phone.
type Visits = HashMap<(IpAddr, bool, bool), u32>;

/// The way back to one side.
struct Line {
    output: Mutex<Output>,
    stream: Arc<TcpStream>,
}

impl Line {
    fn send(&self, packet: &[u8]) -> io::Result<()> {
        lock(&self.output).packet(packet)
    }

    fn end(&self, code: u16) {
        // A side that takes nothing in is not told why.
        let told = self
            .output
            .try_lock()
            .is_ok_and(|mut o| o.close(code).is_ok());
        let how = if told {
            Shutdown::Write
        } else {
            Shutdown::Both
        };
        let _ = self.stream.shutdown(how);
    }

    /// The next packet. Signs of life are answered.
    fn packet(&self, input: &mut Input) -> io::Result<Vec<u8>> {
        loop {
            match input.heard()? {
                Heard::Packet(packet) => return Ok(packet),
                Heard::Ping(bytes) => lock(&self.output).pong(&bytes)?,
            }
        }
    }
}

struct Phone {
    id: Id,
    from: IpAddr,
    since: Instant,
    line: Arc<Line>,
    /// The first packet, until the computer has come for it.
    early: Option<Vec<u8>>,
    /// The connection that the computer has opened for this phone.
    leg: Option<Arc<Line>>,
}

impl Phone {
    fn end(self, code: u16) {
        self.line.end(code);
        if let Some(leg) = self.leg {
            leg.end(code)
        }
    }
}

/// A computer with its phones, the ones that came first in front.
#[derive(Default)]
struct Room {
    computer: Option<Arc<Line>>,
    phones: Vec<Phone>,
}

impl Room {
    /// Makes room for a phone. When there is none, one that has not shown much yet has to go, from
    /// the address with the most.
    fn admit(&mut self, from: IpAddr) -> Result<Option<Phone>, &'static str> {
        if self.computer.is_none() {
            return Err("503 Service Unavailable");
        }
        let count = |ip| self.phones.iter().filter(|p| p.from == ip).count();
        let own = count(from) >= SHARE;
        if !own && self.phones.len() < CROWD {
            return Ok(None);
        }
        let most = self
            .phones
            .iter()
            .map(|p| p.from)
            .max_by_key(|ip| count(*ip));
        let most = if own { Some(from) } else { most };
        let young = |p: &Phone| Some(p.from) == most && p.since.elapsed() < YOUNG;
        let at = self.phones.iter().position(young);
        at.map(|at| Some(self.phones.remove(at)))
            .ok_or("429 Too Many Requests")
    }
}

struct Hub {
    rooms: Mutex<HashMap<Key, Room>>,
    seats: Mutex<HashMap<IpAddr, usize>>,
    /// The new connections of each address and kind since a minute began.
    visits: Mutex<(Instant, Visits)>,
    page: (&'static [u8], &'static [u8]),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts a connection for its address until it is dropped.
struct Seat<'a>(&'a Hub, IpAddr);

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        let mut seats = lock(&self.0.seats);
        if let Some(count) = seats.get_mut(&self.1) {
            *count -= 1;
            if *count == 0 {
                seats.remove(&self.1);
            }
        }
    }
}

/// Runs a relay until the program ends. `page` is the page for phones and its icon.
pub fn serve_relay(listener: &TcpListener, page: (&'static [u8], &'static [u8])) {
    let hub = Arc::new(Hub {
        rooms: Mutex::default(),
        seats: Mutex::default(),
        visits: Mutex::new((Instant::now(), Visits::new())),
        page,
    });
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(200));
            continue;
        };
        let hub = hub.clone();
        let _ = thread::Builder::new().spawn(move || hub.receive(stream));
    }
}

/// The networks of IPv6 count as one address each.
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) => Ipv6Addr::from_bits(ip.to_bits() >> 64 << 64).into(),
        ip => ip,
    }
}

/// Whether a connection can come from a server in front of this one.
fn is_near(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    }
}

/// The address that the server in front of this one has seen.
fn forwarded(head: &str) -> Option<IpAddr> {
    // The last server adds its line or its part of one at the end.
    let last = head
        .lines()
        .rev()
        .find_map(|line| field(line, "X-Forwarded-For"))?;
    last.rsplit(',').next()?.trim().parse().ok()
}

fn gone() -> io::Error {
    ErrorKind::ConnectionAborted.into()
}

impl Hub {
    fn sit(&self, ip: IpAddr) -> io::Result<Seat<'_>> {
        let ip = network(ip);
        let mut seats = lock(&self.seats);
        let all: usize = seats.values().sum();
        let own = seats.entry(ip).or_default();
        if all >= EVERYONE || *own >= NEIGHBOURS {
            if *own == 0 {
                seats.remove(&ip);
            }
            return Err(ErrorKind::QuotaExceeded.into());
        }
        *own += 1;
        Ok(Seat(self, ip))
    }

    /// Counts a new connection. What a stranger does cannot use up what the computer has for its
    /// phones.
    fn visit(&self, from: IpAddr, host: bool, guest: bool) -> bool {
        let mut visits = lock(&self.visits);
        if visits.0.elapsed() > Duration::from_secs(60) {
            *visits = (Instant::now(), Visits::new())
        }
        let count = visits.1.entry((from, host, guest)).or_default();
        *count += 1;
        *count <= if host && guest { LEGS } else { VISITS }
    }

    /// Talks to one connection until it ends.
    fn receive(&self, stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(GREETING))?;
        stream.set_write_timeout(Some(GREETING))?;
        stream.set_nodelay(true)?;
        let stream = Arc::new(stream);
        let peer = stream.peer_addr()?.ip();
        let mut seat = self.sit(peer)?;
        let (head, early) = head(&mut &*stream)?;
        if is_near(peer)
            && let Some(from) = forwarded(&head)
        {
            seat = self.sit(from)?
        }
        let mut words = head.split(' ');
        let (Some("GET"), Some(target)) = (words.next(), words.next()) else {
            return Err(ErrorKind::InvalidData.into());
        };
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let (name, host) = match path {
            "/host" => ("key", true),
            "/link" => ("to", false),
            _ => return show(&*stream, path, self.page.0, self.page.1),
        };
        let value = |name| {
            let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
            pairs.find(|(key, _)| *key == name).map(|(_, value)| value)
        };
        let refuse = |status| answer(&*stream, status, "text/plain", b"");
        let key: Option<Key> = value(name)
            .and_then(from_hex)
            .and_then(|key| key.try_into().ok());
        let (Some(key), Some(socket)) = (key, field(&head, "Sec-WebSocket-Key")) else {
            return refuse("400 Bad Request");
        };
        // Only the page of this relay may connect from a browser.
        let origin = field(&head, "Origin");
        if origin.is_some()
            && origin.and_then(|o| o.split_once("://")).map(|(_, o)| o) != field(&head, "Host")
        {
            return refuse("403 Forbidden");
        }
        let guest = match value("guest").map(|id| from_hex(id).and_then(|id| id.try_into().ok())) {
            Some(None) => return refuse("400 Bad Request"),
            Some(id) => id,
            None => None,
        };
        if !self.visit(seat.1, host, guest.is_some()) {
            return refuse("429 Too Many Requests");
        }
        let (input, output) = halves(Stream::Open(stream.clone()), Way::Browser, early)?;
        let line = Arc::new(Line {
            output: Mutex::new(output),
            stream: stream.clone(),
        });
        // Nobody else writes before the connection is a WebSocket.
        let begin = lock(&line.output);
        match (host, guest) {
            (true, None) => {
                upgrade(&*stream, socket)?;
                drop(begin);
                self.computer(key, input, &line)
            }
            (true, Some(id)) => {
                let early = match self.join(&key, id, &line) {
                    Ok(early) => early,
                    Err(status) => return refuse(status),
                };
                let begun = upgrade(&*stream, socket);
                drop(begin);
                let ended = begun
                    .and_then(|()| early.map_or(Ok(()), |packet| line.send(&packet)))
                    .and_then(|()| self.pass(&key, id, input, &line, true));
                self.part(&key, id, &ended);
                ended
            }
            (false, _) => {
                let id = crate::random()?;
                if let Err(status) = self.enter(&key, id, seat.1, &line) {
                    return refuse(status);
                }
                let begun = upgrade(&*stream, socket);
                drop(begin);
                let ended = begun.and_then(|()| self.pass(&key, id, input, &line, false));
                self.part(&key, id, &ended);
                ended
            }
        }
    }

    /// Keeps the connection over which a computer learns of its phones, once it has shown that it
    /// has the private key.
    fn computer(&self, key: Key, mut input: Input, line: &Arc<Line>) -> io::Result<()> {
        let own = Identity::new()?;
        line.send(&own.public)?;
        if line.packet(&mut input)? != proof(&own.private, &key, &own.public, &key)? {
            line.end(HUNG_UP);
            return Err(ErrorKind::PermissionDenied.into());
        }
        line.stream.set_read_timeout(Some(SILENCE))?;
        let mut output = lock(&line.output);
        let old = lock(&self.rooms)
            .entry(key)
            .or_default()
            .computer
            .replace(line.clone());
        let begun = output.packet(&[]);
        drop(output);
        if let Some(old) = old {
            old.end(LOST)
        }
        // The computer only sends signs of life.
        let ended = begun.and_then(|()| line.packet(&mut input).and(Err(gone())));
        let mut rooms = lock(&self.rooms);
        if let Some(room) = rooms.get_mut(&key) {
            room.computer.take_if(|now| Arc::ptr_eq(now, line));
            if room.computer.is_none() && room.phones.is_empty() {
                rooms.remove(&key);
            }
        }
        drop(rooms);
        line.end(LOST);
        ended
    }

    /// Lets a phone wait for its computer.
    fn enter(&self, key: &Key, id: Id, from: IpAddr, line: &Arc<Line>) -> Result<(), &'static str> {
        let mut rooms = lock(&self.rooms);
        let room = rooms.get_mut(key).ok_or("503 Service Unavailable")?;
        // The computer has not come for these in time.
        let late = |p: &mut Phone| p.leg.is_none() && p.since.elapsed() > PATIENCE;
        let mut out: Vec<_> = room.phones.extract_if(.., late).collect();
        let admitted = room.admit(from).map(|young| {
            out.extend(young);
            room.phones.push(Phone {
                id,
                from,
                since: Instant::now(),
                line: line.clone(),
                early: None,
                leg: None,
            })
        });
        drop(rooms);
        let _ = line.stream.set_read_timeout(Some(PATIENCE));
        for phone in out {
            phone.end(LOST)
        }
        admitted
    }

    /// Joins the computer with one of its phones. Returns what the phone has said.
    fn join(&self, key: &Key, id: Id, line: &Arc<Line>) -> Result<Option<Vec<u8>>, &'static str> {
        let mut rooms = lock(&self.rooms);
        let phones = rooms.get_mut(key).map(|room| &mut room.phones);
        let phone = phones
            .and_then(|all| all.iter_mut().find(|p| p.id == id && p.leg.is_none()))
            .ok_or("404 Not Found")?;
        phone.leg = Some(line.clone());
        for side in [line, &phone.line] {
            let _ = side.stream.set_read_timeout(Some(SILENCE));
        }
        Ok(phone.early.take())
    }

    /// Passes on what one side says until it ends.
    fn pass(&self, key: &Key, id: Id, mut input: Input, line: &Line, leg: bool) -> io::Result<()> {
        loop {
            let mut packet = line.packet(&mut input)?;
            let mut rooms = lock(&self.rooms);
            let room = rooms.get_mut(key).ok_or_else(gone)?;
            let phone = room.phones.iter_mut().find(|p| p.id == id);
            let phone = phone.ok_or_else(gone)?;
            let to = if leg {
                phone.line.clone()
            } else if let Some(leg) = &phone.leg {
                leg.clone()
            } else if phone.early.is_none() {
                // A phone says one thing and waits for the answer.
                phone.early = Some(std::mem::replace(&mut packet, id.to_vec()));
                room.computer.clone().ok_or_else(gone)?
            } else {
                return Err(gone());
            };
            drop(rooms);
            to.send(&packet)?
        }
    }

    /// Ends a phone and the connection that the computer has for it.
    fn part(&self, key: &Key, id: Id, ended: &io::Result<()>) {
        let hung_up = matches!(ended, Err(e) if e.kind() == ErrorKind::PermissionDenied);
        let mut rooms = lock(&self.rooms);
        let Some(room) = rooms.get_mut(key) else {
            return;
        };
        let at = room.phones.iter().position(|p| p.id == id);
        let phone = at.map(|at| room.phones.remove(at));
        if room.computer.is_none() && room.phones.is_empty() {
            rooms.remove(key);
        }
        drop(rooms);
        if let Some(phone) = phone {
            phone.end(if hung_up { HUNG_UP } else { LOST })
        }
    }
}
