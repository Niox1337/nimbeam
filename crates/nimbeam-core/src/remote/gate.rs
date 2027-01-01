//! Lets agents on a host reach the tools of Nimbeam, and the proxy of this computer if the user
//! shares it with that host.
//!
//! Programs connect to a port of the host. For each of them the host sends a byte, and this
//! computer answers with a connection to a second port. The two are then joined.

use super::{call::carried, known, serve::standard_input};
use crate::{
    data_dir, random_key,
    runtime::bridge::{bridge, bridge_address, each_client, join},
};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};
use winc_backend::{
    Target,
    remote::{self, Exec},
};

const KEY_BYTES: usize = 64;
/// Comes before the key when a terminal on the host asks for the variables of the proxy.
const ASK: u8 = b'?';
/// How long a terminal waits for them.
const ANSWER: Duration = Duration::from_secs(5);

/// The key and the two ports of a gate.
#[derive(Clone, Debug)]
pub(super) struct Gate {
    key: String,
    ports: [u8; 4],
}

impl Gate {
    /// The port on the host for the programs there.
    pub(super) fn programs(&self) -> u16 {
        port(&self.ports)
    }

    /// The address of the proxy for programs there.
    pub(super) fn proxy(&self) -> String {
        bridge_address(self.programs(), &self.key)
    }
}

/// The hosts that may use the proxy of this computer, as the user reads their names.
static SHARED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Chooses the hosts that may use the proxy of this computer.
pub fn share_proxy(hosts: &[String]) {
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    shared.clear();
    shared.extend_from_slice(hosts)
}

pub(super) fn shares_proxy(target: &Target) -> bool {
    let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    shared.iter().any(|name| *name == target.display_name())
}

/// The last gate of each host. A program that still runs there knows its address.
static GATES: Mutex<Option<HashMap<Target, Gate>>> = Mutex::new(None);

fn port(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

/// What ends a gate. It does not give the key away.
fn leave(key: [u8; KEY_BYTES]) -> [u8; KEY_BYTES] {
    let mut out = [0; KEY_BYTES];
    out.copy_from_slice(blake3::hash(&key).to_hex().as_bytes());
    out
}

/// Listens on the ports of the gate before, which has to leave them if it still runs.
fn listen(ports: [u16; 2], key: [u8; KEY_BYTES]) -> io::Result<[TcpListener; 2]> {
    let bind = |port| TcpListener::bind((Ipv4Addr::LOCALHOST, port));
    for _ in 0..20 {
        if let (Ok(programs), Ok(answers)) = (bind(ports[0]), bind(ports[1])) {
            return Ok([programs, answers]);
        }
        if let Ok(mut old) = TcpStream::connect((Ipv4Addr::LOCALHOST, ports[1])) {
            let _ = old.write_all(&leave(key));
        }
        thread::sleep(Duration::from_millis(50))
    }
    Ok([bind(0)?, bind(0)?])
}

/// The side of the host. Runs until its input ends.
pub(super) fn keep_gate() -> io::Result<()> {
    let mut input = standard_input()?;
    let (mut key, mut ports) = ([0; KEY_BYTES], [0; 4]);
    input.read_exact(&mut key)?;
    input.read_exact(&mut ports)?;
    let [programs, answers] = listen([port(&ports), port(&ports[2..])], key)?;
    let mut out = io::stdout();
    for listener in [&programs, &answers] {
        out.write_all(&listener.local_addr()?.port().to_le_bytes())?
    }
    out.flush()?;
    let data = data_dir();
    let noted = std::fs::create_dir_all(format!("{data}/shells")).and_then(|()| {
        let file = key_file(&data, programs.local_addr()?.port());
        crate::write_whole(&file, &String::from_utf8_lossy(&key))
    });
    if let Err(e) = noted {
        eprintln!("{e}")
    }
    let (tx, waiting) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        each_client(&programs, |program| {
            let _ = tx.send(program);
            let _ = out.write_all(&[1]).and_then(|()| out.flush());
        })
    })?;
    thread::Builder::new().spawn(move || join_answers(&answers, waiting, key))?;
    io::copy(&mut input, &mut io::sink())?;
    Ok(())
}

/// Where terminals of the host find the key of the gate. Only the user can read it.
fn key_file(data: &str, port: u16) -> String {
    format!("{data}/shells/{port}")
}

/// Asks through the gate for the variables that lead to the proxy of the user's computer.
pub(super) fn shared_variables(data: &str, port: u16) -> io::Result<Vec<(String, String)>> {
    let key = std::fs::read(key_file(data, port))?;
    let mut gate = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), ANSWER)?;
    gate.set_read_timeout(Some(ANSWER))?;
    gate.write_all(&[&[ASK], &*key].concat())?;
    Ok(serde_json::from_reader(gate)?)
}

