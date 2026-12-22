/// The login shell started after the first frame.
pub struct Login {
    child: super::process::Process,
    out: super::keys::Secret,
    pub until_ns: u64,
}

pub(crate) const PATH_BEGIN: &str = "__NIMBEAM_PATH_BEGIN__";
pub(crate) const PATH_END: &str = "__NIMBEAM_PATH_END__";
pub(crate) const LOGIN_NS: u64 = 10000000000;
pub(crate) const LOGIN_BYTES: u64 = 65536;

use super::{
    Wake,
    keys::Secret,
    process::{Message, Output, Process},
};
use crate::{Usage, valid_token};
use std::{env, path::Path, process::Command};

fn login_shell() -> String {
    if let Ok(shell) = env::var("SHELL")
        && Path::new(&shell).is_absolute()
        && Path::new(&shell).is_file()
    {
        return shell;
    }
    if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    }
    .into()
}

pub(super) fn login_path(text: &str, inherited: Option<&str>) -> Option<String> {
    let (_, rest) = text.split_once(&format!("\n{PATH_BEGIN}\n"))?;
    let (path, _) = rest.split_once(&format!("\n{PATH_END}\n"))?;
    if path.contains(['\n', '\r', '\0']) {
        return None;
    }
    let dirs = path
        .split(':')
        .filter(|p| p.starts_with('/'))
        .collect::<Vec<_>>();
    if dirs.is_empty() {
        return None;
    }
    let prefix = inherited
        .filter(|s| !s.is_empty())
        .unwrap_or("/usr/bin:/bin");
    Some(format!("{prefix}:{}", dirs.join(":")))
}

fn login_token(bytes: &[u8]) -> Vec<u8> {
    if let Some(end) = bytes.iter().position(|&b| b == 0)
        && let Some(value) = bytes[..end].strip_suffix(b"\n")
        && valid_token(value)
    {
        return value.to_vec();
    }
    Vec::new()
}

pub fn poll_login(
    pending: Option<Login>,
    now_ns: u64,
    path: &mut Option<String>,
    usage: &mut Usage,
    wake: &Wake,
) -> Option<Login> {
    let mut login = match pending {
        Some(login) => login,
        None => {
            let mut cmd = Command::new(login_shell());
            let mut read = format!(
                "printf '\\n{PATH_BEGIN}\\n' && /usr/bin/printenv PATH && printf '{PATH_END}\\n\\000'"
            );
            if usage.deepseek.environment.is_empty() {
                read.push_str(" && /usr/bin/printenv DEEPSEEK_API_KEY && printf '\\000' || true");
            }
            cmd.args(["-ilc", &read])
                .env_remove(crate::DEEPSEEK_VARIABLE);
            let child = Process::spawn(
                cmd,
                false,
                Output::Capture(LOGIN_BYTES as usize),
                false,
                &[],
                wake,
            )
            .ok()?;
            Login {
                child,
                out: Secret::default(),
                until_ns: now_ns.saturating_add(LOGIN_NS),
            }
        }
    };
    if now_ns >= login.until_ns {
        return None;
    }
    while let Some(msg) = login.child.receive() {
        match msg {
            Message::Failed => return None,
            Message::Out(bytes) => login.out = bytes,
            _ => {}
        }
    }
    if !login.child.eof || !login.child.exited {
        return Some(login);
    }
    if login.child.code == Some(0) {
        let bytes = &login.out.0;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        *path = login_path(
            std::str::from_utf8(&bytes[..end]).unwrap_or_default(),
            env::var("PATH").ok().as_deref(),
        );
        if usage.deepseek.environment.is_empty() && end < bytes.len() {
            usage.deepseek.environment = login_token(&bytes[end + 1..]);
        }
    }
    None
}
