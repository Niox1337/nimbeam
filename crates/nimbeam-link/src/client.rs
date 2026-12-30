use crate::{
    Identity, Invitation, KEY_BYTES, Request, SECRET_BYTES, Update, VERSION,
    noise::{Cipher, Handshake},
    relay::is_relay,
    socket::{Input, MAGIC, Output, Proxies, Stream, Way, dial, halves},
    to_hex,
};
use std::{
    io::{self, ErrorKind, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

const REACH: Duration = Duration::from_secs(5);
const SIGN_OF_LIFE: Duration = Duration::from_secs(5);
/// The computer answers every sign of life, so a longer silence means that it is out of reach.
const SILENCE: Duration = Duration::from_secs(12);
const RETRY: Duration = Duration::from_secs(8);
/// How long the direct ways are tried alone before a relay comes in.
const HEAD_START: Duration = Duration::from_millis(700);
/// How long all ways together may take.
const PATIENCE: Duration = Duration::from_secs(20);
/// The most bytes of one message from the computer.
const MESSAGE: usize = 32 << 20;

/// The computer to connect to.
#[derive(Clone)]
pub struct Target {
    pub computer: [u8; KEY_BYTES],
    /// Hosts with their ports and relays.
    pub addresses: Vec<String>,
    /// The secret of the invitation, until the phone is paired.
    pub secret: Option<[u8; SECRET_BYTES]>,
}

impl From<Invitation> for Target {
    fn from(invitation: Invitation) -> Self {
        Self {
            computer: invitation.computer,
            addresses: invitation.addresses,
            secret: Some(invitation.secret),
        }
    }
}

/// What the phone calls itself.
#[derive(Clone)]
pub struct Known {
    pub name: String,
    pub kind: String,
}

pub enum ClientEvent {
    Connected,
    Update(Box<Update>),
    /// The connection is gone and the phone tries again.
    Lost,
    /// The computer does not accept the invitation. The phone does not try again.
    Refused,
}

enum Order {
    Send(Request),
    /// The connection with this number has ended.
    Ended(u64),
    Wake,
    Redial,
    Quit,
}

/// Holds the connection to a computer and makes a new one whenever it breaks.
pub struct Phone {
    orders: Sender<Order>,
    events: Receiver<ClientEvent>,
}

impl Phone {
    pub fn start(
        identity: Identity,
        target: Target,
        own: Known,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        Self::start_through(identity, target, own, Arc::new(|_| None), notify)
    }

    /// Like `start`, with the proxies that lead to the relays.
    pub fn start_through(
        identity: Identity,
        target: Target,
        own: Known,
        proxies: Proxies,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        let (orders, inbox) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        let line = Line {
            identity,
            addresses: Arc::new(Mutex::new(target.addresses.clone())),
            target,
            own,
            proxies,
            inbox,
            orders: orders.clone(),
            events: sender,
            notify,
        };
        thread::Builder::new().spawn(move || line.hold())?;
        Ok(Self { orders, events })
    }

    /// Sends a request if there is a connection. Without one it is dropped, so that nothing is
    /// sent later than the user expects.
    pub fn send(&self, request: Request) {
        let _ = self.orders.send(Order::Send(request));
    }

    /// Looks after the connection at once, as when the app comes to the front.
    pub fn wake(&self) {
        let _ = self.orders.send(Order::Wake);
    }

    /// Makes a connection through a relay again. A direct one stays.
    pub fn redial(&self) {
        let _ = self.orders.send(Order::Redial);
    }

    pub fn event(&self) -> Option<ClientEvent> {
        self.events.try_recv().ok()
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Quit);
    }
}

struct Line {
    identity: Identity,
    target: Target,
    /// Where the computer was last said to be.
    addresses: Arc<Mutex<Vec<String>>>,
    own: Known,
    proxies: Proxies,
    inbox: Receiver<Order>,
    orders: Sender<Order>,
    events: Sender<ClientEvent>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

/// The end of a connection.
enum End {
    Lost,
    Quit,
}

fn clock() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(0, |t| t.as_millis() as u64)
}

impl Line {
    fn tell(&self, event: ClientEvent) {
        let _ = self.events.send(event);
        (self.notify)()
    }

    fn hold(mut self) {
        let mut wait = Duration::from_millis(500);
        for number in 1.. {
            match self.connect() {
                Ok((cipher, input, output)) => {
                    self.target.secret = None;
                    self.tell(ClientEvent::Connected);
                    let end = self.talk(number, cipher, input, output);
                    if matches!(end, Ok(End::Quit)) {
                        return;
                    }
                    self.tell(ClientEvent::Lost);
                    wait = Duration::from_millis(500);
                }
                Err(e) if self.target.secret.is_some() && refused(&e) => {
                    return self.tell(ClientEvent::Refused);
                }
                Err(_) => self.tell(ClientEvent::Lost),
            }
            let until = Instant::now() + wait;
            loop {
                let left = until.saturating_duration_since(Instant::now());
                match self.inbox.recv_timeout(left) {
                    Ok(Order::Send(_) | Order::Ended(_)) => {}
                    Ok(Order::Wake | Order::Redial) | Err(RecvTimeoutError::Timeout) => break,
                    Ok(Order::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            wait = (wait * 2).min(RETRY)
        }
    }

    /// Tries every address at the same time and takes the first that turns out to be the computer.
    fn connect(&self) -> io::Result<(Cipher, Input, Output)> {
        let (sender, found) = mpsc::channel();
        let late = Late(Arc::default());
        let addresses = self.addresses.lock();
        let addresses = addresses.unwrap_or_else(PoisonError::into_inner).clone();
        // Only the relay knows whether it was the computer that has hung up.
        let relayed = addresses.iter().any(|a| is_relay(a));
        for address in addresses {
            let (sender, late) = (sender.clone(), late.0.clone());
            let (own, target) = (self.identity.clone(), self.target.clone());
            let proxies = self.proxies.clone();
            thread::Builder::new().spawn(move || {
                let greeted = reach(&address, &target, &proxies, &late)
                    .and_then(|(input, output)| greet(&own, &target, input, output));
                let _ = sender.send((is_relay(&address), greeted));
            })?;
        }
        drop(sender);
        let mut last = ErrorKind::HostUnreachable.into();
        let until = Instant::now() + PATIENCE;
        while let Ok((by_relay, greeted)) =
            found.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            match greeted {
                Ok(greeted) => return self.enter(greeted),
                // The relay says so when the computer itself has hung up.
                Err(e) if by_relay && e.kind() == ErrorKind::PermissionDenied => return Err(e),
                Err(e) if !relayed => last = e,
                Err(_) => {}
            }
        }
        Err(last)
    }

    /// Ends the handshake with the computer that was chosen.
    fn enter(&self, greeted: Greeted) -> io::Result<(Cipher, Input, Output)> {
        let (mut handshake, input, mut output) = greeted;
        output.packet(&handshake.write()?)?;
        let cipher = handshake.finish()?;
        let hello = Request::Hello {
            version: VERSION,
            name: self.own.name.clone(),
            kind: self.own.kind.clone(),
        };
        send(&cipher, &mut output, &hello)?;
        Ok((cipher, input, output))
    }

    fn talk(
        &self,
        number: u64,
        cipher: Cipher,
        mut input: Input,
        mut output: Output,
    ) -> io::Result<End> {
        let cipher = Arc::new(cipher);
        let closer = Closer(input.stream()?);
        let heard = Arc::new(std::sync::atomic::AtomicU64::new(clock()));
        let (open, events, notify) = (cipher.clone(), self.events.clone(), self.notify.clone());
        let (orders, last) = (self.orders.clone(), heard.clone());
        let known = self.addresses.clone();
        thread::Builder::new().spawn(move || {
            while let Ok(update) = message(&open, &mut input) {
                last.store(clock(), Ordering::Relaxed);
                if let Update::Welcome { addresses, .. } = &update
                    && !addresses.is_empty()
                {
                    let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
                    known.clone_from(addresses)
                }
                if update != Update::Pong {
                    let _ = events.send(ClientEvent::Update(update.into()));
                    notify()
                }
            }
            let _ = orders.send(Order::Ended(number));
        })?;
        loop {
            match self.inbox.recv_timeout(SIGN_OF_LIFE) {
                Ok(Order::Send(request)) => send(&cipher, &mut output, &request)?,
                Ok(Order::Ended(ended)) if ended == number => break,
                Ok(Order::Redial) if output.is_relayed() => break,
                Ok(Order::Ended(_) | Order::Redial) => {}
                Ok(Order::Wake) => {
                    // The clock of the threads stands still while the phone sleeps.
                    let last = heard.load(Ordering::Relaxed);
                    if clock().saturating_sub(last) > SILENCE.as_millis() as u64 {
                        break;
                    }
                    send(&cipher, &mut output, &Request::Ping)?
                }
                Err(RecvTimeoutError::Timeout) => send(&cipher, &mut output, &Request::Ping)?,
                Ok(Order::Quit) | Err(RecvTimeoutError::Disconnected) => return Ok(End::Quit),
            }
        }
        drop(closer);
        Ok(End::Lost)
    }
}

/// Tells the ways that have not begun yet that one is found.
struct Late(Arc<AtomicBool>);
impl Drop for Late {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed)
    }
}

type Greeted = (Handshake, Input, Output);

/// Opens a connection to an address, which can still be one of another computer.
fn reach(
    address: &str,
    target: &Target,
    proxies: &Proxies,
    late: &AtomicBool,
) -> io::Result<(Input, Output)> {
    if is_relay(address) {
        thread::sleep(HEAD_START);
        if late.load(Ordering::Relaxed) {
            return Err(ErrorKind::Interrupted.into());
        }
        let path = format!("/link?to={}", to_hex(&target.computer));
        return dial(address, &path, proxies);
    }
    let mut last = ErrorKind::HostUnreachable.into();
    for to in address.to_socket_addrs()? {
        match TcpStream::connect_timeout(&to, REACH) {
            Ok(mut stream) => {
                stream.set_nodelay(true)?;
                stream.write_all(MAGIC)?;
                return halves(Stream::Open(stream.into()), Way::Plain, vec![]);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// The first half of the handshake, after which the computer has proved who it is.
fn greet(
    own: &Identity,
    target: &Target,
    mut input: Input,
    mut output: Output,
) -> io::Result<Greeted> {
    let stream = input.stream()?;
    stream.set_read_timeout(Some(SILENCE))?;
    stream.set_write_timeout(Some(SILENCE))?;
    let secret = target.secret.as_ref().map(Invitation::mixed);
    let mut handshake = Handshake::phone(own, &target.computer, secret.as_ref())?;
    let mut first = vec![secret.is_some().into()];
    first.extend(handshake.write()?);
    output.packet(&first)?;
    handshake.read(&input.packet()?)?;
    Ok((handshake, input, output))
}

struct Closer(TcpStream);
impl Drop for Closer {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// Whether the computer was reached but hung up during the handshake.
fn refused(e: &io::Error) -> bool {
    use ErrorKind::*;
    matches!(
        e.kind(),
        UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | PermissionDenied
    )
}

fn send(cipher: &Cipher, output: &mut Output, request: &Request) -> io::Result<()> {
    for packet in cipher.seal(&serde_json::to_vec(request)?)? {
        output.packet(&packet)?
    }
    Ok(())
}

fn message(cipher: &Cipher, input: &mut Input) -> io::Result<Update> {
    let mut message = Vec::new();
    while !cipher.open(&input.packet()?, &mut message)? {
        if message.len() > MESSAGE {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    Ok(serde_json::from_slice(&message)?)
}
