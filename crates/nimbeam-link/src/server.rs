use crate::{
    Identity, Invitation, KEY_BYTES, Request, SECRET_BYTES, Update,
    noise::{Cipher, Handshake},
    socket::{Input, MAGIC, Output, Stream, Way, browser, halves},
};
use std::{
    collections::HashSet,
    io::{self, ErrorKind, Read},
    net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// How long a stranger may take to prove who it is.
const GREETING: Duration = Duration::from_secs(10);
/// A phone that has been silent for this long is gone. It sends a sign of life every five seconds.
const SILENCE: Duration = Duration::from_secs(20);
/// The most connections at the same time that have not proved anything yet.
const CROWD: usize = 24;
/// The most bytes of one message from a phone.
const MESSAGE: usize = 1 << 20;

pub enum Event {
    /// A phone is connected. `paired` tells that it came with an invitation.
    Joined {
        link: Link,
        paired: bool,
        name: String,
        kind: String,
        version: u32,
    },
    Heard {
        link: u64,
        request: Request,
    },
    Left {
        link: u64,
    },
}

/// A connected phone. Dropping it ends the connection.
pub struct Link {
    pub id: u64,
    pub key: [u8; KEY_BYTES],
    outbox: Sender<Vec<u8>>,
    waiting: Arc<AtomicUsize>,
    stream: TcpStream,
}

impl Link {
    pub fn send(&self, update: &Update) {
        if let Ok(message) = serde_json::to_vec(update) {
            self.waiting.fetch_add(1, Ordering::Relaxed);
            let _ = self.outbox.send(message);
        }
    }

    /// Whether all that was sent has left this computer.
    pub fn idle(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) == 0
    }

    /// Sends the last message and ends the connection after it.
    pub fn dismiss(self, update: &Update) {
        self.send(update);
        let Ok(stream) = self.stream.try_clone() else {
            return;
        };
        let waiting = self.waiting.clone();
        let _ = thread::Builder::new().spawn(move || {
            let start = Instant::now();
            while waiting.load(Ordering::Relaxed) > 0 && start.elapsed() < Duration::from_secs(2) {
                thread::sleep(Duration::from_millis(20))
            }
            let _ = stream.shutdown(Shutdown::Both);
            drop(self)
        });
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

type Notify = Arc<dyn Fn() + Send + Sync>;

struct Door {
    identity: Identity,
    phones: Mutex<HashSet<[u8; KEY_BYTES]>>,
    invitation: Mutex<Option<([u8; SECRET_BYTES], Instant)>>,
    open: AtomicBool,
    /// The connections that have not proved anything yet, the oldest first.
    strangers: Mutex<Vec<(u64, IpAddr, TcpStream)>>,
    links: AtomicU64,
    page: (&'static [u8], &'static [u8]),
    events: Sender<Event>,
    notify: Notify,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Door {
    fn invited(&self) -> Option<[u8; SECRET_BYTES]> {
        let mut invitation = lock(&self.invitation);
        invitation.take_if(|(_, until)| *until < Instant::now());
        invitation.map(|(secret, _)| secret)
    }

    /// Makes room for a connection. The oldest one of the address with the most has to go.
    fn admit(&self, stream: &TcpStream) -> io::Result<u64> {
        let from = stream.peer_addr()?.ip();
        let id = self.links.fetch_add(1, Ordering::Relaxed);
        let mut strangers = lock(&self.strangers);
        if strangers.len() >= CROWD {
            let count = |ip| strangers.iter().filter(|s| s.1 == ip).count();
            let most = strangers.iter().map(|s| count(s.1)).max();
            let at = strangers.iter().position(|s| Some(count(s.1)) == most);
            let (_, _, oldest) = strangers.remove(at.unwrap_or_default());
            let _ = oldest.shutdown(Shutdown::Both);
        }
        strangers.push((id, from, stream.try_clone()?));
        Ok(id)
    }

    fn settle(&self, id: u64) {
        lock(&self.strangers).retain(|s| s.0 != id)
    }

    fn tell(&self, event: Event) {
        let _ = self.events.send(event);
        (self.notify)()
    }
}

/// Listens for the phones of the user.
pub struct Server {
    pub port: u16,
    door: Arc<Door>,
    events: Receiver<Event>,
}

impl Server {
    /// `page` is the page for phones and its icon.
    pub fn start(
        identity: Identity,
        phones: impl IntoIterator<Item = [u8; KEY_BYTES]>,
        port: u16,
        page: (&'static [u8], &'static [u8]),
        notify: Notify,
    ) -> io::Result<Self> {
        let any = Ipv4Addr::UNSPECIFIED;
        let phones: HashSet<_> = phones.into_iter().collect();
        // Paired phones look for the port that they know.
        let listener = TcpListener::bind((any, port)).or_else(|error| {
            if phones.is_empty() {
                TcpListener::bind((any, 0))
            } else {
                Err(error)
            }
        })?;
        let port = listener.local_addr()?.port();
        let (sender, events) = mpsc::channel();
        let door = Arc::new(Door {
            identity,
            phones: Mutex::new(phones),
            invitation: Mutex::new(None),
            open: AtomicBool::new(true),
            strangers: Mutex::default(),
            links: AtomicU64::new(1),
            page,
            events: sender,
            notify,
        });
        let host = door.clone();
        thread::Builder::new()
            .name("phones".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if !host.open.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = stream else {
                        thread::sleep(Duration::from_millis(200));
                        continue;
                    };
                    let Ok(id) = host.admit(&stream) else {
                        continue;
                    };
                    let guest = host.clone();
                    let started = thread::Builder::new().spawn(move || {
                        let _ = receive(&guest, stream, id);
                        guest.settle(id);
                    });
                    if started.is_err() {
                        host.settle(id);
                    }
                }
            })?;
        Ok(Self { port, door, events })
    }

    pub fn event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// Lets one phone pair with this secret within the given time.
    pub fn invite(&self, addresses: Vec<String>, time: Duration) -> io::Result<Invitation> {
        let secret = crate::random()?;
        *lock(&self.door.invitation) = Some((secret, Instant::now() + time));
        Ok(Invitation {
            computer: self.door.identity.public,
            secret,
            addresses,
        })
    }

    pub fn withdraw_invitation(&self) {
        *lock(&self.door.invitation) = None
    }

    /// The phone can no longer connect. The caller drops its links.
    pub fn forget(&self, key: &[u8; KEY_BYTES]) {
        lock(&self.door.phones).remove(key);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.door.open.store(false, Ordering::Relaxed);
        // The listener waits for one more connection before it sees this.
        let here = (Ipv4Addr::LOCALHOST, self.port).into();
        let _ = TcpStream::connect_timeout(&here, Duration::from_millis(500));
    }
}

/// Talks to one connection until it ends.
fn receive(door: &Arc<Door>, mut stream: TcpStream, id: u64) -> io::Result<()> {
    stream.set_read_timeout(Some(GREETING))?;
    stream.set_write_timeout(Some(SILENCE))?;
    stream.set_nodelay(true)?;
    let mut magic = [0; 4];
    stream.read_exact(&mut magic)?;
    let (mut input, mut output) = if &magic == MAGIC {
        halves(Stream::Open(stream.try_clone()?.into()), Way::Plain, vec![])?
    } else if &magic == b"GET " {
        match browser(&mut stream, door.page.0, door.page.1)? {
            Some(early) => halves(
                Stream::Open(stream.try_clone()?.into()),
                Way::Browser,
                early,
            )?,
            None => return Ok(()),
        }
    } else {
        return Err(ErrorKind::InvalidData.into());
    };
    let (cipher, key, invited) = greet(door, &mut input, &mut output)?;
    let cipher = Arc::new(cipher);
    if invited.is_none() && !lock(&door.phones).contains(&key) {
        for packet in cipher.seal(&serde_json::to_vec(&Update::Removed)?)? {
            output.packet(&packet)?
        }
        return Ok(());
    }
    let Request::Hello {
        version,
        name,
        kind,
    } = message(&cipher, &mut input)?
    else {
        return Err(ErrorKind::InvalidData.into());
    };
    let paired = invited.is_some();
    if let Some(secret) = invited {
        let mut invitation = lock(&door.invitation);
        let same = invitation.take_if(|(open, until)| *open == secret && *until >= Instant::now());
        same.ok_or(ErrorKind::PermissionDenied)?;
        lock(&door.phones).insert(key);
    }
    door.settle(id);
    let (outbox, messages) = mpsc::channel::<Vec<u8>>();
    let waiting = Arc::new(AtomicUsize::new(0));
    let link = Link {
        id,
        key,
        outbox,
        waiting: waiting.clone(),
        stream: stream.try_clone()?,
    };
    let (seal, notify, closing) = (cipher.clone(), door.notify.clone(), stream.try_clone()?);
    thread::Builder::new().spawn(move || {
        for message in messages {
            let sent = seal
                .seal(&message)
                .and_then(|packets| packets.iter().try_for_each(|p| output.packet(p)));
            if sent.is_err() {
                break;
            }
            if waiting.fetch_sub(1, Ordering::Relaxed) == 1 {
                notify()
            }
        }
        let _ = closing.shutdown(Shutdown::Both);
    })?;
    door.tell(Event::Joined {
        link,
        paired,
        name: shorten(name),
        kind: shorten(kind),
        version,
    });
    stream.set_read_timeout(Some(SILENCE))?;
    while let Ok(request) = message(&cipher, &mut input) {
        door.tell(Event::Heard { link: id, request })
    }
    door.tell(Event::Left { link: id });
    Ok(())
}

/// The handshake. The first byte tells whether the phone comes with an invitation, whose secret
/// is returned.
fn greet(
    door: &Door,
    input: &mut Input,
    output: &mut Output,
) -> io::Result<(Cipher, [u8; KEY_BYTES], Option<[u8; SECRET_BYTES]>)> {
    let first = input.packet()?;
    let (pairing, first) = first.split_first().ok_or(ErrorKind::InvalidData)?;
    let invited = match pairing {
        0 => None,
        1 => Some(door.invited().ok_or(ErrorKind::PermissionDenied)?),
        _ => return Err(ErrorKind::InvalidData.into()),
    };
    let secret = invited.as_ref().map(Invitation::mixed);
    let mut handshake = Handshake::computer(&door.identity, secret.as_ref())?;
    handshake.read(first)?;
    output.packet(&handshake.write()?)?;
    handshake.read(&input.packet()?)?;
    let key = handshake.remote().ok_or(ErrorKind::PermissionDenied)?;
    Ok((handshake.finish()?, key, invited))
}

fn message(cipher: &Cipher, input: &mut Input) -> io::Result<Request> {
    let mut message = Vec::new();
    while !cipher.open(&input.packet()?, &mut message)? {
        if message.len() > MESSAGE {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    Ok(serde_json::from_slice(&message)?)
}

fn shorten(name: String) -> String {
    let clean = name.chars().filter(|c| !c.is_control());
    clean.take(60).collect()
}
