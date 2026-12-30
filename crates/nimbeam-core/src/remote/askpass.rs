//! Answers the questions of `ssh`. It starts this application as its password program,
//! which passes each question to the open window.

use crate::runtime::Secret;
use serde::{Deserialize, Serialize};
use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    process::Command,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const VARIABLE: &str = "NIMBEAM_ASKPASS";
const LIMIT: u64 = 65536;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestionKind {
    /// A password or passphrase.
    Secret,
    /// Yes or no.
    Confirm,
    /// Nothing to enter, such as a security key that waits for a touch.
    Notice,
}

#[derive(Serialize, Deserialize)]
struct Asked {
    token: String,
    text: String,
    kind: QuestionKind,
}

/// A question of `ssh`. Dropping it without an answer cancels the login.
pub struct SshQuestion {
    pub text: String,
    pub kind: QuestionKind,
    stream: TcpStream,
    given: Given,
}

/// The passwords of this login by their questions.
type Given = Arc<Mutex<Vec<(String, Secret)>>>;

fn lock(given: &Given) -> MutexGuard<'_, Vec<(String, Secret)>> {
    given.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SshQuestion {
    pub fn answer(mut self, text: &str) {
        let line = Secret(format!("{text}\n").into_bytes());
        let _ = self.stream.write_all(&line.0);
        if self.kind == QuestionKind::Secret {
            let mut given = lock(&self.given);
            given.retain(|(question, _)| *question != self.text);
            given.push((self.text, line))
        }
    }
}

pub(super) struct Listener {
    port: u16,
    token: String,
    closed: Arc<AtomicBool>,
    again: Arc<AtomicBool>,
}

impl Listener {
    pub fn start(ask: impl Fn(SshQuestion) + Send + 'static) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let token = crate::random_key()?;
        let (expected, closed) = (token.clone(), Arc::new(AtomicBool::new(false)));
        let ended = Arc::clone(&closed);
        let again = Arc::new(AtomicBool::new(false));
        let (repeated, given) = (Arc::clone(&again), Given::default());
        std::thread::Builder::new().spawn(move || {
            for stream in listener.incoming() {
                if ended.load(Ordering::Acquire) {
                    break;
                }
                let question = stream.ok().and_then(|s| read(s, &expected, &given));
                let Some(mut question) = question else {
                    continue;
                };
                if repeated.load(Ordering::Acquire) {
                    let mut given = lock(&given);
                    let known = given.iter().position(|(text, _)| *text == question.text);
                    if let Some(i) = known {
                        let (_, line) = given.remove(i);
                        let _ = question.stream.write_all(&line.0);
                        continue;
                    }
                }
                ask(question)
            }
        })?;
        Ok(Self {
            port,
            token,
            closed,
            again,
        })
    }

    /// Uses each password once more, for a second login to the same host.
    pub fn repeat(&self) {
        self.again.store(true, Ordering::Release)
    }

    /// Makes `ssh` start this application for its questions.
    pub fn prepare(&self, command: &mut Command) -> io::Result<()> {
        command
            .env("SSH_ASKPASS", crate::own_program()?)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env(VARIABLE, format!("{}:{}", self.port, self.token));
        winc_backend::remote::set_askpass_display(command);
        Ok(())
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

fn read(stream: TcpStream, token: &str, given: &Given) -> Option<SshQuestion> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut line = String::new();
    BufReader::new((&stream).take(LIMIT))
        .read_line(&mut line)
        .ok()?;
    let asked: Asked = serde_json::from_str(&line).ok()?;
    let same = blake3::hash(asked.token.as_bytes()) == blake3::hash(token.as_bytes());
    same.then_some(SshQuestion {
        text: asked.text,
        kind: asked.kind,
        stream,
        given: Arc::clone(given),
    })
}

/// The kind of a question. Only the question about an unknown host names its answers.
fn kind(text: &str, hint: &str) -> QuestionKind {
    match hint {
        "none" => QuestionKind::Notice,
        "confirm" => QuestionKind::Confirm,
        _ if text.contains("(yes/no") => QuestionKind::Confirm,
        _ => QuestionKind::Secret,
    }
}

/// Runs as the password program of `ssh` when it was started as one. Returns the exit code.
pub fn run_if_askpass() -> Option<u8> {
    let address = env::var(VARIABLE).ok()?;
    let run = || -> io::Result<()> {
        let (port, token) = address.split_once(':').ok_or(io::ErrorKind::InvalidInput)?;
        let port: u16 = port.parse().map_err(io::Error::other)?;
        let text = env::args().nth(1).unwrap_or_default();
        let hint = env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        let mut line = serde_json::to_string(&Asked {
            token: token.into(),
            kind: kind(&text, &hint),
            text,
        })?;
        line.push('\n');
        stream.write_all(line.as_bytes())?;
        let mut answer = Vec::new();
        stream.take(LIMIT).read_to_end(&mut answer)?;
        if answer.is_empty() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        io::stdout().write_all(&answer)
    };
    Some(u8::from(run().is_err()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_need_the_token_and_a_second_login_repeats_the_password_once() {
        let (tx, rx) = std::sync::mpsc::channel();
        let listener = Listener::start(move |q| tx.send(q).unwrap()).unwrap();
        let ask = |token: &str| {
            let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, listener.port)).unwrap();
            let asked = Asked {
                token: token.into(),
                text: "Password:".into(),
                kind: kind("Password:", ""),
            };
            writeln!(s, "{}", serde_json::to_string(&asked).unwrap()).unwrap();
            s
        };
        let mut refused = ask("wrong");
        let mut text = String::new();
        refused.read_to_string(&mut text).unwrap();
        assert!(text.is_empty());
        let mut asked = ask(&listener.token);
        let question = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(question.kind, QuestionKind::Secret);
        question.answer("right");
        asked.read_to_string(&mut text).unwrap();
        assert_eq!(text, "right\n");
        listener.repeat();
        text.clear();
        ask(&listener.token).read_to_string(&mut text).unwrap();
        assert_eq!(text, "right\n");
        assert!(rx.try_recv().is_err());
        let _again = ask(&listener.token);
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok())
    }
}
