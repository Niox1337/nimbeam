use crate::{Note, Notify};

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::{
        ffi::{CString, c_char},
        sync::Mutex,
    };

    static CLICKED: Mutex<(Vec<u64>, Option<Notify>)> = Mutex::new((Vec::new(), None));

    unsafe extern "C" {
        fn nimbeam_background(working: u32);
        fn nimbeam_visible() -> u32;
        fn nimbeam_title_bar();
        fn nimbeam_reveal();
        fn nimbeam_watch_notices(clicked: extern "C" fn(u64));
        fn nimbeam_notify(thread: u64, title: *const c_char, body: *const c_char);
        fn nimbeam_forget_notice(thread: u64);
    }

    extern "C" fn clicked(thread: u64) {
        if let Ok(mut state) = CLICKED.lock() {
            state.0.push(thread);
            if let Some(notify) = &state.1 {
                notify()
            }
        }
    }

    pub fn watch_notices(notify: Notify) {
        if let Ok(mut state) = CLICKED.lock() {
            state.1 = Some(notify)
        }
        // SAFETY: The callback is a function that lives as long as the program.
        unsafe { nimbeam_watch_notices(clicked) }
    }
    pub fn clicked_notices() -> Vec<u64> {
        CLICKED
            .lock()
            .map(|mut state| std::mem::take(&mut state.0))
            .unwrap_or_default()
    }
    pub fn send_notice(note: &Note) {
        let text = |s: &str| CString::new(s.replace('\0', "")).unwrap_or_default();
        let (title, body) = (text(&note.title), text(&note.body));
        // SAFETY: Both strings end with a zero byte and are copied before the call returns.
        unsafe { nimbeam_notify(note.thread, title.as_ptr(), body.as_ptr()) }
    }
    pub fn forget_notice(thread: u64) {
        // SAFETY: The call passes only a number.
        unsafe { nimbeam_forget_notice(thread) }
    }
    /// Lets the red button hide the application instead of closing the window.
    pub fn keep_in_background(working: bool) {
        // SAFETY: The main thread owns the windows and calls this between two events.
        unsafe { nimbeam_background(working.into()) }
    }
    /// Gives the window buttons the height of the header row.
    pub fn tall_title_bar() {
        // SAFETY: The main thread owns the windows and calls this while it draws one.
        unsafe { nimbeam_title_bar() }
    }
    pub fn window_visible() -> bool {
        // SAFETY: The main thread reads a property of the application.
        unsafe { nimbeam_visible() != 0 }
    }
    pub fn bring_forward() {
        // SAFETY: The main thread shows its own application.
        unsafe { nimbeam_reveal() }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::*;

    pub fn watch_notices(_: Notify) {}
    pub fn clicked_notices() -> Vec<u64> {
        vec![]
    }
    pub fn send_notice(_: &Note) {}
    pub fn forget_notice(_: u64) {}
    pub fn keep_in_background(_: bool) {}
    pub fn tall_title_bar() {}
    pub fn window_visible() -> bool {
        true
    }
    pub fn bring_forward() {}
}

pub use system::*;
