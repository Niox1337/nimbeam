use super::*;
use nimbeam_core::{CommandResult, FolderState, Output, find_outputs, output_names};

/// How old the state of the files can be while the results are on screen.
pub const RESULT_AGE: std::time::Duration = std::time::Duration::from_secs(3);

/// What is known of the files of the open thread, which tells whether results are still right.
#[derive(Default)]
pub struct Results {
    /// A folder and the state of its files.
    now: (String, String),
    pub wanted: bool,
}

/// The reads of files at the end of turns and for the results of commands.
#[derive(Default)]
pub struct ResultReads {
    /// When the work of each busy thread began, and at which entry.
    began: HashMap<u64, (u64, usize)>,
    outputs: Vec<(u64, usize, Worker<Vec<Output>>)>,
    state: Option<(String, Worker<FolderState>)>,
    front: bool,
    /// When the state was last asked for.
    asked: Option<std::time::Instant>,
}

/// The state of the files of a folder, which is empty when Git does not know it.
pub fn files_now(folder: &str) -> FolderState {
    folder_state(folder, 0, 0).unwrap_or_default()
}

/// A command of the user that runs, with the state of the files at its start.
pub struct CommandRun {
    pub service: u32,
    folder: String,
    start: FolderState,
    reading: Option<Worker<FolderState>>,
    /// The result that only waits for the state of the files at the end.
    ended: Option<CommandResult>,
    /// An agent has worked in the folder meanwhile.
    shared: bool,
}

impl CommandRun {
    pub fn new(service: u32, folder: &str, notify: &Notify) -> Self {
        let mut run = Self {
            service,
            folder: folder.into(),
            start: FolderState::default(),
            reading: None,
            ended: None,
            shared: false,
        };
        run.read(notify);
        run
    }

    fn read(&mut self, notify: &Notify) {
        let folder = self.folder.clone();
        self.reading = Worker::start(notify, move || files_now(&folder)).ok()
    }

    /// Follows the run, whose end is `None` while it goes on. Returns whether there is more to do.
    pub fn follow(
        &mut self,
        s: &mut State,
        notify: &Notify,
        thread: u64,
        command: &str,
        end: Option<i32>,
    ) -> bool {
        let threads = s.stage.threads.iter().filter(|t| t.folder == self.folder);
        self.shared |= threads.into_iter().any(|t| s.stage.busy(t.id));
        let read = match self.reading.as_ref().map(Worker::result) {
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return true,
            read => read.and_then(Result::ok).unwrap_or_default(),
        };
        if let Some(mut result) = self.ended.take() {
            // New files are what the command has written. Others can have changed after it read them.
            let same = read.known == self.start.known;
            let added: HashSet<_> = read.added.iter().collect();
            let kept = self.start.added.iter().all(|file| added.contains(file));
            let own = !self.shared && same && kept;
            // A new file that has changed is an output of the command or an edit of the user.
            if !same || kept {
                result.files.clone_from(&self.start.now)
            }
            s.note_result(thread, result);
            if own {
                // What held for the files at the start also holds with the new ones.
                let here = |t: &&mut nimbeam_core::Thread| t.folder == self.folder;
                for t in s.stage.threads.iter_mut().filter(here) {
                    let valid = |r: &&mut CommandResult| r.files == self.start.now;
                    for r in t.results.iter_mut().filter(valid) {
                        r.files.clone_from(&read.now)
                    }
                    s.stage.saves.push(t.id)
                }
            }
            s.results.now = (self.folder.clone(), read.now);
            return false;
        }
        if self.reading.take().is_some() {
            self.start = read
        }
        if let Some(code) = end {
            let result = CommandResult {
                command: command.into(),
                code,
                at_ms: s.now_ms,
                files: String::new(),
            };
            s.note_result(thread, result.clone());
            self.ended = Some(result);
            self.read(notify)
        }
        true
    }
}

impl State {
    /// How the last run of a command in a folder has ended, and whether files have changed since if
    /// that is known.
    pub fn command_result(
        &self,
        folder: &str,
        command: &str,
    ) -> Option<(&CommandResult, Option<bool>)> {
        let here = self.stage.threads.iter().filter(|t| t.folder == folder);
        let results = here.flat_map(|t| &t.results);
        let last = results
            .filter(|r| r.command == command)
            .max_by_key(|r| r.at_ms)?;
        let (known, files) = &self.results.now;
        let comparable =
            known == folder && !files.is_empty() && !last.files.is_empty() && !is_cut_off(folder);
        Some((last, comparable.then(|| *files != last.files)))
    }

    /// Notes how a command of the user has ended.
    pub fn note_result(&mut self, thread: u64, result: CommandResult) {
        if let Some(i) = self.stage.find(thread) {
            let results = &mut self.stage.threads[i].results;
            results.retain(|r| r.command != result.command);
            results.push(result);
            self.stage.saves.push(thread)
        }
    }
}

