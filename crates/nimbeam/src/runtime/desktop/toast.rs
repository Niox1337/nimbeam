//! Notices of Windows. One thread shows and removes them.
use super::{Command, clicked};
use std::{collections::HashMap, ptr::null_mut, sync::mpsc};
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier},
    core::{HSTRING, IInspectable, Result},
};
use windows_sys::{
    Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RegCloseKey, RegCreateKeyW, RegSetValueExW,
    },
    w,
};

/// The name under which Windows knows the application.
const APP: &str = "Nimbeam";

pub fn start() -> impl Fn(Command) + Send + Sync {
    let (queue, commands) = mpsc::channel();
    let run = move || {
        register();
        // A notice reports a click only as long as it is kept.
        let mut shown = HashMap::new();
        for command in commands {
            let _ = match command {
                Command::Send(note) => show(&note, &mut shown),
                Command::Forget(thread) => forget(thread, &mut shown),
            };
        }
    };
    let _ = std::thread::Builder::new().spawn(run);
    move |command| {
        let _ = queue.send(command);
    }
}

/// Registers the application for the current user, as Windows shows no notice of an unknown one.
fn register() {
    let name: Vec<u16> = APP.encode_utf16().chain([0]).collect();
    let mut key = null_mut();
    // SAFETY: Every string ends with a zero and the key is closed once after it was opened.
    unsafe {
        let path = w!(r"Software\Classes\AppUserModelId\Nimbeam");
        if RegCreateKeyW(HKEY_CURRENT_USER, path, &mut key) == 0 {
            let (value, size) = (name.as_ptr().cast(), size_of_val(&name[..]) as u32);
            RegSetValueExW(key, w!("DisplayName"), 0, REG_SZ, value, size);
            RegCloseKey(key);
        }
    }
}

fn notifier() -> Result<ToastNotifier> {
    ToastNotificationManager::CreateToastNotifierWithId(&APP.into())
}

fn show(note: &crate::Note, shown: &mut HashMap<u64, ToastNotification>) -> Result<()> {
    let thread = note.thread;
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape(&note.title),
        escape(&note.body)
    )))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    toast.SetTag(&HSTRING::from(thread.to_string()))?;
    toast.SetGroup(&APP.into())?;
    toast.Activated(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
        clicked(thread);
        Ok(())
    }))?;
    notifier()?.Show(&toast)?;
    shown.insert(thread, toast);
    Ok(())
}

fn forget(thread: u64, shown: &mut HashMap<u64, ToastNotification>) -> Result<()> {
    let Some(toast) = shown.remove(&thread) else {
        return Ok(());
    };
    let _ = notifier()?.Hide(&toast);
    let tag = HSTRING::from(thread.to_string());
    ToastNotificationManager::History()?.RemoveGroupedTagWithId(&tag, &APP.into(), &APP.into())
}

/// The text for XML, without the characters that XML cannot hold.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{fffe}' | '\u{ffff}' => {}
            c if c < ' ' && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}
