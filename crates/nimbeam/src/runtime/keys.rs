use crate::*;
use nimbeam_core::valid_token;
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
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum KeyAction {
    Read,
    Save,
    Delete,
}
pub struct KeyWork {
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
    pub fn new(action: KeyAction) -> Self {
        Self {
            action,
            bytes: Vec::new(),
            error: None,
        }
    }
    fn failed(action: KeyAction) -> Self {
        let mut w = Self::new(action);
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
pub(crate) fn native_access(action: KeyAction, secret: &[u8]) -> Result<Vec<u8>, CredentialError> {
    use nimbeam_core::DEEPSEEK_VARIABLE;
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
    let account = DEEPSEEK_VARIABLE.as_bytes();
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
pub(crate) fn native_access(_: KeyAction, _: &[u8]) -> Result<Vec<u8>, CredentialError> {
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
        key_work(work, native_access)
    }
}
fn key_target(s: &State) -> &'static str {
    match s.keys.status {
        KeyStatus::Unavailable => "sign",
        _ if s.keys.confirming => "cancel",
        KeyStatus::Stored => "remove",
        _ if !s.keys.editing && !s.stage.usage.deepseek.environment.is_empty() => "edit",
        _ => "field",
    }
}
pub fn paste_key(s: &mut State, ui: &cpui::Ui<'_>) {
    if !s.key_popup() {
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
            Err(_) => KeyWork::failed(KeyAction::Read),
        };
        *running = None;
        finish_key(s, work);
        if open {
            s.focus = Some(Focus::Menu(key_target(s)))
        }
    }
    if s.keys.action.is_none()
        && (s.stage.usage.deepseek.wanted || open && s.keys.status == KeyStatus::Unknown)
    {
        s.keys.action = Some(KeyAction::Read)
    }
    let Some(action) = s.keys.action.take() else {
        return;
    };
    let mut work = KeyWork::new(action);
    if action == KeyAction::Save {
        work.bytes = std::mem::take(&mut s.keys.input)
    }
    s.keys.busy = true;
    match Worker::start(notify, move || key_worker(work)) {
        Ok(w) => *running = Some(w),
        Err(_) => finish_key(s, KeyWork::failed(action)),
    }
}