/// Finds the documents of turns that have just ended.
pub fn output_work(s: &mut State, reads: &mut ResultReads, notify: &Notify) {
    for seat in &s.stage.live {
        reads.began.entry(seat.thread).or_insert_with(|| {
            let t = s.stage.threads.iter().find(|t| t.id == seat.thread);
            let prompt = |t: &Thread| t.entries.iter().rposition(|e| e.kind == EntryKind::Prompt);
            (s.now_ms, t.and_then(prompt).unwrap_or_default())
        });
    }
    let ended: Vec<_> = reads.began.extract_if(|&id, _| !s.stage.busy(id)).collect();
    for (id, (since, first)) in ended {
        let thread = s.stage.threads.iter().find(|t| t.id == id);
        let Some(t) = thread.filter(|t| !nimbeam_core::is_remote(&t.folder)) else {
            continue;
        };
        if let Some((entry, names)) = output_names(t, first, s.stage.tools.get(&id)) {
            let folder = t.folder.clone();
            let find = move || find_outputs(&folder, &names, since);
            let worker = Worker::start(notify, find);
            reads
                .outputs
                .extend(worker.ok().map(|worker| (id, entry, worker)))
        }
    }
    reads.outputs.retain(|(id, entry, worker)| {
        let found = match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            found => found.unwrap_or_default(),
        };
        if let Some(i) = s.stage.find(*id).filter(|_| !found.is_empty())
            && let Some(e) = s.stage.threads[i].entries.get_mut(*entry)
            && matches!(e.kind, EntryKind::Reply | EntryKind::Score)
        {
            e.outputs = found;
            e.rev = e.rev.wrapping_add(1);
            s.stage.saves.push(*id)
        }
        false
    });
}

/// Reads the state of the files of the open thread when a result of a command depends on it.
pub fn result_work(s: &mut State, reads: &mut ResultReads, notify: &Notify) {
    if let Some((folder, worker)) = &reads.state {
        match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            files => s.results.now = (folder.clone(), files.unwrap_or_default().now),
        }
        reads.state = None
    }
    let returns = s.front && !reads.front;
    reads.front = s.front;
    let Some(t) = s.at().map(|i| &s.stage.threads[i]) else {
        return;
    };
    let idle = !s.stage.busy(t.id);
    let unknown = s.results.now.0 != t.folder;
    let stale = reads.asked.is_none_or(|at| at.elapsed() >= RESULT_AGE);
    let shown = s.project.menu == Some(ProjectMenu::Commands) && stale;
    let due =
        take(&mut s.results.wanted) || shown || idle && (unknown || returns || s.reading.refresh);
    let commands = s.settings.project(t.home()).map(|p| &p.commands);
    let known = |c: &ProjectCommand| s.command_result(&t.folder, &c.command).is_some();
    if !due || is_cut_off(&t.folder) || !commands.is_some_and(|all| all.iter().any(known)) {
        return;
    }
    let (folder, read) = (t.folder.clone(), t.folder.clone());
    let worker = Worker::start(notify, move || files_now(&read)).ok();
    reads.asked = Some(std::time::Instant::now());
    reads.state = worker.map(|worker| (folder, worker))
}

#[cfg(test)]
mod tests {
    use super::super::test_helper::*;
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_result_outlives_new_files_of_its_command_but_no_edit() -> Result {
        let temp = TempDir::new()?;
        let folder = &temp.0;
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.args(["-c", "user.name=a", "-c", "user.email=a@b"]);
            assert!(
                git.current_dir(folder)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-q"]);
        fs::write(format!("{folder}/a.txt"), "one")?;
        git(&["add", "."]);
        git(&["commit", "-qm", "one"]);
        let mut s = sample();
        let id = s.stage.threads[0].id;
        s.stage.threads[0].folder.clone_from(folder);
        let notify: Notify = std::sync::Arc::new(|| ());
        let run = |s: &mut State, command: &str, write: &[(&str, &str)]| {
            let mut run = CommandRun::new(1, folder, &notify);
            while run.reading.is_some() {
                assert!(run.follow(s, &notify, id, command, None));
                std::thread::sleep(Duration::from_millis(5))
            }
            for (name, text) in write {
                fs::write(format!("{folder}/{name}"), text).unwrap()
            }
            while run.follow(s, &notify, id, command, Some(0)) {
                std::thread::sleep(Duration::from_millis(5))
            }
        };
        let changed = |s: &State, command| s.command_result(folder, command).unwrap().1;
        run(&mut s, "test", &[]);
        run(&mut s, "lint", &[("new.log", "x")]);
        assert!(changed(&s, "test") == Some(false) && changed(&s, "lint") == Some(false));
        run(&mut s, "build", &[("a.txt", "two")]);
        assert!(changed(&s, "test") == Some(true) && changed(&s, "build") == Some(true));
        fs::write(format!("{folder}/new.log"), "y")?;
        run(&mut s, "slow", &[("new.log", "z")]);
        assert_eq!(changed(&s, "slow"), None);
        s.results.now.1.clear();
        assert_eq!(changed(&s, "build"), None);
        Ok(())
    }
}
