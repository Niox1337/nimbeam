//! The side of the host for agents that go on without a connection.
//!
//! A program of its own, the keeper, holds the agent. The program of a connection only passes the
//! bytes between the two on.

#[cfg(windows)]
use super::serve::read_header;
use super::{
    call::Run,
    line::{DATA, END, ERROR, EXIT, FRAME, Line, STOP, write_frame},
    serve::{agent_command, header, standard_input},
};
use crate::{
    atomic_write, random_key,
    runtime::{Group, bridge::each_client},
};
use nimbeam_locale::t;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// How long an agent goes on without a connection.
const ALONE: Duration = Duration::from_secs(24 * 3600);
/// How long an agent goes on that has to end with its connection.
const PARTED: Duration = Duration::from_secs(5);
const REACH: Duration = Duration::from_secs(10);

/// An agent to keep on the host.
#[derive(Serialize, Deserialize)]
pub(super) struct Order {
    pub id: String,
    /// The installation of Nimbeam that the agent works for.
    pub owner: String,
    /// The folder with the data of Nimbeam on the host.
    pub data: String,
    /// Whether the agent ends when the connection is lost.
    pub ends: bool,
    pub run: Run,
}

/// How to reach a keeper.
#[derive(Serialize, Deserialize)]
struct Place {
    owner: String,
    port: u16,
    key: String,
}

impl Place {
    fn connect(&self) -> io::Result<TcpStream> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port))?;
        stream.set_nodelay(true)?;
        // Another program may have the port by now. Each side shows one half.
        let (own, other) = self.key.as_bytes().split_at(self.key.len() / 2);
        stream.write_all(own)?;
        let mut shown = vec![0; other.len()];
        stream.set_read_timeout(Some(REACH))?;
        stream.read_exact(&mut shown)?;
        stream.set_read_timeout(None)?;
        if shown != other {
            return Err(io::ErrorKind::ConnectionRefused.into());
        }
        Ok(stream)
    }

    fn stop(&self) -> io::Result<()> {
        let mut stream = self.connect()?;
        write_frame(&mut stream, STOP, &[])?;
        // The keeper ends the connection when it has heard this.
        stream.shutdown(Shutdown::Write)?;
        stream.set_read_timeout(Some(REACH))?;
        io::copy(&mut stream, &mut io::sink()).map(|_| ())
    }
}

fn folder(data: &str) -> PathBuf {
    Path::new(data).join("kept")
}

/// Ids are made of hexadecimal digits, so a file cannot be outside the folder.
fn file(data: &str, id: &str) -> io::Result<PathBuf> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(folder(data).join(id))
}

fn read_place(file: &Path) -> io::Result<Place> {
    Ok(serde_json::from_slice(&fs::read(file)?)?)
}

