//! Keeps the computer in reach of its phones through a relay, which only passes on packets that
//! it cannot read. The phones that come this way reach the server like those of the network.

use crate::{
    Identity, KEY_BYTES,
    socket::{HUNG_UP, Input, MAGIC, Output, Proxies, Stream, Way, dial, halves},
    to_hex,
};
use std::{
    io::{self, ErrorKind, Write},
    net::{Ipv4Addr, Shutdown, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// The relay for computers without one of their own.
pub const RELAY: &str = "https://link.nimbeam.niox.lol";

/// Whether an address belongs to a relay and not to the computer itself.
pub(crate) fn is_relay(address: &str) -> bool {
    address.contains("://")
}

const SIGN_OF_LIFE: Duration = Duration::from_secs(30);
/// The relay answers every sign of life.
const SILENCE: Duration = Duration::from_secs(45);
const RETRY: Duration = Duration::from_secs(60);
/// The most phones at the same time, with some that are about to leave.
const CROWD: usize = 24;

/// Dropping it leaves the relay.
pub struct Relay {
    pub address: String,
    up: Arc<AtomicBool>,
    lines: Lines,
    _quit: Sender<()>,
}

/// The open connections to the relay, or nothing once this computer has left it.
type Lines = Arc<Mutex<Option<Vec<(u64, TcpStream)>>>>;

fn lock(lines: &Lines) -> MutexGuard<'_, Option<Vec<(u64, TcpStream)>>> {
    lines.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes the connection off the list when it ends.
struct Listed(u64, Lines);

impl Listed {
    fn new(lines: &Lines, stream: TcpStream) -> io::Result<Self> {
        let mut open = lock(lines);
        let open = open.as_mut().ok_or(ErrorKind::ConnectionAborted)?;
        if open.len() > CROWD {
            return Err(ErrorKind::QuotaExceeded.into());
        }
        let id = open.last().map_or(0, |(id, _)| id + 1);
        open.push((id, stream));
        Ok(Self(id, lines.clone()))
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        if let Some(open) = &mut *lock(&self.1) {
            open.retain(|(id, _)| *id != self.0)
        }
    }
}

struct Post {
    identity: Identity,
    relay: String,
    port: u16,
    proxies: Proxies,
    up: Arc<AtomicBool>,
    lines: Lines,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Relay {
    /// `port` is the one on which the server listens.
    pub fn start(
        identity: Identity,
        relay: String,
        port: u16,
        proxies: Proxies,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        let up = Arc::new(AtomicBool::new(false));
        let lines = Arc::new(Mutex::new(Some(vec![])));
        let (quit, end) = mpsc::channel();
        let post = Post {
            identity,
            relay: relay.clone(),
            port,
            proxies,
            up: up.clone(),
            lines: lines.clone(),
            notify,
        };
        thread::Builder::new()
            .name("relay".into())
            .spawn(move || post.hold(&end))?;
        Ok(Self {
            address: relay,
            up,
            lines,
            _quit: quit,
        })
    }

    /// Whether phones can come through the relay now.
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Relaxed)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        for (_, stream) in lock(&self.lines).take().into_iter().flatten() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn gone(end: &Receiver<()>, wait: Duration) -> bool {
    end.recv_timeout(wait) != Err(RecvTimeoutError::Timeout)
}

impl Post {
    fn hold(&self, end: &Receiver<()>) {
        let mut wait = Duration::from_secs(1);
        loop {
            let begun = Instant::now();
            let _ = self.wait();
            if begun.elapsed() > RETRY {
                wait = Duration::from_secs(1)
            }
            if self.up.swap(false, Ordering::Relaxed) {
                (self.notify)()
            }
            if gone(end, wait) {
                return;
            }
            wait = (wait * 2).min(RETRY)
        }
    }

    /// Waits at the relay for phones until the connection ends.
    fn wait(&self) -> io::Result<()> {
        let key = to_hex(&self.identity.public);
        let (mut input, mut output) =
            dial(&self.relay, &format!("/host?key={key}"), &self.proxies)?;
        let _listed = Listed::new(&self.lines, input.stream()?)?;
        output.packet(&self.identity.prove(&input.packet()?)?)?;
        if !input.packet()?.is_empty() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        input.stream()?.set_read_timeout(Some(SILENCE))?;
        self.up.store(true, Ordering::Relaxed);
        (self.notify)();
        let (alive, over) = mpsc::channel::<()>();
        thread::Builder::new().spawn(move || {
            while !gone(&over, SIGN_OF_LIFE) && output.ping().is_ok() {}
        })?;
        while let Ok(guest) = input.packet() {
            let path = format!("/host?key={key}&guest={}", to_hex(&guest));
            let (relay, port, lines) = (self.relay.clone(), self.port, self.lines.clone());
            let proxies = self.proxies.clone();
            thread::Builder::new().spawn(move || join(&relay, &path, &proxies, port, &lines))?;
        }
        drop(alive);
        Ok(())
    }
}

/// Joins a phone at the relay with the server of this computer until one of them hangs up.
fn join(relay: &str, path: &str, proxies: &Proxies, port: u16, lines: &Lines) -> io::Result<()> {
    let (far_in, far_out) = dial(relay, path, proxies)?;
    let _listed = Listed::new(lines, far_in.stream()?)?;
    let mut near = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    near.set_nodelay(true)?;
    near.write_all(MAGIC)?;
    let (near_in, near_out) = halves(Stream::Open(near.into()), Way::Plain, vec![])?;
    let (far, near) = (far_in.stream()?, near_in.stream()?);
    // The server ends a connection on which the phone is silent before that.
    far.set_read_timeout(Some(SILENCE))?;
    let inward = thread::Builder::new().spawn(move || {
        pass(far_in, near_out);
        let _ = near.shutdown(Shutdown::Both);
    })?;
    let mut far_out = pass(near_in, far_out);
    let _ = far_out.close(HUNG_UP);
    let _ = inward.join();
    let _ = far.shutdown(Shutdown::Both);
    Ok(())
}

fn pass(mut from: Input, mut to: Output) -> Output {
    while let Ok(packet) = from.packet() {
        if to.packet(&packet).is_err() {
            break;
        }
    }
    to
}

impl Identity {
    /// Shows a relay that this computer has the private key of its public one.
    fn prove(&self, challenge: &[u8]) -> io::Result<[u8; KEY_BYTES]> {
        proof(&self.private, challenge, challenge, &self.public)
    }
}

/// What a computer answers to the public key that a relay has made for the question. Each side
/// finds it with its own private key and the public one of the other.
pub(crate) fn proof(
    own: &[u8; KEY_BYTES],
    other: &[u8],
    challenge: &[u8],
    computer: &[u8; KEY_BYTES],
) -> io::Result<[u8; KEY_BYTES]> {
    use snow::{
        params::{DHChoice, HashChoice},
        resolvers::{CryptoResolver, DefaultResolver},
    };
    if other.len() != KEY_BYTES {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut pair = DefaultResolver
        .resolve_dh(&DHChoice::Curve25519)
        .ok_or(ErrorKind::Unsupported)?;
    let mut hash = DefaultResolver
        .resolve_hash(&HashChoice::SHA256)
        .ok_or(ErrorKind::Unsupported)?;
    pair.set(own);
    let mut shared = [0; KEY_BYTES];
    pair.dh(other, &mut shared)
        .map_err(|_| ErrorKind::InvalidData)?;
    for part in [b"nimbeam relay 1", &shared[..], challenge, computer] {
        hash.input(part)
    }
    let mut proof = [0; KEY_BYTES];
    hash.result(&mut proof);
    Ok(proof)
}
