use crate::socket::Stream;
use rustls::{ClientConfig, ClientConnection, RootCertStore, pki_types::ServerName};
use std::{
    io::{self, ErrorKind, Read, Write},
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
};

/// One direction of a TLS connection. One thread can read while another one writes.
pub(crate) struct Tls {
    pub stream: Box<Stream>,
    session: Arc<Mutex<ClientConnection>>,
    /// Bytes from the network that the session has not taken yet.
    raw: Vec<u8>,
}

static CONFIG: LazyLock<Option<Arc<ClientConfig>>> = LazyLock::new(|| {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.into(),
    };
    #[expect(deprecated, reason = "the packets inside are encrypted on their own")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .ok()?;
    let config = config.with_root_certificates(roots).with_no_client_auth();
    Some(Arc::new(config))
});

fn broken<E>(_: E) -> io::Error {
    ErrorKind::InvalidData.into()
}

impl Tls {
    pub fn new(mut stream: Stream, name: &str) -> io::Result<Self> {
        let config = CONFIG.clone().ok_or(ErrorKind::Unsupported)?;
        let name = ServerName::try_from(name.to_owned()).map_err(broken)?;
        let mut session = ClientConnection::new(config, name).map_err(broken)?;
        while session.is_handshaking() {
            session.complete_io(&mut stream)?;
        }
        Ok(Self {
            stream: stream.into(),
            session: Arc::new(Mutex::new(session)),
            raw: vec![],
        })
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            stream: self.stream.try_clone()?.into(),
            session: self.session.clone(),
            raw: vec![],
        })
    }
}

fn lock(session: &Mutex<ClientConnection>) -> MutexGuard<'_, ClientConnection> {
    session.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send(session: &mut ClientConnection, stream: &mut Stream) -> io::Result<()> {
    while session.wants_write() {
        session.write_tls(stream)?;
    }
    Ok(())
}

impl Read for Tls {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut session = lock(&self.session);
            match session.reader().read(bytes) {
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                // Without a word of the other side this is no end that it has chosen.
                Ok(0) if !bytes.is_empty() => return Err(ErrorKind::NotConnected.into()),
                done => return done,
            }
            if !self.raw.is_empty() {
                let mut rest = &self.raw[..];
                session.read_tls(&mut rest)?;
                let left = rest.len();
                session.process_new_packets().map_err(broken)?;
                send(&mut session, &mut self.stream)?;
                drop(session);
                self.raw.drain(..self.raw.len() - left);
                continue;
            }
            // The other direction goes on while this one waits for the network.
            drop(session);
            let mut chunk = vec![0; 16384];
            let n = self.stream.read(&mut chunk)?;
            if n == 0 {
                return Err(ErrorKind::NotConnected.into());
            }
            chunk.truncate(n);
            self.raw = chunk
        }
    }
}

impl Write for Tls {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut session = lock(&self.session);
        let n = session.writer().write(bytes)?;
        send(&mut session, &mut self.stream)?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
