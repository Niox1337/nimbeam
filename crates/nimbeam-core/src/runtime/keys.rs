pub const DEEPSEEK_VARIABLE: &str = "DEEPSEEK_API_KEY";

/// The limits of an OpenCode Go subscription. They belong to its key and not to an installed agent.
pub const GO_USAGE: Member = Member {
    agent: Agent::OpenCode,
    account: u64::MAX,
};

/// The accounts whose usage is read with a key from Settings.
pub const KEYED: [Member; 2] = [
    Member {
        agent: Agent::DeepSeek,
        account: 0,
    },
    GO_USAGE,
];

/// The account whose key is kept in the settings of an agent.
pub fn keyed(agent: Agent) -> Option<Member> {
    KEYED.into_iter().find(|m| m.agent == agent)
}

/// The login environment lasts for this launch. A store read serves one pass of the window loop.
#[derive(Default)]
pub struct StoredKey {
    pub environment: Vec<u8>,
    pub stored: Vec<u8>,
    pub ready: bool,
    pub wanted: bool,
}

use super::process::{Output, Process, Wake};
use crate::{Agent, Member, Usage};
use std::{io, process::Command};

pub(super) fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes);
}

#[derive(Default)]
pub(crate) struct Secret(pub Vec<u8>);

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0)
    }
}

impl Usage {
    pub fn key(&self, agent: Agent) -> &StoredKey {
        if agent == Agent::DeepSeek {
            &self.deepseek
        } else {
            &self.go
        }
    }

    pub fn key_mut(&mut self, agent: Agent) -> &mut StoredKey {
        if agent == Agent::DeepSeek {
            &mut self.deepseek
        } else {
            &mut self.go
        }
    }
}

impl StoredKey {
    pub fn finish(&mut self) {
        wipe(&mut self.stored);
        self.stored.clear();
        self.ready = false;
    }

    pub fn available(&mut self) -> bool {
        if !self.ready {
            self.wanted = true
        }
        self.ready
    }

    pub fn value(&self) -> &[u8] {
        if self.stored.is_empty() {
            &self.environment
        } else {
            &self.stored
        }
    }
}

impl Drop for StoredKey {
    fn drop(&mut self) {
        self.finish();
        wipe(&mut self.environment);
    }
}

pub fn valid_token(token: &[u8]) -> bool {
    !token.is_empty()
        && token.len() <= 4096
        && token
            .iter()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\\'))
}

pub(super) fn start_deepseek(mut cmd: Command, token: &[u8], wake: &Wake) -> io::Result<Process> {
    if !valid_token(token) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    cmd.env(
        DEEPSEEK_VARIABLE,
        std::str::from_utf8(token).map_err(|_| io::ErrorKind::InvalidInput)?,
    );
    Process::spawn(
        cmd,
        true,
        Output::Lines(super::process::CAPTURE_BYTES),
        true,
        token,
        wake,
    )
}

pub(super) fn redact_key(bytes: &mut [u8], token: &[u8], from: usize) {
    if token.is_empty() || from >= bytes.len() {
        return;
    }
    let mut start = from.saturating_sub(token.len() - 1);
    while let Some(offset) = bytes[start..].windows(token.len()).position(|w| w == token) {
        start += offset;
        bytes[start..start + token.len()].fill(b'*');
        start += token.len();
    }
}