/// Ends the agents of an installation that it does not know any more, and forgets those that ended
/// by force.
pub(super) fn end_unknown(data: &str, owner: &str, known: &[String]) {
    for entry in fs::read_dir(folder(data)).into_iter().flatten().flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        let Ok(place) = file(data, &id).and_then(|file| read_place(&file)) else {
            continue;
        };
        let stopped = place.owner == owner && !known.contains(&id) && place.stop().is_ok();
        if stopped || TcpStream::connect((Ipv4Addr::LOCALHOST, place.port)).is_err() {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Starts a keeper with the order from the input and connects to it.
pub(super) fn start() -> io::Result<i32> {
    let order: Order = header()?;
    let (data, id) = (order.data.clone(), order.id.clone());
    if !file(&data, &id)?.exists() {
        launch_apart(order)?
    }
    attach(&data, &id)
}

/// Starts a keeper that outlives the connection.
fn launch(order: &Order, command: &mut Command) -> io::Result<()> {
    command
        .arg("keep")
        .current_dir(&order.data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn()?;
    let mut input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    write_header(&mut input, order)?;
    let mut out = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    out.read_exact(&mut [0])
}

fn write_header(out: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let text = serde_json::to_vec(value)?;
    out.write_all(&(text.len() as u32).to_le_bytes())?;
    out.write_all(&text)
}

#[cfg(unix)]
fn launch_apart(order: Order) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    let program = std::env::current_exe()?;
    let start = |command: &mut Command| {
        // SAFETY: The call is allowed between fork and exec. It gives the keeper its own session.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        launch(&order, command)
    };
    #[cfg(target_os = "linux")]
    if !order.ends && ends_at_logout() {
        // The services of a user go on after the logout only with lingering.
        let _ = Command::new("loginctl")
            .args(["--no-ask-password", "enable-linger"])
            .output();
        let mut scope = Command::new("systemd-run");
        scope
            .args(["--user", "--scope", "--quiet", "--"])
            .arg(&program);
        if start(&mut scope).is_ok() {
            return Ok(());
        }
    }
    start(&mut Command::new(program))
}

/// Whether the host ends all programs of this user at the logout.
#[cfg(target_os = "linux")]
fn ends_at_logout() -> bool {
    let asked = Command::new("busctl")
        .args([
            "get-property",
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "KillUserProcesses",
            "KillExcludeUsers",
            "KillOnlyUsers",
        ])
        .output();
    let answer = asked.map(|out| out.stdout).unwrap_or_default();
    let answer = String::from_utf8_lossy(&answer);
    let lines: Vec<_> = answer.lines().collect();
    let user = format!("\"{}\"", std::env::var("USER").unwrap_or_default());
    match lines[..] {
        ["b true", except, only] => {
            // Without a list of exceptions, root is the only one.
            let spared = except.contains(&user) || (except == "as 0" && user == "\"root\"");
            !spared && (only == "as 0" || only.contains(&user))
        }
        _ => false,
    }
}

/// The variable that tells the programs of a connection how to have a keeper started.
#[cfg(windows)]
const LAUNCHER: &str = "NIMBEAM_LAUNCHER";

/// Has the main program of the connection start the keeper. What the others start ends with them.
#[cfg(windows)]
fn launch_apart(order: Order) -> io::Result<()> {
    let launcher = std::env::var(LAUNCHER).unwrap_or_default();
    let (port, key) = launcher.split_once(' ').unwrap_or_default();
    let port: u16 = port.parse().map_err(io::Error::other)?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.write_all(key.as_bytes())?;
    let own = std::env::vars_os().filter(|(name, _)| name != LAUNCHER);
    let own =
        own.filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
    write_header(&mut stream, &(order, own.collect::<Vec<_>>()))?;
    stream.read_exact(&mut [0])
}

/// Starts keepers for the programs of this connection.
#[cfg(windows)]
pub(super) fn serve_launches() -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    let (input, output, errors) = (io::stdin(), io::stdout(), io::stderr());
    for handle in [
        input.as_raw_handle(),
        output.as_raw_handle(),
        errors.as_raw_handle(),
    ] {
        // The connection ends only when no other program holds these.
        // SAFETY: The call only changes a flag of a handle of this program.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let key = random_key()?;
    let port = listener.local_addr()?.port();
    // SAFETY: The program has a single thread here.
    unsafe { std::env::set_var(LAUNCHER, format!("{port} {key}")) };
    thread::Builder::new().spawn(move || {
        each_client(&listener, |stream| {
            let _ = launch_for(stream, &key);
        })
    })?;
    Ok(())
}

#[cfg(windows)]
fn launch_for(mut stream: TcpStream, key: &str) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};
    stream.set_read_timeout(Some(REACH))?;
    let mut shown = vec![0; key.len()];
    stream.read_exact(&mut shown)?;
    if shown != key.as_bytes() {
        return Ok(());
    }
    let (order, variables): (Order, Vec<(String, String)>) = read_header(&mut stream)?;
    let program = std::env::current_exe()?;
    let start = |flags| {
        let mut command = Command::new(&program);
        command
            .env_clear()
            .envs(variables.iter().map(|(name, value)| (name, value)))
            .creation_flags(CREATE_NO_WINDOW | flags);
        launch(&order, &mut command)
    };
    // Some servers do not allow programs to leave their job.
    match start(CREATE_BREAKAWAY_FROM_JOB) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => start(0)?,
        result => result?,
    }
    stream.write_all(&[1])
}

