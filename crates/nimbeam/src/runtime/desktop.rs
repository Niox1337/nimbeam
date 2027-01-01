use crate::{Note, Notify};
use std::sync::Mutex;

/// Stands for a thread when the system does not allow notifications.
pub const REFUSED: u64 = u64::MAX;

static CLICKED: Mutex<(Vec<u64>, Option<Notify>)> = Mutex::new((Vec::new(), None));

extern "C" fn clicked(thread: u64) {
    if let Ok(mut state) = CLICKED.lock() {
        state.0.push(thread);
        if let Some(notify) = &state.1 {
            notify()
        }
    }
}

pub fn clicked_notices() -> Vec<u64> {
    CLICKED
        .lock()
        .map(|mut state| std::mem::take(&mut state.0))
        .unwrap_or_default()
}

/// Lets a mouse wheel scroll three lines of text a notch, and more with Option or Alt held.
#[cfg(any(windows, target_os = "macos"))]
pub fn scroll_further() {
    unsafe extern "C" {
        fn nimbeam_wheel();
    }
    // SAFETY: The main thread calls this once, before its window gets events.
    unsafe { nimbeam_wheel() }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::ffi::{CString, c_char};

    unsafe extern "C" {
        fn nimbeam_background(working: u32);
        fn nimbeam_visible() -> u32;
        fn nimbeam_title_bar();
        fn nimbeam_reveal();
        fn nimbeam_watch_notices(clicked: extern "C" fn(u64));
        fn nimbeam_notify(thread: u64, title: *const c_char, body: *const c_char);
        fn nimbeam_forget_notice(thread: u64);
        fn nimbeam_allow_notices(refused: extern "C" fn(u64));
    }

    /// Asks the system for the permission. A refusal arrives as a click on `REFUSED`.
    pub fn allow_notices() {
        // SAFETY: The callback is a function that lives as long as the program.
        unsafe { nimbeam_allow_notices(clicked) }
    }

    pub fn watch_notices(notify: Notify) {
        if let Ok(mut state) = CLICKED.lock() {
            state.1 = Some(notify)
        }
        // SAFETY: The callback is a function that lives as long as the program.
        unsafe { nimbeam_watch_notices(clicked) }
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

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "desktop/bus.rs"]
mod notices;
#[cfg(windows)]
#[path = "desktop/toast.rs"]
mod notices;

#[cfg(not(target_os = "macos"))]
mod system {
    use super::*;
    use cpui::{AppControl, Window};
    use std::sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    };

    /// What the thread of the notices is told to do.
    pub enum Command {
        Send(Note),
        Forget(u64),
    }

    type Queue = Box<dyn Fn(Command) + Send + Sync>;
    /// The queue of the thread, which starts with the first notice.
    static QUEUE: OnceLock<Queue> = OnceLock::new();
    static FORWARD: AtomicBool = AtomicBool::new(false);
    static MINIMIZED: AtomicBool = AtomicBool::new(false);
    /// What a Wayland desktop hands over with a click so that the window may come forward.
    pub static TOKEN: Mutex<Option<String>> = Mutex::new(None);

    pub fn watch_notices(notify: Notify) {
        if let Ok(mut state) = CLICKED.lock() {
            state.1 = Some(notify)
        }
    }
    pub fn send_notice(note: &Note) {
        QUEUE.get_or_init(|| Box::new(notices::start()))(Command::Send(note.clone()))
    }
    pub fn forget_notice(thread: u64) {
        if let Some(queue) = QUEUE.get() {
            queue(Command::Forget(thread))
        }
    }
    pub fn keep_in_background(_: bool) {}
    pub fn tall_title_bar() {}
    pub fn window_visible() -> bool {
        !MINIMIZED.load(Relaxed)
    }
    /// Asks for the window, which `follow_window` brings forward at its next call.
    pub fn bring_forward() {
        FORWARD.store(true, Relaxed);
        if let Ok(state) = CLICKED.lock()
            && let Some(notify) = &state.1
        {
            notify()
        }
    }
    /// Reads whether the window is minimized and brings it forward after `bring_forward`.
    pub fn follow_window(app: &mut AppControl<'_>) {
        MINIMIZED.store(app.is_window_minimized(Window::MAIN), Relaxed);
        if FORWARD.swap(false, Relaxed) {
            let token = TOKEN.lock().ok().and_then(|mut token| token.take());
            app.focus_window_with_token(Window::MAIN, token.as_deref())
        }
    }
}

pub use system::*;
