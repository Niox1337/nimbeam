//! The side of this computer for agents on hosts that go on without a connection.

use super::{
    call::{Run, server_program, with_proxy},
    host_of, hosts, is_connected,
    keep::Order,
    known,
    line::{DATA, END, ERROR, EXIT, FRAME, Line, STOP},
};
use crate::{data_dir, random_key, write_whole};
use nimbeam_locale::t;
use std::{
    collections::HashMap,
    io::{self, ErrorKind, Read, Write},
    path::Path,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use winc_backend::{
    Target,
    remote::{self, Running},
};

/// Told after each new connection, together with the lock of the hosts.
pub(super) static CONNECTED: Condvar = Condvar::new();

/// The agents on hosts, by their ids.
static AGENTS: Mutex<Option<HashMap<String, Arc<Held>>>> = Mutex::new(None);

/// Whether new agents end when the connection to their host is lost.
static ENDS: AtomicBool = AtomicBool::new(false);

/// Chooses whether agents started from now on end when the connection to their host is lost.
pub fn end_with_connection(ends: bool) {
    ENDS.store(ends, Ordering::Relaxed)
}

fn agents() -> MutexGuard<'static, Option<HashMap<String, Arc<Held>>>> {
    AGENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An agent on a host.
pub(crate) struct Held {
    id: String,
    target: Target,
    line: Arc<Line>,
    ends: bool,
    stopped: AtomicBool,
    parted: AtomicBool,
}

impl Held {
    pub fn is_parted(&self) -> bool {
        self.parted.load(Ordering::Acquire)
    }

    /// Ends the agent, or has the next connection do it.
    pub fn stop(&self) {
        self.line.push(STOP, &[]);
        let _hosts = hosts();
        self.stopped.store(true, Ordering::Release);
        CONNECTED.notify_all()
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

/// The ids of the agents that go on.
pub(super) fn kept() -> Vec<String> {
    let agents = agents();
    let all = agents
        .iter()
        .flatten()
        .filter(|(_, held)| !held.is_stopped());
    all.map(|(id, _)| id.clone()).collect()
}

/// The hosts with agents that wait for a new connection.
pub fn parted_hosts() -> Vec<Target> {
    let agents = agents();
    let mut hosts: Vec<Target> = Vec::new();
    for held in agents.iter().flat_map(HashMap::values) {
        if held.is_parted() && !held.is_stopped() && !hosts.contains(&held.target) {
            hosts.push(held.target.clone())
        }
    }
    hosts
}

/// Gives the hosts a moment to hear which agents have to end.
pub(super) fn await_stops() {
    let until = Instant::now() + Duration::from_secs(2);
    let waits = |held: &Arc<Held>| held.is_stopped() && !held.is_parted();
    while agents().iter().flat_map(HashMap::values).any(waits) && Instant::now() < until {
        thread::sleep(Duration::from_millis(5))
    }
}

/// The name of this installation on hosts.
pub(super) fn owner() -> String {
    static OWNER: OnceLock<String> = OnceLock::new();
    let make = || {
        let file = format!("{}/owner", data_dir());
        let kept = std::fs::read_to_string(&file).unwrap_or_default();
        if !kept.is_empty() {
            return kept;
        }
        let new = random_key().unwrap_or_default();
        let _ = write_whole(&file, &new);
        new
    };
    OWNER.get_or_init(make).clone()
}

type Errors = Box<dyn FnMut(&[u8]) + Send>;

/// The output of an agent on a host. It goes on where it was after a lost connection.
pub(crate) struct Output {
    held: Arc<Held>,
    folder: String,
    order: Vec<u8>,
    /// The connection in use, with its number on the line.
    running: Option<(Running, u64)>,
    /// Whether the host has answered in this connection, and whether it ever has.
    met: bool,
    known: bool,
    part: Vec<u8>,
    taken: usize,
    /// Whether the output has ended, and whether the agent has.
    ended: bool,
    exited: bool,
    code: Option<i32>,
    /// Why the agent is out of reach for good.
    problem: String,
    errors: Errors,
    changed: Box<dyn Fn() + Send>,
}

/// The input of an agent on a host.
pub(crate) struct Input(Arc<Line>);

impl Write for Input {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let part = &bytes[..bytes.len().min(FRAME)];
        self.0.push(DATA, part);
        Ok(part.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.0.push(END, &[])
    }
}

/// Prepares an agent on the host of the folder. `changed` is called when it loses its connection or
/// has one again.
pub(crate) fn hold(
    folder: &str,
    run: Run,
    errors: impl FnMut(&[u8]) + Send + 'static,
    changed: impl Fn() + Send + 'static,
) -> io::Result<Output> {
    let target = host_of(folder).ok_or(io::ErrorKind::InvalidInput)?;
    let id = random_key()?;
    let data = known(&target).map(|host| host.data.clone());
    let ends = ENDS.load(Ordering::Relaxed);
    let order = Order {
        id: id.clone(),
        owner: owner(),
        data: data.unwrap_or_default(),
        ends,
        run,
    };
    let text = serde_json::to_vec(&order)?;
    let mut order = (text.len() as u32).to_le_bytes().to_vec();
    order.extend(text);
    let held = Arc::new(Held {
        id: id.clone(),
        target,
        line: Arc::default(),
        ends,
        stopped: AtomicBool::new(false),
        parted: AtomicBool::new(false),
    });
    agents().get_or_insert_default().insert(id, held.clone());
    Ok(Output {
        held,
        folder: folder.into(),
        order,
        running: None,
        met: false,
        known: false,
        part: Vec::new(),
        taken: 0,
        ended: false,
        exited: false,
        code: None,
        problem: String::new(),
        errors: Box::new(errors),
        changed: Box::new(changed),
    })
}

impl Output {
    pub fn held(&self) -> Arc<Held> {
        self.held.clone()
    }

    pub fn input(&self) -> Input {
        Input(self.held.line.clone())
    }

    /// Starts the agent, or connects to it again.
    pub fn connect(&mut self) -> io::Result<()> {
        let folder = Path::new(&self.folder);
        let (mode, order) = if self.known {
            ("attach", Vec::new())
        } else {
            ("run", self.order.clone())
        };
        let mut exec = server_program(&self.folder, mode)?.keep_stdin();
        // The folder of the project may be gone by now.
        let root = winc_backend::virtual_path(&self.held.target, b"/");
        let mut place = folder;
        if self.known {
            let data = known(&self.held.target).map(|host| host.data.clone());
            exec = exec.arg(data.unwrap_or_default()).arg(&self.held.id);
            place = &root
        }
        let running = remote::spawn(place, &with_proxy(&self.folder, exec))?;
        let line = self.held.line.clone();
        let link = line.begin();
        let mut input = running.input();
        thread::Builder::new().spawn(move || {
            // The reading side meets a failure too.
            let _ = input
                .write_all(&order)
                .and_then(|()| line.write(link, input));
        })?;
        self.met = false;
        self.running = Some((running, link));
        Ok(())
    }

    /// Hears the next frame of the connection.
    fn hear(&mut self) -> io::Result<()> {
        let (running, link) = self.running.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        let mut heard = None;
        let line = &self.held.line;
        line.read(*link, running, |kind, data| heard = Some((kind, data)))?;
        if !self.met {
            (self.met, self.known) = (true, true);
            self.order = Vec::new();
            self.part_with(false)
        }
        match heard {
            Some((DATA, data)) => (self.part, self.taken) = (data, 0),
            Some((ERROR, data)) => match std::str::from_utf8(&data) {
                Ok(text) if text.len() < 400 => {
                    (self.errors)(nimbeam_locale::retell(text).as_bytes())
                }
                _ => (self.errors)(&data),
            },
            Some((END, _)) => self.ended = true,
            Some((EXIT, code)) => {
                (self.ended, self.exited) = (true, true);
                self.code = code.try_into().ok().map(i32::from_le_bytes)
            }
            _ => {}
        }
        Ok(())
    }

    fn part_with(&self, parted: bool) {
        if self.held.parted.swap(parted, Ordering::AcqRel) != parted {
            (self.changed)()
        }
    }

    /// Finds out why the connection has ended and waits for another one.
    fn resume(&mut self, error: io::Error) -> io::Result<()> {
        let Some((running, link)) = self.running.take() else {
            return Err(io::ErrorKind::NotConnected.into());
        };
        self.held.line.leave(link);
        // The host ends the program of the connection only when it cannot serve the agent.
        if running.code().is_some() && (!self.met || self.held.is_stopped()) {
            self.problem = String::from_utf8_lossy(running.stderr()).trim().into();
            return Err(error);
        }
        let lost = matches!(
            error.kind(),
            ErrorKind::BrokenPipe | ErrorKind::NotConnected
        );
        if !lost && !self.met {
            self.problem = error.to_string();
            return Err(error);
        }
        drop(running);
        if self.held.ends {
            self.problem = t!("The connection was lost and the agent has ended.").into();
            return Err(error);
        }
        loop {
            let stopped = self.held.is_stopped();
            if is_connected(&self.held.target) && self.connect().is_ok() {
                return Ok(());
            }
            // The next connection ends an agent that was stopped before it.
            if stopped {
                return Err(error);
            }
            self.part_with(true);
            let hosts = hosts();
            let host = hosts.as_ref().and_then(|all| all.get(&self.held.target));
            // Another connection may have come before the lock.
            let limit = if host.is_some_and(|host| host.ready) {
                100
            } else {
                5000
            };
            if !self.held.is_stopped() {
                let _ = CONNECTED.wait_timeout(hosts, Duration::from_millis(limit));
            }
        }
    }

    /// Waits for the end of the agent. Returns its exit code and why it is out of reach, if it is.
    pub fn finish(mut self) -> (Option<i32>, String) {
        // The keeper ends the connection once it knows that the exit code has arrived.
        while self.running.is_some() {
            if let Err(e) = self.hear()
                && (self.exited || self.resume(e).is_err())
            {
                break;
            }
        }
        (self.code, std::mem::take(&mut self.problem))
    }
}

impl Read for Output {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.taken == self.part.len() {
            if self.ended {
                return Ok(0);
            }
            if let Err(e) = self.hear() {
                self.resume(e)?
            }
        }
        let count = (&self.part[self.taken..]).read(out)?;
        self.taken += count;
        Ok(count)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some((_, link)) = self.running.take() {
            self.held.line.leave(link);
        }
        if let Some(agents) = agents().as_mut() {
            agents.remove(&self.held.id);
        }
    }
}
