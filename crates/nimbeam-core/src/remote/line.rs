//! A line between this computer and an agent on a host that outlives its connections.
//! Each side counts the frames it has received and keeps what the other one has not confirmed.

use nimbeam_locale::t;
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// The most bytes in one frame.
pub(super) const FRAME: usize = 64 << 10;
/// The unconfirmed bytes at which `push_paced` waits.
const KEPT: usize = 32 << 20;
/// The received bytes that are confirmed at once.
const OWED: usize = 64 << 10;

/// How many frames the sender of this one has received.
const COUNT: u8 = 0;
/// Input of the agent or its output.
pub(super) const DATA: u8 = 1;
pub(super) const ERROR: u8 = 2;
/// The end of the input or the output.
pub(super) const END: u8 = 3;
/// Ends the agent.
pub(super) const STOP: u8 = 4;
/// The agent has ended, with its exit code if it has one.
pub(super) const EXIT: u8 = 5;

#[derive(Default)]
struct State {
    /// The frames that the other side has not confirmed.
    kept: VecDeque<(u8, Vec<u8>)>,
    bytes: usize,
    /// The number of the first kept frame.
    first: u64,
    /// The next frame to write, once the other side has told its count.
    next: Option<u64>,
    received: u64,
    /// The received bytes that are not confirmed yet.
    owed: usize,
    /// Counts the connections.
    link: u64,
}

impl State {
    fn end(&self) -> u64 {
        self.first + self.kept.len() as u64
    }
}

#[derive(Default)]
pub(super) struct Line {
    state: Mutex<State>,
    changed: Condvar,
    /// Held while a frame is counted and handled.
    order: Mutex<()>,
}

impl Line {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, kind: u8, data: &[u8]) {
        let mut state = self.state();
        state.bytes += data.len();
        state.kept.push_back((kind, data.to_vec()));
        self.changed.notify_all()
    }

    /// Waits until there is room before it pushes.
    pub fn push_paced(&self, kind: u8, data: &[u8]) {
        let mut state = self.state();
        while state.bytes >= KEPT {
            state = self.wait(state)
        }
        drop(state);
        self.push(kind, data)
    }

    /// Whether `push_paced` waits.
    pub fn is_full(&self) -> bool {
        self.state().bytes >= KEPT
    }

    /// Whether the other side has everything. Waits for that no longer than `limit`.
    pub fn is_empty(&self, limit: Duration) -> bool {
        let state = self.state();
        let waiting = |state: &mut State| !state.kept.is_empty();
        let waited = self.changed.wait_timeout_while(state, limit, waiting);
        let (state, _) = waited.unwrap_or_else(PoisonError::into_inner);
        state.kept.is_empty()
    }

    /// Begins a connection and ends the one before.
    pub fn begin(&self) -> u64 {
        let mut state = self.state();
        state.link += 1;
        state.next = None;
        self.changed.notify_all();
        state.link
    }

    /// Ends the connection. Returns false when another one has taken its place.
    pub fn leave(&self, link: u64) -> bool {
        let mut state = self.state();
        let last = state.link == link;
        if last {
            state.link += 1;
            self.changed.notify_all()
        }
        last
    }

    /// Writes to a connection until it ends.
    pub fn write(&self, link: u64, mut out: impl Write) -> io::Result<()> {
        let mut told = false;
        loop {
            let mut state = self.state();
            let (kind, data) = loop {
                if state.link != link {
                    return Ok(());
                }
                if !told || state.owed >= OWED {
                    told = true;
                    state.owed = 0;
                    break (COUNT, state.received.to_le_bytes().to_vec());
                }
                if let Some(next) = state.next
                    && let Some(frame) = state.kept.get((next - state.first) as usize)
                {
                    let frame = frame.clone();
                    state.next = Some(next + 1);
                    break frame;
                }
                state = self.wait(state)
            };
            drop(state);
            write_frame(&mut out, kind, &data)?
        }
    }

    /// Reads a frame from a connection and hands it over. Returns whether it was more than a count.
    pub fn read(
        &self,
        link: u64,
        input: &mut impl Read,
        take: impl FnOnce(u8, Vec<u8>),
    ) -> io::Result<bool> {
        let (kind, data) = read_frame(input)?;
        let _order = self.order.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = self.state();
        if state.link != link {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        if kind == COUNT {
            let count = u64::from_le_bytes(data.try_into().map_err(|_| broken())?);
            if count < state.first || count > state.end() {
                return Err(broken());
            }
            for _ in state.first..count {
                let gone = state.kept.pop_front().map_or(0, |(_, data)| data.len());
                state.bytes -= gone
            }
            state.first = count;
            state.next = Some(state.next.map_or(count, |next| next.max(count)));
            self.changed.notify_all();
            return Ok(false);
        }
        state.received += 1;
        // Many small frames are confirmed together too, and the end at once.
        state.owed += if kind == EXIT { OWED } else { data.len() + 64 };
        if state.owed >= OWED {
            self.changed.notify_all()
        }
        drop(state);
        take(kind, data);
        Ok(true)
    }
}

fn broken() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        t!("The host sent something else"),
    )
}

pub(super) fn write_frame(out: &mut impl Write, kind: u8, data: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(5 + data.len());
    frame.push(kind);
    frame.extend((data.len() as u32).to_le_bytes());
    frame.extend(data);
    out.write_all(&frame)?;
    out.flush()
}

fn read_frame(input: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    input.read_exact(&mut head)?;
    let size = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if head[0] > EXIT || size > FRAME {
        return Err(broken());
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data)?;
    Ok((head[0], data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        net::{Shutdown, TcpListener, TcpStream},
        sync::Arc,
        thread,
    };

    /// Connects both lines and cuts the connection after `most` bytes in each direction.
    fn connect(near: &Arc<Line>, far: &Arc<Line>, most: u64, got: &[Arc<Mutex<Vec<u8>>>; 2]) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let b = listener.accept().unwrap().0;
        let mut all = Vec::new();
        for (line, stream, got) in [(near, a, &got[0]), (far, b, &got[1])] {
            let (link, line, got) = (line.begin(), line.clone(), got.clone());
            let (out, writer) = (stream.try_clone().unwrap(), line.clone());
            let limit = std::time::Duration::from_millis(20);
            stream.set_read_timeout(Some(limit)).unwrap();
            all.push(thread::spawn(move || _ = writer.write(link, out)));
            all.push(thread::spawn(move || {
                let mut input = stream.try_clone().unwrap().take(most);
                while line
                    .read(link, &mut input, |_, data| got.lock().unwrap().extend(data))
                    .is_ok()
                {}
                line.leave(link);
                let _ = stream.shutdown(Shutdown::Both);
            }));
        }
        all.into_iter().for_each(|t| t.join().unwrap())
    }

    #[test]
    fn nothing_is_lost_or_repeated_when_connections_break() {
        let (near, far) = (Arc::new(Line::default()), Arc::new(Line::default()));
        let got = [Arc::default(), Arc::default()];
        let mut sent = [Vec::new(), Vec::new()];
        for n in 0..400u32 {
            for (line, sent) in [&near, &far].into_iter().zip(&mut sent) {
                let data = vec![(n * 7 + 1) as u8; (n as usize * 37) % 900];
                line.push(DATA, &data);
                sent.extend(data)
            }
            if n % 10 == 0 {
                connect(&near, &far, u64::from(n * 131 % 3000), &got)
            }
        }
        for _ in 0..60 {
            connect(&near, &far, 9000, &got)
        }
        assert!(*got[0].lock().unwrap() == sent[1]);
        assert!(*got[1].lock().unwrap() == sent[0]);
    }
}
