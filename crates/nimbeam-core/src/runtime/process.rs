use super::{
    group::Group,
    keys::{Secret, redact_key},
    player::TURN_BYTES,
};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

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

pub(super) struct Process {
    group: Group,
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
            group,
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
        if let Some(mut pipe) = stdin {
            let (tx, rx) = mpsc::sync_channel::<Secret>(1);
            process.input = Some(tx);
            let writer = sender.clone();
            thread::Builder::new().spawn(move || {
                for bytes in rx {
                    let result = pipe.write_all(&bytes.0);
                    let failed = result.is_err();
                    drop(bytes);
                    if !writer.send(Message::Written(result)) || failed {
                        break;
                    }
                }
            })?;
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
        self.group.abort();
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