/// Passes the bytes of a connection on to a keeper and back.
pub(super) fn attach(data: &str, id: &str) -> io::Result<i32> {
    let gone = |_| io::Error::other(t!("The agent has ended without a connection."));
    let mut stream = read_place(&file(data, id)?)
        .map_err(gone)?
        .connect()
        .map_err(gone)?;
    let (mut input, mut to) = (standard_input()?, stream.try_clone()?);
    thread::Builder::new().spawn(move || {
        let mut part = vec![0; FRAME];
        loop {
            match input.read(&mut part) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Ok(count @ 1..) if to.write_all(&part[..count]).is_ok() => {}
                _ => break,
            }
        }
    })?;
    let mut out = io::stdout();
    let mut part = vec![0; FRAME];
    loop {
        match stream.read(&mut part) {
            Ok(0) | Err(_) => return Ok(0),
            Ok(count) => {
                out.write_all(&part[..count])?;
                out.flush()?
            }
        }
    }
}

/// The program that holds an agent until it has ended and the computer knows that.
pub(super) fn keep() -> io::Result<i32> {
    let order: Order = header()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let place = Place {
        owner: order.owner,
        port: listener.local_addr()?.port(),
        key: random_key()?,
    };
    let (events, heard) = mpsc::channel();
    let keeper = Arc::new(Keeper {
        line: Line::default(),
        key: place.key.clone(),
        alone: if order.ends { PARTED } else { ALONE },
        events,
        connection: Mutex::new((None, Instant::now())),
    });
    let (input, orders) = mpsc::channel();
    let taker = keeper.clone();
    thread::Builder::new().spawn(move || {
        each_client(&listener, |stream| {
            let (keeper, input) = (taker.clone(), input.clone());
            let _ = thread::Builder::new().spawn(move || keeper.serve(stream, &input));
        })
    })?;
    let known = file(&order.data, &order.id)?;
    fs::create_dir_all(folder(&order.data))?;
    let text = serde_json::to_vec(&place)?;
    // Only one program can keep an agent.
    atomic_write(&known.to_string_lossy(), &text, || Ok(true), true)?;
    let _known = Forget(known);
    let mut out = io::stdout();
    out.write_all(&[1])?;
    out.flush()?;
    keeper.run(order.run, orders, &heard)?;
    Ok(0)
}

/// Removes a file when dropped.
struct Forget(PathBuf);

