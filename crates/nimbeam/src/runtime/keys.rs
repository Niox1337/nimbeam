use crate::*;
use nimbeam_core::{Agent, valid_token};
use nimbeam_locale::t;

pub fn wipe(bytes: &mut Vec<u8>) {
    bytes.fill(0);
    std::hint::black_box(&mut *bytes);
    bytes.clear()
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CredentialError {
    NotFound,
    AccessDenied,
    InvalidKey,
    InvalidSecret,
    Unsupported,
    Failed,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum KeyAction {
    #[default]
    Read,
    Save,
    Delete,
}
pub struct KeyWork {
    pub(crate) agent: Agent,
    pub action: KeyAction,
    pub(crate) bytes: Vec<u8>,
    pub error: Option<CredentialError>,
}
impl Drop for KeyWork {
    fn drop(&mut self) {
        wipe(&mut self.bytes)
    }
}
impl KeyWork {
    pub fn new(agent: Agent, action: KeyAction) -> Self {
        Self {
            agent,
            action,
            bytes: Vec::new(),
            error: None,
        }
    }
    fn failed(agent: Agent, action: KeyAction) -> Self {
        let mut w = Self::new(agent, action);
        w.error = Some(CredentialError::Failed);
        w
    }
}
/// # Safety
/// Call once at startup before other threads can access the environment.
pub unsafe fn take_environment() -> Result<Vec<u8>, CredentialError> {
    use nimbeam_core::DEEPSEEK_VARIABLE;
    let Some(value) = std::env::var_os(DEEPSEEK_VARIABLE) else {
        return Ok(Vec::new());
    };
    let mut bytes = value.into_encoded_bytes();
    // SAFETY: The caller guarantees exclusive environment access during startup.
    unsafe { std::env::remove_var(DEEPSEEK_VARIABLE) }
    if std::env::var_os(DEEPSEEK_VARIABLE).is_some() {
        wipe(&mut bytes);
        return Err(CredentialError::Failed);
    }
    if !valid_token(&bytes) {
        wipe(&mut bytes)
    }
    Ok(bytes)
}
#[cfg(not(test))]
pub(crate) fn native_access(
    agent: Agent,
    action: KeyAction,
    secret: &[u8],
) -> Result<Vec<u8>, CredentialError> {
    unsafe extern "C" {
        fn nimbeam_keys(
            op: u32,
            account: *const u8,
            n: u64,
            secret: *const u8,
            len: u64,
            out: *mut u8,
            cap: u64,
        ) -> i32;
    }
    let account = if agent == Agent::DeepSeek {
        nimbeam_core::DEEPSEEK_VARIABLE
    } else {
        "OPENCODE_GO_API_KEY"
    };
    let mut out = vec![0; 4096];
    // SAFETY: The synchronous credential call borrows both inputs and writes at most the supplied capacity.
    let n = unsafe {
        nimbeam_keys(
            action as u32,
            account.as_ptr(),
            account.len() as u64,
            secret.as_ptr(),
            secret.len() as u64,
            out.as_mut_ptr(),
            out.len() as u64,
        )
    };
    if (0..=4096).contains(&n) {
        out.truncate(n as usize);
        return Ok(out);
    }
    wipe(&mut out);
    Err(match n {
        -1 => CredentialError::NotFound,
        -2 => CredentialError::AccessDenied,
        -3 => CredentialError::InvalidKey,
        -4 => CredentialError::InvalidSecret,
        -5 => CredentialError::Unsupported,
        _ => CredentialError::Failed,
    })
}
#[cfg(test)]
pub(crate) fn native_access(_: Agent, _: KeyAction, _: &[u8]) -> Result<Vec<u8>, CredentialError> {
    Err(CredentialError::Unsupported)
}

pub(crate) fn key_work(
    mut work: KeyWork,
    access: impl FnOnce(KeyAction, &[u8]) -> Result<Vec<u8>, CredentialError>,
) -> KeyWork {
    use CredentialError::*;
    if work.action == KeyAction::Save && !valid_token(&work.bytes) {
        work.error = Some(InvalidSecret)
    } else {
        match access(work.action, &work.bytes) {
            Ok(bytes) => {
                if work.action == KeyAction::Read {
                    work.bytes = bytes;
                    if !valid_token(&work.bytes) {
                        work.error = Some(InvalidSecret)
                    }
                }
            }
            Err(NotFound) => {
                if work.action == KeyAction::Save {
                    work.error = Some(Failed)
                }
            }
            Err(InvalidKey) => work.error = Some(Failed),
            Err(e) => work.error = Some(e),
        }
    }
    if work.error.is_some() {
        wipe(&mut work.bytes)
    }
    work
}
fn key_worker(work: KeyWork) -> KeyWork {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        keychain_pipe(work)
    }
    #[cfg(any(not(target_os = "macos"), test))]
    {
        let agent = work.agent;
        key_work(work, |action, secret| native_access(agent, action, secret))
    }
}
pub fn paste_key(s: &mut State, ui: &cpui::Ui<'_>) {
    if s.key_popup().is_none() {
        s.keys.dismiss()
    }
    if std::mem::take(&mut s.keys.paste) {
        if let Some(text) = ui.clipboard_text() {
            let mut bytes = text.into_bytes();
            key_text(s, &bytes);
            wipe(&mut bytes)
        } else {
            s.notice = t!("Could not paste the API key.").into()
        }
    }
}
/// Takes in what the credential store answered and starts the next access.
pub fn poll_keys(s: &mut State, running: &mut Option<Worker<KeyWork>>, notify: &Notify) {
    let open = s.key_popup();
    if let Some(worker) = running {
        let work = match worker.result() {
            Ok(v) => v,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => {
                let (agent, action) = s.keys.running;
                KeyWork::failed(agent, action)
            }
        };
        *running = None;
        let agent = work.agent;
        finish_key(s, work);
        if open == Some(agent) {
            s.focus = Some(Focus::Menu(s.key_target(agent)))
        }
    }
    let wanted = nimbeam_core::KEYED
        .map(|m| m.agent)
        .into_iter()
        .find(|&a| s.stage.usage.key(a).wanted);
    let unknown = open.filter(|_| s.keys.status == KeyStatus::Unknown);
    let read = wanted.or(unknown).map(|agent| (agent, KeyAction::Read));
    let Some((agent, action)) = s.keys.action.take().or(read) else {
        return;
    };
    let mut work = KeyWork::new(agent, action);
    if action == KeyAction::Save {
        work.bytes = std::mem::take(&mut s.keys.input)
    }
    s.keys.busy = true;
    s.keys.running = (agent, action);
    match Worker::start(notify, move || key_worker(work)) {
        Ok(w) => *running = Some(w),
        Err(_) => finish_key(s, KeyWork::failed(agent, action)),
    }
}
