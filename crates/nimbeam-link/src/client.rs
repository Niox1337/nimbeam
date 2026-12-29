use crate::{
    Identity, Invitation, KEY_BYTES, Request, SECRET_BYTES, Update, VERSION,
    noise::{Cipher, Handshake},
    socket::{Input, MAGIC, Output, halves},
};
use std::{
    io::{self, ErrorKind, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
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
/// The most bytes of one message from the computer.
const MESSAGE: usize = 32 << 20;

/// The computer to connect to.
#[derive(Clone)]
pub struct Target {
    pub computer: [u8; KEY_BYTES],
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
        let (orders, inbox) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        let line = Line {
            identity,
            target,
            own,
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
    own: Known,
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
                    Ok(Order::Wake) | Err(RecvTimeoutError::Timeout) => break,
                    Ok(Order::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            wait = (wait * 2).min(RETRY)
        }
    }

    /// Tries every address at the same time and takes the first that turns out to be the computer.
    fn connect(&self) -> io::Result<(Cipher, Input, Output)> {
        let (sender, streams) = mpsc::channel();
        for address in self.target.addresses.clone() {
            let sender = sender.clone();
            thread::Builder::new().spawn(move || {
                for to in address.to_socket_addrs().into_iter().flatten() {
                    if let Ok(stream) = TcpStream::connect_timeout(&to, REACH) {
                        let _ = sender.send(stream);
                        return;
                    }
                }
            })?;
        }
        drop(sender);
        let mut last = ErrorKind::HostUnreachable.into();
        // The name of the computer can take longer to look up than the connection.
        let until = Instant::now() + REACH * 2;
        while let Ok(stream) = streams.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            match self.greet(stream) {
                Ok(line) => return Ok(line),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn greet(&self, mut stream: TcpStream) -> io::Result<(Cipher, Input, Output)> {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(SILENCE))?;
        stream.set_write_timeout(Some(SILENCE))?;
        stream.write_all(MAGIC)?;
        let (mut input, mut output) = halves(stream, false, vec![])?;
        let secret = self.target.secret.as_ref().map(Invitation::mixed);
        let mut handshake =
            Handshake::phone(&self.identity, &self.target.computer, secret.as_ref())?;
        let mut first = vec![secret.is_some().into()];
        first.extend(handshake.write()?);
        output.packet(&first)?;
        handshake.read(&input.packet()?)?;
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
        thread::Builder::new().spawn(move || {
            while let Ok(update) = message(&open, &mut input) {
                last.store(clock(), std::sync::atomic::Ordering::Relaxed);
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
                Ok(Order::Ended(_)) => {}
                Ok(Order::Wake) => {
                    // The clock of the threads stands still while the phone sleeps.
                    let last = heard.load(std::sync::atomic::Ordering::Relaxed);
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
