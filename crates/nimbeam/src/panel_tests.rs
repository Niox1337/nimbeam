use super::*;
use cpui::{FontSystem, Key, Mods, Rect, Shortcut};
use nimbeam_core::{Agent, EntryKind, Thread};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

mod appearance;
mod files;
mod review;
mod settings;

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nimbeam-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("temporary folder");
        Self(path.canonicalize().expect("absolute path"))
    }
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().expect("temporary path").into()
    }
    fn root(&self) -> &str {
        self.0.to_str().expect("temporary folder")
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn sample() -> State {
    let mut s = State {
        current: Some(7),
        ..Default::default()
    };
    s.setup.folder = "/work".into();
    s.stage.available.push(s.setup.lead());
    let mut t = Thread::new(7, "Thread", s.setup.clone());
    t.push(EntryKind::Reply, Agent::Claude, "Choose these words");
    s.stage.restore(t);
    s
}
fn press(s: &mut State, key: Shortcut) {
    if let Some(msg) = window_keys(s, key) {
        s.update(msg);
        s.settle()
    }
}
fn escape(s: &mut State) {
    press(s, Shortcut::new(Key::Escape))
}
