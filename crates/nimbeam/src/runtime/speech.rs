use crate::Notify;

/// What the microphone brought.
pub enum Heard {
    /// The words since the start or since the last sentence, and whether the sentence is over.
    Words(String, bool),
    Denied,
    Unavailable,
}

/// Whether words can be spoken into the prompt on this system.
pub const SPEECH: bool = cfg!(any(target_os = "macos", windows));

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::{
        ffi::{CStr, c_char},
        sync::Mutex,
    };

    static HEARD: Mutex<(Vec<Heard>, Option<Notify>)> = Mutex::new((Vec::new(), None));

    unsafe extern "C" {
        fn nimbeam_listen(heard: extern "C" fn(u32, *const c_char));
        fn nimbeam_hush();
    }

    extern "C" fn report(kind: u32, text: *const c_char) {
        // SAFETY: The caller passes a string that ends with a zero byte and outlives the call.
        let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
        let news = match kind {
            0 | 1 => Heard::Words(text.into_owned(), kind == 1),
            2 => Heard::Denied,
            _ => Heard::Unavailable,
        };
        if let Ok(mut state) = HEARD.lock() {
            state.0.push(news);
            if let Some(notify) = &state.1 {
                notify()
            }
        }
    }

    pub fn listen(notify: Notify) {
        if let Ok(mut state) = HEARD.lock() {
            *state = (vec![], Some(notify))
        }
        // SAFETY: The callback is a function that lives as long as the program.
        unsafe { nimbeam_listen(report) }
    }
    pub fn hush() {
        // SAFETY: The main thread ends what it has started.
        unsafe { nimbeam_hush() }
    }
    pub fn heard() -> Vec<Heard> {
        HEARD
            .lock()
            .map(|mut state| std::mem::take(&mut state.0))
            .unwrap_or_default()
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::*;

    #[cfg(windows)]
    unsafe extern "C" {
        fn nimbeam_dictate();
    }

    /// Opens the voice typing of Windows, which writes into the focused field by itself.
    pub fn listen(_: Notify) {
        #[cfg(windows)]
        // SAFETY: The call only presses the keys of the shortcut.
        unsafe {
            nimbeam_dictate()
        }
    }
    pub fn hush() {}
    pub fn heard() -> Vec<Heard> {
        vec![]
    }
}

pub use system::*;