/// Joins each connection that shows the key with the program that has waited longest.
fn join_answers(answers: &TcpListener, waiting: Receiver<TcpStream>, key: [u8; KEY_BYTES]) {
    let waiting = Arc::new(Mutex::new(waiting));
    each_client(answers, |mut answer| {
        let waiting = Arc::clone(&waiting);
        let _ = thread::Builder::new().spawn(move || {
            let _ = answer.set_read_timeout(Some(Duration::from_secs(10)));
            let mut shown = [0; KEY_BYTES];
            if answer.read_exact(&mut shown).is_err() {
                return;
            }
            if shown == leave(key) {
                std::process::exit(0)
            }
            if shown != key {
                return;
            }
            // The lock ends with this statement, before the connection is served.
            let program = waiting
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_recv();
            if let Ok(program) = program {
                let _ = join(program, answer);
            }
        });
    })
}

/// Passes a program on the host on to what it asks for. A call of a tool is a JSON object, and what
/// a terminal does not ask is for the proxy.
fn serve(mut program: TcpStream, key: &str, target: &Target) -> io::Result<()> {
    program.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut first = [0];
    let asks = program.peek(&mut first)? == 1 && first == [ASK];
    if asks {
        let mut shown = [0; KEY_BYTES + 1];
        program.read_exact(&mut shown)?;
        if shown[1..] == *key.as_bytes() {
            let host = known(target).unwrap_or_default();
            serde_json::to_writer(program, &carried(target, &host))?
        }
        return Ok(());
    }
    if shares_proxy(target) && first != *b"{" {
        bridge(program, key, true);
        return Ok(());
    }
    join(program, crate::services::open_call()?)
}

/// Starts the side of the host.
pub(super) fn open_gate(target: &Target) -> io::Result<Gate> {
    let gates = || GATES.lock().unwrap_or_else(PoisonError::into_inner);
    let before = gates().as_ref().and_then(|all| all.get(target).cloned());
    let (key, wanted) = match before.clone() {
        Some(gate) => (gate.key, gate.ports),
        None => (random_key()?, [0; 4]),
    };
    let root = winc_backend::virtual_path(target, b"/");
    let mut running = remote::spawn(&root, &Exec::this_server().arg("gate").keep_stdin())?;
    let mut input = running.input();
    input.write_all(key.as_bytes())?;
    input.write_all(&wanted)?;
    let mut ports = [0; 4];
    running.read_exact(&mut ports)?;
    if before.is_some() && ports != wanted {
        // Another program has the ports and may have been shown the key.
        gates().as_mut().and_then(|all| all.remove(target));
        return open_gate(target);
    }
    let gate = Gate {
        key: key.clone(),
        ports,
    };
    let mut all = gates();
    all.get_or_insert_default()
        .insert(target.clone(), gate.clone());
    drop(all);
    let answers = port(&ports[2..]);
    let target = target.clone();
    thread::Builder::new().spawn(move || {
        // The host stops once its input is dropped.
        let _input = input;
        let mut byte = [0];
        while running.read_exact(&mut byte).is_ok() {
            let (target, key) = (target.clone(), key.clone());
            let _ = thread::Builder::new().spawn(move || {
                if let Ok(mut program) = remote::open_port(&target, answers)
                    && program.write_all(key.as_bytes()).is_ok()
                {
                    let _ = serve(program, &key, &target);
                }
            });
        }
    })?;
    Ok(gate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_connections_work_at_once() {
        let listen = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let (programs, answers) = (listen(), listen());
        let place = |listener: &TcpListener| listener.local_addr().unwrap();
        let (to_programs, to_answers) = (place(&programs), place(&answers));
        let (tx, waiting) = mpsc::channel();
        thread::spawn(move || join_answers(&answers, waiting, [7; KEY_BYTES]));
        let mut open = Vec::new();
        for n in 1..=3 {
            let mut near = TcpStream::connect(to_programs).unwrap();
            tx.send(programs.accept().unwrap().0).unwrap();
            let mut far = TcpStream::connect(to_answers).unwrap();
            let limit = Some(Duration::from_secs(5));
            near.set_read_timeout(limit).unwrap();
            far.write_all(&[7; KEY_BYTES]).unwrap();
            far.write_all(&[n]).unwrap();
            let mut got = [0];
            near.read_exact(&mut got).unwrap();
            assert_eq!(got, [n]);
            open.push((near, far))
        }
    }
}
