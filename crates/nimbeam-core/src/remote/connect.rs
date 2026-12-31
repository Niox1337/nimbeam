use super::{
    Host,
    askpass::{Listener, SshQuestion},
    call::{Call, ask},
    forget,
    gate::open_gate,
    held::{CONNECTED, await_stops, kept, owner},
    hosts, sentence,
};
use nimbeam_locale::{mark, t};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};
use winc_backend::{
    Target,
    remote::{self, Abort, ConnectError, Connecting, Connection, Deploy, Program, Ssh, Stage},
};

/// Where the program is stored on hosts.
const FOLDER: &str = "~/.nimbeam/server";

pub enum DialEvent {
    /// What is being done now.
    Stage(&'static str),
    Question(SshQuestion),
    Done(Result<(), String>),
}

/// A connection that is being made. Dropping it gives up.
pub struct Dial {
    events: Receiver<DialEvent>,
    abort: Option<Abort>,
}

impl Dial {
    pub fn poll(&mut self) -> Option<DialEvent> {
        match self.events.try_recv() {
            Ok(event) => {
                if matches!(event, DialEvent::Done(_)) {
                    self.abort = None
                }
                Some(event)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(DialEvent::Done(Err(t!("The connection failed.").into())))
            }
        }
    }
}

impl Drop for Dial {
    fn drop(&mut self) {
        if let Some(abort) = &self.abort {
            abort.abort()
        }
    }
}

/// Connects to a host. `names` are the variables that the MCP servers of the user need. `notify` is
/// called for each event and when the connection ends.
pub fn dial(
    target: Target,
    names: Vec<String>,
    notify: Arc<dyn Fn() + Send + Sync>,
) -> io::Result<Dial> {
    let (tx, events) = mpsc::channel();
    let abort = Abort::default();
    let given_up = abort.clone();
    std::thread::Builder::new().spawn(move || {
        let wake = Arc::clone(&notify);
        let send = move |event| {
            let _ = tx.send(event);
            wake()
        };
        let result = connect(&target, names, &given_up, send.clone(), notify);
        send(DialEvent::Done(result))
    })?;
    Ok(Dial {
        events,
        abort: Some(abort),
    })
}

fn connect(
    target: &Target,
    names: Vec<String>,
    abort: &Abort,
    send: impl Fn(DialEvent) + Clone + Send + 'static,
    notify: Arc<dyn Fn() + Send + Sync>,
) -> Result<(), String> {
    let programs = programs();
    if programs.is_empty() {
        return Err(t!("This copy of Nimbeam holds no program for hosts.").into());
    }
    let deploy = Deploy {
        compression: false,
        dir: FOLDER.into(),
        programs,
    };
    let _connecting = Connecting::begin(target);
    let text = |e: io::Error| e.to_string();
    let options = Ssh::filling(target);
    let mut command = deploy.ssh_command(target, options).map_err(text)?;
    let questions = send.clone();
    let listener = Listener::start(move |q| questions(DialEvent::Question(q))).map_err(text)?;
    listener.prepare(&mut command).map_err(text)?;
    let report = |stage| {
        send(DialEvent::Stage(match stage {
            Stage::Fetching | Stage::Uploading => mark!("Copying the Nimbeam program"),
            Stage::Checking | Stage::Starting => mark!("Starting"),
        }))
    };
    let mut connection = Connection::deploy_reporting(command, &deploy, abort, &report);
    if let Err(ConnectError::Windows(shell)) = connection {
        listener.repeat();
        let mut command = deploy.windows_ssh_command(target, options).map_err(text)?;
        listener.prepare(&mut command).map_err(text)?;
        connection = Connection::deploy_windows(command, &deploy, shell, abort, &report)
    }
    let connection = connection.map_err(|e| match e {
        ConnectError::Unsupported(system) => {
            t!("Nimbeam has no program for {system} hosts.", system)
        }
        // macOS answers this way for an application that may not use the local network.
        ConnectError::Failed(text)
            if cfg!(target_os = "macos") && text.contains("No route to host") =>
        {
            let hint =
                t!("macOS may block it. See System Settings, Privacy & Security, Local Network.");
            format!("{}\n{hint}", text.trim())
        }
        ConnectError::Failed(text) if !text.trim().is_empty() => text.trim().into(),
        ConnectError::Failed(_) => t!("Connection failed.").into(),
        ConnectError::Aborted => t!("Cancelled.").into(),
        ConnectError::Windows(_) => t!("The remote host runs Windows.").into(),
        ConnectError::TimedOut => t!("Installing the server program timed out.").into(),
        ConnectError::Fetch(mut reason) => {
            if !reason.ends_with(['.', '\n']) {
                reason.push('.')
            }
            t!("Cannot get the server program: {reason}", reason)
        }
        ConnectError::Io(e) => sentence(&e.to_string()),
    })?;
    drop(listener);
    let ended = target.clone();
    connection.on_close(move || {
        if !remote::is_connected(&ended) {
            forget(&ended)
        }
        notify()
    });
    forget(target);
    remote::register(target.clone(), connection);
    send(DialEvent::Stage(mark!("Reading the environment")));
    let gate = open_gate(target).ok();
    loop {
        let told = kept();
        let call = Call::Host {
            names: names.clone(),
            owner: owner(),
            kept: told.clone(),
        };
        let mut host: Host = ask(target, &Host::default(), "", &call).map_err(|e| {
            remote::disconnect(target);
            e.to_string()
        })?;
        host.ready = true;
        host.gate.clone_from(&gate);
        let mut hosts = hosts();
        let now = kept();
        // The host has to end an agent that was stopped in the meantime.
        if told.iter().all(|id| now.contains(id)) {
            hosts
                .get_or_insert_default()
                .insert(target.clone(), Arc::new(host));
            break;
        }
    }
    if !remote::is_connected(target) {
        forget(target)
    }
    CONNECTED.notify_all();
    Ok(())
}

/// Ends the connection and everything that runs over it.
pub fn hang_up(target: &Target) {
    remote::disconnect(target);
    forget(target)
}

pub fn hang_up_all() {
    await_stops();
    remote::disconnect_all();
    *hosts() = None
}

/// The agent of the login shell, which holds the keys of the user.
pub fn use_key_agent(environment: &crate::Environment) {
    remote::set_agent_socket(environment.login("SSH_AUTH_SOCK").map(Into::into))
}

/// The programs for hosts that come with the application, by system.
fn programs() -> Vec<Program> {
    let folder = std::env::var_os("NIMBEAM_SERVERS")
        .map(PathBuf::from)
        .or_else(|| {
            let exe = crate::own_program().ok()?.canonicalize().ok()?;
            let dir = exe.parent()?;
            let bundled = dir.parent()?.join("Resources/servers");
            Some(if bundled.is_dir() {
                bundled
            } else {
                dir.join("servers")
            })
        });
    let files = folder.and_then(|f| std::fs::read_dir(f).ok());
    files
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            let content = std::fs::read(file.path()).ok()?;
            let (system, content) = match name.strip_suffix(".zst") {
                Some(system) => (system.into(), zstd::decode_all(&*content).ok()?),
                None => (name, content),
            };
            let digest = blake3::hash(&content).to_hex().to_string();
            let program = Program::with_content(system, digest, content);
            // Windows on ARM runs programs for x86_64 too.
            let arm = (program.system == "Windows-x86_64").then(|| Program {
                system: "Windows-aarch64".into(),
                ..program.clone()
            });
            Some([Some(program), arm])
        })
        .flatten()
        .flatten()
        .collect()
}

/// The hosts named in the SSH settings of the user.
pub fn configured_hosts() -> Vec<String> {
    let home = crate::runtime::locate::home_dir().unwrap_or_default();
    let text = std::fs::read_to_string(format!("{home}/.ssh/config")).unwrap_or_default();
    read_hosts(&text)
}

fn read_hosts(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut section = 0;
    for line in text.lines() {
        let line = line.trim().replacen('=', " ", 1);
        let mut words = line.split_whitespace();
        match words
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "host" => section = found.len(),
            "match" => {
                section = found.len();
                continue;
            }
            // Git servers offer no shell.
            "user" if words.next() == Some("git") => {
                found.truncate(section);
                continue;
            }
            _ => continue,
        }
        for name in words.map(|w| w.trim_matches('"')) {
            if !name.contains(['*', '?', '!', '#'])
                && Target::new(name).is_some()
                && !found.iter().any(|f| f == name)
            {
                found.push(name.into())
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_not_offered_as_hosts() {
        let text = "Host dev\n  HostName 10.0.0.2\nHost forge\n  User git\nhost = box *.corp !x dev\nHost *\nMatch host y\n";
        assert_eq!(read_hosts(text), ["dev", "box"])
    }
}
