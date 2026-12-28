use super::{
    group::Group,
    keys::{Secret, redact_key},
    player::TURN_BYTES,
};
use serde::Serialize;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};
use winc_backend::remote::Stopper;

/// Share one wake across the window's children and clear it before processing their messages.
#[derive(Clone)]
pub struct Wake {
    notify: Arc<dyn Fn() + Send + Sync>,
    pending: Arc<AtomicBool>,
    pub(super) close_ns: u64,
}

impl Wake {
    /// close_ns bounds the wait for exit after stdin closes.
    pub fn new(notify: Arc<dyn Fn() + Send + Sync>, close_ns: u64) -> Self {
        Self {
            notify,
            pending: Arc::default(),
            close_ns,
        }
    }

    pub fn begin_pass(&self) {
        self.pending.swap(false, Ordering::AcqRel);
    }

    pub fn request(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.notify)()
        }
    }
}

pub(super) const CAPTURE_BYTES: usize = 134_217_728;

pub(super) enum Output {
    Lines(usize),
    Capture(usize),
    Null,
}

pub(super) enum Message {
    Out(Secret),
    Error(Secret),
    Eof,
    ErrorEof,
    Failed,
    Written(io::Result<()>),
    Exit(Option<i32>),
    Barrier(mpsc::Sender<()>),
}

pub(crate) struct Process {
    program: Program,
    wake: Wake,
    rx: Receiver<Message>,
    input: Option<SyncSender<Secret>>,
    partial: Arc<AtomicBool>,
    writing: usize,
    pub eof: bool,
    pub error_eof: bool,
    pub exited: bool,
    pub code: Option<i32>,
}

/// What is ended with a process.
enum Program {
    Here(Group),
    Far(Arc<Mutex<Far>>),
}

/// The state of a program on a host.
enum Far {
    Starting,
    Running(Stopper),
    Ended,
}

#[derive(Clone)]
struct Sender {
    tx: SyncSender<Message>,
    wake: Wake,
}

impl Sender {
    fn send(&self, msg: Message) -> bool {
        if self.tx.send(msg).is_err() {
            return false;
        }
        self.wake.request();
        true
    }
}

impl Process {
    pub fn spawn(
        mut cmd: Command,
        input: bool,
        output: Output,
        errors: bool,
        token: &[u8],
        wake: &Wake,
    ) -> io::Result<Self> {
        let stream = |piped| if piped { Stdio::piped() } else { Stdio::null() };
        let capture = !matches!(output, Output::Null);
        cmd.stdin(stream(input))
            .stdout(stream(capture))
            .stderr(stream(errors));
        let (group, mut child) = Group::spawn(&mut cmd)?;
        drop(cmd);
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (tx, rx) = mpsc::sync_channel(32);
        let sender = Sender {
            tx,
            wake: wake.clone(),
        };
        let exit = sender.clone();
        group.reap(child, move |code| {
            exit.send(Message::Exit(code));
        })?;
        let mut process = Self {
            program: Program::Here(group),
            wake: wake.clone(),
            rx,
            input: None,
            partial: Arc::default(),
            writing: 0,
            eof: !capture,
            error_eof: !errors,
            exited: false,
            code: None,
        };
        if let Some(pipe) = stdin {
            let (tx, rx) = mpsc::sync_channel::<Secret>(1);
            process.input = Some(tx);
            let writer = sender.clone();
            thread::Builder::new().spawn(move || feed(pipe, rx, &writer))?;
        }
        let token = Arc::new(Secret(token.to_vec()));
        if let Some(pipe) = stderr {
            let redaction = token.clone();
            let errors = sender.clone();
            thread::Builder::new()
                .spawn(move || lines(pipe, &errors, None, &redaction.0, CAPTURE_BYTES))?;
        }
        if let Some(pipe) = stdout {
            let partial = process.partial.clone();
            thread::Builder::new().spawn(move || match output {
                Output::Lines(max) => lines(pipe, &sender, Some(&partial), &token.0, max),
                Output::Capture(max) => {
                    let mut data = Secret(Vec::with_capacity(max.min(65536)));
                    if pipe.take(max as u64).read_to_end(&mut data.0).is_err()
                        || data.0.len() >= max
                    {
                        sender.send(Message::Failed);
                    } else {
                        redact_key(&mut data.0, &token.0, 0);
                        sender.send(Message::Out(data));
                        sender.send(Message::Eof);
                    }
                }
                Output::Null => {}
            })?;
        }
        Ok(process)
    }

