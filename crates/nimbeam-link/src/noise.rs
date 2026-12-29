use snow::{Builder, HandshakeState, StatelessTransportState, params::NoiseParams};
use std::{
    io::{self, ErrorKind},
    sync::atomic::{AtomicU64, Ordering},
};

pub const KEY_BYTES: usize = 32;
/// The most bytes of one encrypted packet.
pub(crate) const PACKET: usize = 65535;
const TAG: usize = 16;

/// The key pair of a computer or a phone.
#[derive(Clone)]
pub struct Identity {
    pub private: [u8; KEY_BYTES],
    pub public: [u8; KEY_BYTES],
}

impl Identity {
    pub fn new() -> io::Result<Self> {
        let pair = Builder::new(params(false)).generate_keypair();
        let pair = pair.map_err(broken)?;
        Self::parts(&pair.private, &pair.public)
    }

    fn parts(private: &[u8], public: &[u8]) -> io::Result<Self> {
        let array = |bytes: &[u8]| bytes.try_into().map_err(|_| ErrorKind::InvalidData);
        Ok(Self {
            private: array(private)?,
            public: array(public)?,
        })
    }

    /// Both keys as text.
    pub fn text(&self) -> String {
        to_hex(&self.private) + &to_hex(&self.public)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let bytes = from_hex(text)?;
        let (private, public) = bytes.split_at_checked(KEY_BYTES)?;
        Self::parts(private, public).ok()
    }
}

/// `Noise_XK` proves both sides to each other. The first pairing mixes in the secret of the
/// invitation as well.
fn params(pairing: bool) -> NoiseParams {
    let name = if pairing {
        "Noise_XKpsk3_25519_ChaChaPoly_SHA256"
    } else {
        "Noise_XK_25519_ChaChaPoly_SHA256"
    };
    name.parse().expect("the name of the pattern is valid")
}

fn broken<E>(_: E) -> io::Error {
    ErrorKind::PermissionDenied.into()
}

pub(crate) struct Handshake(Box<HandshakeState>);

impl Handshake {
    /// The side of the phone, which knows the key of the computer.
    pub fn phone(
        own: &Identity,
        computer: &[u8; KEY_BYTES],
        secret: Option<&[u8; KEY_BYTES]>,
    ) -> io::Result<Self> {
        Self::build(own, Some(computer), secret)
    }

    pub fn computer(own: &Identity, secret: Option<&[u8; KEY_BYTES]>) -> io::Result<Self> {
        Self::build(own, None, secret)
    }

    fn build(
        own: &Identity,
        remote: Option<&[u8; KEY_BYTES]>,
        secret: Option<&[u8; KEY_BYTES]>,
    ) -> io::Result<Self> {
        let mut builder = Builder::new(params(secret.is_some()))
            .local_private_key(&own.private)
            .map_err(broken)?
            .prologue(b"nimbeam 1")
            .map_err(broken)?;
        if let Some(secret) = secret {
            builder = builder.psk(3, secret).map_err(broken)?
        }
        let state = match remote {
            Some(key) => builder
                .remote_public_key(key)
                .map_err(broken)?
                .build_initiator(),
            None => builder.build_responder(),
        };
        Ok(Self(Box::new(state.map_err(broken)?)))
    }

    pub fn write(&mut self) -> io::Result<Vec<u8>> {
        let mut packet = vec![0; 256];
        let n = self.0.write_message(&[], &mut packet).map_err(broken)?;
        packet.truncate(n);
        Ok(packet)
    }

    pub fn read(&mut self, packet: &[u8]) -> io::Result<()> {
        let mut rest = vec![0; packet.len()];
        self.0.read_message(packet, &mut rest).map_err(broken)?;
        Ok(())
    }

    pub fn remote(&self) -> Option<[u8; KEY_BYTES]> {
        self.0.get_remote_static()?.try_into().ok()
    }

    pub fn finish(self) -> io::Result<Cipher> {
        Ok(Cipher {
            state: self.0.into_stateless_transport_mode().map_err(broken)?,
            sent: AtomicU64::new(0),
            received: AtomicU64::new(0),
        })
    }
}

/// Encrypts what goes out and decrypts what comes in. Each direction counts its packets, so that
/// none can be left out, repeated or moved.
pub(crate) struct Cipher {
    state: StatelessTransportState,
    sent: AtomicU64,
    received: AtomicU64,
}

impl Cipher {
    /// A message as packets. The first byte of each tells whether more follow.
    pub fn seal(&self, message: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        let mut parts = message.chunks(PACKET - TAG - 1).peekable();
        let mut packets = Vec::new();
        while let Some(part) = parts.next() {
            let mut plain = vec![parts.peek().is_some().into()];
            plain.extend_from_slice(part);
            let mut packet = vec![0; plain.len() + TAG];
            let count = self.sent.fetch_add(1, Ordering::Relaxed);
            self.state
                .write_message(count, &plain, &mut packet)
                .map_err(broken)?;
            packets.push(packet)
        }
        Ok(packets)
    }

    /// Adds the content of a packet to `message` and tells whether that is all of it.
    pub fn open(&self, packet: &[u8], message: &mut Vec<u8>) -> io::Result<bool> {
        let mut plain = vec![0; packet.len()];
        let count = self.received.fetch_add(1, Ordering::Relaxed);
        let n = self
            .state
            .read_message(count, packet, &mut plain)
            .map_err(broken)?;
        let (more, part) = plain[..n].split_first().ok_or(ErrorKind::InvalidData)?;
        message.extend_from_slice(part);
        Ok(*more == 0)
    }
}

pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| ErrorKind::Other)?;
    Ok(bytes)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<_>> = text.chars().map(|c| c.to_digit(16)).collect();
    let digits = digits?;
    if digits.len() % 2 == 1 {
        return None;
    }
    let byte = |pair: &[u32]| (pair[0] * 16 + pair[1]) as u8;
    Some(digits.chunks(2).map(byte).collect())
}
