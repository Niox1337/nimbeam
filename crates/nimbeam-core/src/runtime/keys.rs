pub const KEY_SERVICE: &str = "dev.nimbeam.app";
pub const DEEPSEEK_VARIABLE: &str = "DEEPSEEK_API_KEY";

/// The login environment lasts for this launch. A store read serves one pass of the window loop.
#[derive(Default)]
pub struct DeepSeekKey {
    pub environment: Vec<u8>,
    pub stored: Vec<u8>,
    pub ready: bool,
    pub wanted: bool,
}

use super::process::{Output, Process, Wake};
use std::{io, process::Command};

pub(super) fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes);
}

#[derive(Default)]
pub(super) struct Secret(pub Vec<u8>);

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0)
    }
}

impl DeepSeekKey {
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

impl Drop for DeepSeekKey {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialError {
    NotFound,
    AccessDenied,
    InvalidKey,
    InvalidSecret,
    Unsupported,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Read,
    Save,
    Delete,
}

pub struct KeyWork {
    pub action: KeyAction,
    pub bytes: Vec<u8>,
    pub error: Option<CredentialError>,
}

/// # Safety
/// Call at launch before any other thread can read the process environment.
pub unsafe fn take_environment() -> Result<Vec<u8>, CredentialError> {
    let Some(value) = std::env::var_os(DEEPSEEK_VARIABLE) else {
        return Ok(Vec::new());
    };
    let mut bytes = Secret(value.into_encoded_bytes());
    #[cfg(unix)]
    // SAFETY: The caller guarantees single-threaded access to the environment.
    if unsafe { libc::unsetenv(c"DEEPSEEK_API_KEY".as_ptr()) } != 0 {
        return Err(CredentialError::Failed);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{ERROR_ENVVAR_NOT_FOUND, GetLastError},
            System::Environment::SetEnvironmentVariableW,
        };
        let name: Vec<_> = DEEPSEEK_VARIABLE.encode_utf16().chain([0]).collect();
        // SAFETY: The name is terminated and a null value removes the variable.
        if unsafe {
            SetEnvironmentVariableW(name.as_ptr(), std::ptr::null()) == 0
                && GetLastError() != ERROR_ENVVAR_NOT_FOUND
        } {
            return Err(CredentialError::Failed);
        }
    }
    Ok(if valid_token(&bytes.0) {
        std::mem::take(&mut bytes.0)
    } else {
        Vec::new()
    })
}

/// Run on a worker thread because the system store can ask for permission.
pub fn key_worker(mut work: KeyWork) -> KeyWork {
    let result = if work.action == KeyAction::Save && !valid_token(&work.bytes) {
        Err(CredentialError::InvalidSecret)
    } else {
        native_access(work.action, &work.bytes)
    };
    work.error = match result {
        Ok(bytes) if work.action == KeyAction::Read => {
            wipe(&mut work.bytes);
            work.bytes = bytes;
            (!valid_token(&work.bytes)).then_some(CredentialError::InvalidSecret)
        }
        Ok(_) => None,
        Err(CredentialError::NotFound) if work.action != KeyAction::Save => {
            wipe(&mut work.bytes);
            work.bytes.clear();
            None
        }
        Err(CredentialError::NotFound) => Some(CredentialError::Failed),
        Err(err) => Some(err),
    };
    if work.error.is_some() || work.action == KeyAction::Delete {
        wipe(&mut work.bytes);
        work.bytes.clear();
    }
    work
}

#[cfg(target_os = "macos")]
fn native_access(action: KeyAction, bytes: &[u8]) -> Result<Vec<u8>, CredentialError> {
    use security_framework::passwords::*;
    match action {
        KeyAction::Read => get_generic_password(KEY_SERVICE, DEEPSEEK_VARIABLE),
        KeyAction::Save => {
            set_generic_password(KEY_SERVICE, DEEPSEEK_VARIABLE, bytes).map(|()| Vec::new())
        }
        KeyAction::Delete => {
            delete_generic_password(KEY_SERVICE, DEEPSEEK_VARIABLE).map(|()| Vec::new())
        }
    }
    .map_err(|e| match e.code() {
        -25300 => CredentialError::NotFound,
        -128 | -25293 | -25308 | -25315 | -25243 => CredentialError::AccessDenied,
        _ => CredentialError::Failed,
    })
}

#[cfg(target_os = "linux")]
#[path = "keys_linux.rs"]
mod linux;
#[cfg(target_os = "linux")]
use linux::native_access;

#[cfg(windows)]
fn native_access(action: KeyAction, bytes: &[u8]) -> Result<Vec<u8>, CredentialError> {
    use windows_sys::Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::*,
    };
    let failure = || {
        // SAFETY: The calling thread owns the last error.
        match unsafe { GetLastError() } {
            ERROR_NOT_FOUND => CredentialError::NotFound,
            ERROR_ACCESS_DENIED => CredentialError::AccessDenied,
            _ => CredentialError::Failed,
        }
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut target = wide(&format!("{KEY_SERVICE}/{DEEPSEEK_VARIABLE}"));
    match action {
        KeyAction::Delete => {
            // SAFETY: The target is terminated and remains live through the call.
            if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
                return Err(failure());
            }
        }
        KeyAction::Save => {
            if bytes.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
                return Err(CredentialError::InvalidSecret);
            }
            let mut name = wide(DEEPSEEK_VARIABLE);
            let entry = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                UserName: name.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                CredentialBlobSize: bytes.len() as u32,
                CredentialBlob: bytes.as_ptr().cast_mut(),
                ..Default::default()
            };
            // SAFETY: All fields refer to live buffers for the synchronous write.
            if unsafe { CredWriteW(&entry, 0) } == 0 {
                return Err(failure());
            }
        }
        KeyAction::Read => {
            let mut entry = std::ptr::null_mut();
            // SAFETY: The output pointer is writable and the target is terminated.
            if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut entry) } == 0 {
                return Err(failure());
            }
            // SAFETY: CredReadW supplies the blob and its size until CredFree releases the entry.
            unsafe {
                let size = (*entry).CredentialBlobSize;
                let ptr = (*entry).CredentialBlob;
                let mut out = Vec::new();
                if !ptr.is_null() {
                    let blob = std::slice::from_raw_parts_mut(ptr, size as usize);
                    if size <= CRED_MAX_CREDENTIAL_BLOB_SIZE {
                        out.extend_from_slice(blob)
                    }
                    wipe(blob);
                }
                CredFree(entry.cast());
                return Ok(out);
            }
        }
    }
    Ok(Vec::new())
}