    /// Has the program on the host of the folder do `mode` with `order`. Its input follows the order.
    pub fn remote(
        folder: &str,
        mode: &str,
        order: &impl Serialize,
        input: bool,
        wake: &Wake,
    ) -> io::Result<Self> {
        let exec = crate::remote::server_program(folder, mode)?.keep_stdin();
        let order = Secret(serde_json::to_vec(order)?);
        let folder = PathBuf::from(folder);
        let (tx, rx) = mpsc::sync_channel(32);
        let sender = Sender {
            tx,
            wake: wake.clone(),
        };
        let (input_tx, input_rx) = mpsc::sync_channel::<Secret>(1);
        let partial = Arc::<AtomicBool>::default();
        let state = Arc::new(Mutex::new(Far::Starting));
        let process = Self {
            program: Program::Far(Arc::clone(&state)),
            wake: wake.clone(),
            rx,
            input: input.then_some(input_tx),
            partial: Arc::clone(&partial),
            writing: 0,
            eof: false,
            error_eof: false,
            exited: false,
            code: None,
        };
        thread::Builder::new().spawn(move || {
            let run = || -> io::Result<Option<i32>> {
                let exec = crate::remote::with_proxy(&folder.to_string_lossy(), exec);
                let mut running = winc_backend::remote::spawn(&folder, &exec)?;
                {
                    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                    if matches!(*state, Far::Ended) {
                        return Ok(None);
                    }
                    *state = Far::Running(running.stopper());
                }
                let errors = sender.clone();
                running.forward_stderr(move |bytes| {
                    errors.send(Message::Error(Secret(bytes.to_vec())));
                });
                let mut pipe = running.input();
                let writer = sender.clone();
                thread::Builder::new().spawn(move || {
                    let size = (order.0.len() as u32).to_le_bytes();
                    // A failure here is also met by the first line of the input.
                    let _ = pipe
                        .write_all(&size)
                        .and_then(|()| pipe.write_all(&order.0));
                    drop(order);
                    feed(pipe, input_rx, &writer)
                })?;
                lines(&mut running, &sender, Some(&partial), &[], CAPTURE_BYTES);
                if running.code().is_none() {
                    let text = "The connection to the host was lost.";
                    sender.send(Message::Error(Secret(text.into())));
                }
                Ok(running.code().flatten())
            };
            let code = run().unwrap_or_else(|e| {
                let text = crate::remote::sentence(&e.to_string());
                sender.send(Message::Written(Err(e)));
                sender.send(Message::Error(Secret(text.into_bytes())));
                sender.send(Message::Eof);
                None
            });
            sender.send(Message::ErrorEof);
            sender.send(Message::Exit(code));
        })?;
        Ok(process)
    }

    pub fn receive(&mut self) -> Option<Message> {
        let msg = self.rx.try_recv().ok()?;
        match msg {
            Message::Eof => self.eof = true,
            Message::ErrorEof => self.error_eof = true,
            Message::Exit(code) => {
                self.exited = true;
                self.code = code;
            }
            Message::Written(_) => self.writing = self.writing.saturating_sub(1),
            Message::Barrier(ref permit) => {
                let _ = permit.send(());
            }
            _ => {}
        }
        Some(msg)
    }

    pub fn write(&mut self, bytes: Vec<u8>) -> bool {
        if bytes.is_empty() {
            return true;
        }
        let bytes = Secret(bytes);
        let Some(input) = &self.input else {
            return false;
        };
        if input.try_send(bytes).is_err() {
            return false;
        }
        self.writing += 1;
        true
    }

    pub fn writing(&self) -> bool {
        self.writing != 0
    }

    pub fn close_stdin(&mut self) {
        self.input = None
    }

    pub fn partial(&self) -> bool {
        self.partial.load(Ordering::Acquire)
    }

    pub fn more(&self) {
        self.wake.request()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.close_stdin();
        match &self.program {
            Program::Here(group) => group.abort(),
            Program::Far(state) => {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Far::Running(stopper) = std::mem::replace(&mut *state, Far::Ended) {
                    stopper.stop()
                }
            }
        }
    }
}

/// Passes the input on until it ends, and reports each part.
fn feed(mut pipe: impl Write, input: Receiver<Secret>, sender: &Sender) {
    for bytes in input {
        let result = pipe.write_all(&bytes.0);
        let failed = result.is_err();
        drop(bytes);
        if !sender.send(Message::Written(result)) || failed {
            break;
        }
    }
}

fn lines(pipe: impl Read, sender: &Sender, partial: Option<&AtomicBool>, token: &[u8], max: usize) {
    let mut reader = BufReader::new(pipe);
    let mut line = Secret(Vec::new());
    loop {
        let buf = match reader.fill_buf() {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => &[],
        };
        let eof = buf.is_empty();
        let end = buf.iter().rposition(|&b| b == b'\n');
        let len = end.map_or(buf.len(), |n| n + 1);
        let incomplete = !eof && (end.is_none() || len < buf.len());
        if let Some(partial) = partial {
            partial.store(incomplete, Ordering::Release)
        }
        if line.0.len() + len > max
            && line.0.len() + buf.iter().position(|&b| b == b'\n').unwrap_or(len) > max
        {
            sender.send(Message::Failed);
            return;
        }
        line.0.extend_from_slice(&buf[..len]);
        reader.consume(len);
        if end.is_none() && !eof {
            continue;
        }
        if !line.0.is_empty() {
            redact_key(&mut line.0, token, 0);
            let large = line.0.len() > TURN_BYTES as usize / 32;
            let data = std::mem::take(&mut line);
            let msg = if partial.is_some() {
                Message::Out(data)
            } else {
                Message::Error(data)
            };
            if !sender.send(msg) {
                return;
            }
            // Wait until the consumer has taken a large block before reading another.
            if large {
                let (permit, resume) = mpsc::channel();
                if !sender.send(Message::Barrier(permit)) || resume.recv().is_err() {
                    return;
                }
            }
        }
        if eof {
            sender.send(if partial.is_some() {
                Message::Eof
            } else {
                Message::ErrorEof
            });
            return;
        }
    }
}
