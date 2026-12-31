use super::{save_entries, save_rewound_entries};
use crate::*;
use std::{
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
};

/// The folder and id of a thread.
type Key = (String, u64);

struct Waiting {
    key: Key,
    thread: Thread,
    report: bool,
}

/// How a save ended, unless a newer one of the same thread waits.
pub struct Saved {
    pub id: u64,
    pub ok: bool,
    /// Whether the user is to learn of a failure.
    pub report: bool,
}

type Notify = Arc<dyn Fn() + Send + Sync>;

struct Writer {
    waiting: Vec<Waiting>,
    /// The threads whose files are being changed.
    busy: Vec<Key>,
    ended: Vec<(Key, Saved)>,
    running: bool,
    notify: Option<Notify>,
}

static WRITER: Mutex<Writer> = Mutex::new(Writer {
    waiting: Vec::new(),
    busy: Vec::new(),
    ended: Vec::new(),
    running: false,
    notify: None,
});
static CHANGED: Condvar = Condvar::new();

fn writer() -> MutexGuard<'static, Writer> {
    WRITER.lock().unwrap_or_else(PoisonError::into_inner)
}

fn next_change(w: MutexGuard<'static, Writer>) -> MutexGuard<'static, Writer> {
    CHANGED.wait(w).unwrap_or_else(PoisonError::into_inner)
}

/// What is called after each save of `save_later`.
pub fn on_saved(notify: Notify) {
    writer().notify = Some(notify)
}

/// Saves a thread as it is now without waiting for the drive. It takes the place of an older save
/// that has not begun.
pub fn save_later(dir: &str, t: &Thread, report: bool) {
    let key = (dir.to_owned(), t.id);
    let thread = t.clone();
    let mut w = writer();
    w.ended.retain(|(k, _)| *k != key);
    if let Some(old) = w.waiting.iter_mut().find(|old| old.key == key) {
        old.thread = thread;
        old.report |= report;
        return;
    }
    w.waiting.push(Waiting {
        key,
        thread,
        report,
    });
    if !w.running {
        w.running = true;
        drop(w);
        if thread::Builder::new().spawn(write_waiting).is_err() {
            write_waiting()
        }
    }
}

fn write_waiting() {
    let mut w = writer();
    while !w.waiting.is_empty() {
        let free = |next: &Waiting| !w.busy.contains(&next.key);
        let Some(k) = w.waiting.iter().position(free) else {
            w = next_change(w);
            continue;
        };
        let Waiting {
            key,
            thread,
            report,
        } = w.waiting.remove(k);
        w.busy.push(key.clone());
        drop(w);
        let ok = save_entries(&key.0, &thread, false).is_ok();
        drop(thread);
        w = writer();
        w.busy.retain(|k| *k != key);
        if let Some(newer) = w.waiting.iter_mut().find(|newer| newer.key == key) {
            newer.report |= report && !ok
        } else {
            let id = key.1;
            w.ended.push((key, Saved { id, ok, report }))
        }
        CHANGED.notify_all();
        if let Some(notify) = w.notify.clone() {
            drop(w);
            notify();
            w = writer()
        }
    }
    w.running = false
}

/// Whether a save of this thread has not ended, or failed and its result was not taken yet.
pub fn saving(dir: &str, id: u64) -> bool {
    let w = writer();
    let failed = |(key, saved): &(Key, Saved)| key.0 == dir && key.1 == id && !saved.ok;
    w.pending(dir, Some(id)) || w.ended.iter().any(failed)
}

/// Waits for the saves of one thread or of all.
pub fn finish_saves(dir: &str, id: Option<u64>) {
    let mut w = writer();
    while w.pending(dir, id) {
        w = next_change(w)
    }
}

pub(crate) fn take_saved(dir: &str) -> Vec<Saved> {
    let mut w = writer();
    let ended = w.ended.extract_if(.., |(key, _)| key.0 == dir);
    ended.map(|(_, saved)| saved).collect()
}

impl Writer {
    fn pending(&self, dir: &str, id: Option<u64>) -> bool {
        let mut keys = self.waiting.iter().map(|w| &w.key).chain(&self.busy);
        keys.any(|key| key.0 == dir && id.is_none_or(|id| id == key.1))
    }
}

/// Changes the file of a thread while no save of it runs. Success makes a waiting save obsolete.
pub(crate) fn alone(dir: &str, id: u64, change: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let key = (dir.to_owned(), id);
    let mut w = writer();
    while w.busy.contains(&key) {
        w = next_change(w)
    }
    w.busy.push(key.clone());
    drop(w);
    let result = change();
    let mut w = writer();
    w.busy.retain(|k| *k != key);
    w.ended.retain(|(k, _)| *k != key);
    if result.is_ok() {
        w.waiting.retain(|old| old.key != key);
        let (ok, report) = (true, false);
        w.ended.push((key, Saved { id, ok, report }))
    }
    CHANGED.notify_all();
    result
}

/// Saves a thread and waits for the drive. A closed thread takes its entire history from the
/// saved file.
pub fn save(dir: &str, t: &Thread) -> io::Result<()> {
    alone(dir, t.id, || save_entries(dir, t, false))
}

/// Archives the full conversation before its thread is saved with fewer entries.
pub(crate) fn save_rewound(dir: &str, full: &Thread, short: &Thread) -> io::Result<()> {
    alone(dir, short.id, || save_rewound_entries(dir, full, short))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    #[test]
    fn the_newest_save_reaches_the_file_before_it_moves() -> io::Result<()> {
        let temp = TempDir::new()?;
        let dir = &temp.timeline();
        let mut t = Thread::new(7, "One", Setup::default());
        t.push(EntryKind::Prompt, Agent::Claude, "Go");
        let named = |title: &str| Thread {
            title: title.into(),
            ..t.clone()
        };
        let blocked = alone(dir, 7, || {
            save_later(dir, &named("Two"), true);
            save_later(dir, &named("Three"), false);
            assert!(saving(dir, 7));
            Err(io::ErrorKind::Other.into())
        });
        assert!(blocked.is_err());
        finish_saves(dir, Some(7));
        assert_eq!(load(dir)[0].title, "Three");
        let ended = take_saved(dir);
        assert!(ended.len() == 1 && ended[0].ok && !saving(dir, 7));

        alone(dir, 7, || {
            save_later(dir, &named("Old"), false);
            Ok(())
        })?;
        finish_saves(dir, None);
        assert_eq!(load(dir)[0].title, "Three");

        let file = &format!("{}/file", temp.0);
        std::fs::write(file, "")?;
        save_later(file, &t, true);
        finish_saves(file, None);
        assert!(saving(file, 7) && !take_saved(file)[0].ok && !saving(file, 7));

        save_later(dir, &named("Last"), false);
        archive(dir, 7)?;
        assert!(load(dir).is_empty() && archived(dir).0[0].title == "Last");
        Ok(())
    }
}
