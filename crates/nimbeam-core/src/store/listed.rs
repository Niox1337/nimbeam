use super::{read_listed, write_staged};
use crate::*;
use std::{
    collections::BTreeMap,
    fs, io, mem,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, UNIX_EPOCH},
};

/// What the list shows of a saved thread, as long as its file keeps its size and time.
#[derive(serde::Serialize, serde::Deserialize)]
struct Row {
    bytes: u64,
    changed: u64,
    thread: Thread,
}

/// The threads of the last start by their file names.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct List {
    /// The size and time of the program that wrote the list.
    program: (u64, u64),
    rows: BTreeMap<String, Row>,
}

/// Some drives round the time of a change to two seconds.
const SETTLED: Duration = Duration::from_secs(3);

fn gate() -> MutexGuard<'static, ()> {
    static GATE: Mutex<()> = Mutex::new(());
    GATE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn stamp(meta: &fs::Metadata) -> io::Result<(u64, u64)> {
    let changed = meta.modified()?.duration_since(UNIX_EPOCH);
    Ok((meta.len(), changed.map_or(0, |at| at.as_nanos() as u64)))
}

impl List {
    fn read(dir: &str) -> Option<Self> {
        serde_json::from_slice(&fs::read(format!("{dir}/../list.json")).ok()?).ok()
    }
    fn write(&self, dir: &str) {
        let path = format!("{dir}/../list.json");
        if let Ok(bytes) = serde_json::to_vec(self) {
            let _ = write_staged(&path, &bytes, |_| Ok(()), || Ok(true), false);
        }
    }
}

/// Reads the listed threads of a folder and opens only the files that have changed.
pub(super) struct Reader<'a> {
    dir: &'a str,
    before: BTreeMap<String, Row>,
    now: List,
    changed: bool,
    text: Vec<u8>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(dir: &'a str) -> Self {
        let program = std::env::current_exe().and_then(|path| stamp(&path.metadata()?));
        let program = program.unwrap_or_default();
        let mut now = List::read(dir).unwrap_or_default();
        let mut before = mem::take(&mut now.rows);
        if now.program != program {
            before.clear()
        }
        now.program = program;
        Self {
            dir,
            before,
            now,
            changed: false,
            text: Vec::new(),
        }
    }

    pub(super) fn thread(&mut self, name: &str, path: &Path) -> io::Result<Thread> {
        let meta = path.metadata()?;
        let (bytes, changed) = stamp(&meta)?;
        let known = self.before.remove(name);
        if let Some(row) = known.filter(|row| (row.bytes, row.changed) == (bytes, changed)) {
            let thread = row.thread.clone();
            self.now.rows.insert(name.into(), row);
            return Ok(thread);
        }
        let thread = read_listed(path, false, &mut self.text)?;
        let settled = meta.modified()?.elapsed().is_ok_and(|age| age > SETTLED);
        if settled && thread.away.is_some() {
            self.changed = true;
            let row = Row {
                bytes,
                changed,
                thread: thread.clone(),
            };
            self.now.rows.insert(name.into(), row);
        }
        Ok(thread)
    }

    pub(super) fn finish(self) {
        if self.changed || !self.before.is_empty() {
            let _gate = gate();
            self.now.write(self.dir)
        }
    }
}

/// Removes a deleted thread from the list.
pub(crate) fn forget_listed(dir: &str, id: u64) {
    let _gate = gate();
    if let Some(mut list) = List::read(dir)
        && list.rows.values().any(|row| row.thread.id == id)
    {
        list.rows.retain(|_, row| row.thread.id != id);
        list.write(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;
    use std::time::SystemTime;

    #[test]
    fn a_changed_file_is_read_again_and_a_deleted_thread_leaves_the_list() -> io::Result<()> {
        let temp = TempDir::new()?;
        let dir = &temp.timeline();
        let write = |id: u64, title: &str, age: u64| {
            let mut t = Thread::new(id, title, Setup::default());
            t.origin = (id == 2).then_some(1);
            t.push(EntryKind::Prompt, Agent::Claude, "Go");
            save(dir, &t)?;
            let path = format!("{dir}/{id}.json");
            let file = fs::File::options().write(true).open(path)?;
            file.set_modified(SystemTime::now() - Duration::from_secs(age))
        };
        write(1, "One", 60)?;
        write(2, "Two", 60)?;
        write(3, "New", 0)?;
        let first = load(dir);
        assert_eq!(first[1].origin, Some(1));
        assert_eq!(first[2].origin, None);
        let list = format!("{dir}/../list.json");
        let kept = fs::read_to_string(&list)?;
        assert!(kept.contains("One") && kept.contains("Two") && !kept.contains("New"));
        assert_eq!(load(dir), first);

        write(1, "Six", 50)?;
        assert_eq!(load(dir)[2].title, "Six");
        archive(dir, 2)?;
        delete_archived(dir, 2)?;
        let kept = fs::read_to_string(&list)?;
        assert!(kept.contains("Six") && !kept.contains("Two"));
        fs::write(&list, "{")?;
        assert_eq!(load(dir).len(), 2);
        Ok(())
    }
}