impl Drop for Forget {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

enum Event {
    Stop,
    Ended(Option<i32>),
    /// One of the two outputs has ended.
    Drained,
}

struct Keeper {
    line: Line,
    key: String,
    alone: Duration,
    events: Sender<Event>,
    /// The connection in use, or when the last one ended.
    connection: Mutex<(Option<TcpStream>, Instant)>,
}

impl Keeper {
    /// Serves a connection that shows the key.
    fn serve(&self, mut stream: TcpStream, input: &Sender<(u8, Vec<u8>)>) {
        let (other, own) = self.key.as_bytes().split_at(self.key.len() / 2);
        let mut shown = vec![0; other.len()];
        let known = stream.set_read_timeout(Some(REACH)).is_ok()
            && stream.read_exact(&mut shown).is_ok()
            && shown == other
            && stream.write_all(own).is_ok()
            && stream.set_read_timeout(None).is_ok()
            && stream.set_nodelay(true).is_ok();
        let (Ok(out), Ok(copy), true) = (stream.try_clone(), stream.try_clone(), known) else {
            return;
        };
        let connection = || {
            self.connection
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        let link = {
            let mut connection = connection();
            if let Some(before) = connection.0.replace(copy) {
                let _ = before.shutdown(Shutdown::Both);
            }
            self.line.begin()
        };
        thread::scope(|scope| {
            scope.spawn(|| self.line.write(link, out));
            let take = |kind, data| {
                if kind == STOP {
                    let _ = self.events.send(Event::Stop);
                }
                let _ = input.send((kind, data));
            };
            while self.line.read(link, &mut stream, take).is_ok() {}
            let _ = stream.shutdown(Shutdown::Both);
            let mut connection = connection();
            if self.line.leave(link) {
                *connection = (None, Instant::now())
            }
        })
    }

    fn lonely(&self) -> bool {
        let connection = self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        connection.0.is_none() && connection.1.elapsed() > self.alone
    }

    fn run(
        self: &Arc<Self>,
        run: Run,
        orders: Receiver<(u8, Vec<u8>)>,
        heard: &Receiver<Event>,
    ) -> io::Result<()> {
        let mut files = Vec::new();
        let started = agent_command(run, &mut files).and_then(|(mut command, name)| {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            Group::spawn(&mut command).map_err(|e| super::serve::not_started(e, Some(name)))
        });
        let (group, mut child) = match started {
            Ok(started) => started,
            Err(e) => {
                self.line.push(ERROR, e.to_string().as_bytes());
                self.line.push(EXIT, &1i32.to_le_bytes());
                self.rest(heard);
                return Ok(());
            }
        };
        let pipes: [(u8, Option<Box<dyn Read + Send>>); 2] = [
            (DATA, child.stdout.take().map(|p| Box::new(p) as _)),
            (ERROR, child.stderr.take().map(|p| Box::new(p) as _)),
        ];
        for (kind, pipe) in pipes {
            let (keeper, mut pipe) = (self.clone(), pipe.ok_or(io::ErrorKind::BrokenPipe)?);
            thread::Builder::new().spawn(move || {
                let mut part = vec![0; FRAME];
                while let Ok(count @ 1..) = pipe.read(&mut part) {
                    keeper.line.push_paced(kind, &part[..count])
                }
                if kind == DATA {
                    keeper.line.push(END, &[])
                }
                let _ = keeper.events.send(Event::Drained);
            })?;
        }
        let mut pipe = child.stdin.take();
        let ended = self.events.clone();
        group.reap(child, move |code| _ = ended.send(Event::Ended(code)))?;
        thread::Builder::new().spawn(move || {
            for (kind, data) in orders {
                if kind == END || pipe.as_mut().is_some_and(|to| to.write_all(&data).is_err()) {
                    pipe = None
                }
            }
        })?;
        let (mut code, mut outputs) = (None, 2);
        while code.is_none() || outputs > 0 {
            let limit = if code.is_some() { 1 } else { 60 };
            match heard.recv_timeout(self.alone.min(Duration::from_secs(limit))) {
                Ok(Event::Ended(with)) => code = Some(with),
                Ok(Event::Drained) => outputs -= 1,
                Err(RecvTimeoutError::Timeout) if !self.lonely() => {
                    // A program that the agent has left behind may still hold the output.
                    if code.is_some() && !self.line.is_full() {
                        break;
                    }
                }
                _ => {
                    group.abort();
                    return Ok(());
                }
            }
        }
        let code = code
            .flatten()
            .map_or(Vec::new(), |code| code.to_le_bytes().to_vec());
        self.line.push(EXIT, &code);
        self.rest(heard);
        Ok(())
    }

    /// Waits until the computer knows everything.
    fn rest(&self, heard: &Receiver<Event>) {
        while !self.lonely()
            && !self.line.is_empty(Duration::from_secs(1))
            && !matches!(heard.try_recv(), Ok(Event::Stop))
        {}
    }
}
