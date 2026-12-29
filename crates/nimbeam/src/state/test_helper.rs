use std::{
    fs, io,
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) struct TempDir(pub String);
impl TempDir {
    pub fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::var("TMPDIR").map_err(io::Error::other)?;
        let path = format!(
            "{root}/nimbeam-state-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub fn timeline(&self) -> String {
        format!("{}/timeline", self.0)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
use super::*;
pub type Result = std::result::Result<(), Box<dyn std::error::Error>>;
pub const TEXT: &str = "Choose these words";
pub fn sample() -> State {
    let mut s = State {
        current: Some(7),
        ..Default::default()
    };
    s.setup.folder = "/work".into();
    s.stage.available.push(s.setup.lead());
    let mut t = Thread::new(7, "Thread", s.setup.clone());
    t.push(EntryKind::Reply, Agent::Claude, TEXT);
    s.stage.restore(t);
    s
}
/// Saves what is pending and takes in how that ended.
pub fn keep_now(s: &mut State, dir: &str) {
    keep(s, dir);
    finish_saves(dir, None);
    keep(s, dir)
}
pub fn seat(thread: u64) -> Seat {
    Seat {
        thread,
        ..Default::default()
    }
}
pub fn prompt(text: &str) -> Prompt {
    Prompt {
        text: text.into(),
        files: vec![],
        from: None,
    }
}
pub fn press(s: &mut State, chord: &str) {
    let chord = Chord::parse(chord).expect("valid chord");
    let key = key_input_for(&chord.name).expect("key");
    let mods = modifiers(&chord);
    let msg = prompt_key(s, key, mods).expect("bound chord");
    s.send(msg);
    let msg = s.next().expect("queued");
    s.update(msg)
}
pub fn search(s: &mut State, dir: &str, query: &str) -> Result {
    s.timeline.search.field = query.into();
    begin_search(s);
    while s.timeline.search.pending {
        let (tx, rx) = std::sync::mpsc::channel();
        scan_files(s, dir, move || {
            let _ = tx.send(());
        })?;
        if s.timeline.search.pending {
            rx.recv_timeout(std::time::Duration::from_secs(10))?
        }
    }
    Ok(())
}
pub fn delete(s: &mut State, dir: &str) -> bool {
    timeline_files(s, dir, |_, _| Ok(None))
}
