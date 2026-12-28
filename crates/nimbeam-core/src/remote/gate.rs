//! Lets programs on a host use the proxy of this computer.
//!
//! Programs connect to a port of the host. For each of them the host sends a byte, and this
//! computer answers with a connection to a second port. The two are then joined.

use super::serve::standard_input;
use crate::{
    random_key,
    runtime::bridge::{bridge, bridge_address, each_client, join},
};
use std::{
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

/// The side of the host. Runs until its input ends.
pub(super) fn keep_gate() -> io::Result<()> {
    let mut input = standard_input()?;
    let mut key = [0; KEY_BYTES];
    input.read_exact(&mut key)?;
    let listen = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0));
    let (programs, answers) = (listen()?, listen()?);
    let mut out = io::stdout();
    for listener in [&programs, &answers] {
        out.write_all(&listener.local_addr()?.port().to_le_bytes())?
    }
    out.flush()?;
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

/// Joins each connection that shows the key with the program that has waited longest.
fn join_answers(answers: &TcpListener, waiting: Receiver<TcpStream>, key: [u8; KEY_BYTES]) {
    let waiting = Arc::new(Mutex::new(waiting));
    each_client(answers, |mut answer| {
        let waiting = Arc::clone(&waiting);
        let _ = thread::Builder::new().spawn(move || {
            let _ = answer.set_read_timeout(Some(Duration::from_secs(10)));
            let mut shown = [0; KEY_BYTES];
            if answer.read_exact(&mut shown).is_err() || shown != key {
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

/// Starts the side of the host. Returns the address of the proxy for programs there.
pub(super) fn open_gate(target: &Target) -> io::Result<String> {
    let key = random_key()?;
    let root = winc_backend::virtual_path(target, b"/");
    let mut running = remote::spawn(&root, &Exec::this_server().arg("gate").keep_stdin())?;
    let mut input = running.input();
    input.write_all(key.as_bytes())?;
    let mut ports = [0; 4];
    running.read_exact(&mut ports)?;
    let port = u16::from_le_bytes([ports[0], ports[1]]);
    let answers = u16::from_le_bytes([ports[2], ports[3]]);
    let address = bridge_address(port, &key);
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
                    bridge(program, &key)
                }
            });
        }
    })?;
    Ok(address)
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
