use super::*;
use crate::listed_path;
use nimbeam_core::{
    Change, GitError, GitReply, GitRequest, GitWork, LineKind, Report, Sources, below, git_worker,
    load_change, load_marks,
};
use nimbeam_link::{Changes, File, Line, Place};
use std::sync::mpsc;

const READ: &str = mark!("Could not read changes. Check on the computer.");
const BUSY: &str = mark!("Wait for the folder to be free.");
const LARGE: &str = mark!("Review large files on the computer.");

/// Uses the desktop Git worker for both local and SSH folders.
pub(super) fn git(folder: &str, work: GitWork, login: Option<&str>) -> Result<GitReply, Outcome> {
    let (send, requests) = mpsc::channel();
    let (replies, receive) = mpsc::channel();
    let failed = || refused(mark!("Git failed. Check on the computer."));
    send.send(GitRequest {
        folder: folder.into(),
        work,
        path: login.map(str::to_owned),
    })
    .map_err(|_| failed())?;
    drop(send);
    git_worker(requests, replies);
    match receive.recv() {
        Ok(GitReply::Untrusted(_)) => Err(refused(TRUST)),
        Ok(GitReply::Failed(why)) if !why.trim().is_empty() => {
            Err(Outcome::Refused(headline(&why, 200)))
        }
        Ok(GitReply::Failed(_)) | Err(_) => Err(failed()),
        Ok(reply) => Ok(reply),
    }
}

pub(super) fn free(s: &State, folder: &str) -> bool {
    s.can_restore(folder)
        && !s.pull.creating
        && s.git.first.is_none()
        && s.history.ending == 0
        && s.history.pruning.is_none()
        && !crate::overlaps_restore(s, folder)
        && !s
            .history
            .active
            .keys()
            .chain(s.guard.play.iter())
            .any(|&id| {
                s.stage
                    .find(id)
                    .is_some_and(|i| crate::overlaps(folder, &s.stage.threads[i].folder))
            })
}

fn mark(marks: &RandomState, folder: &str, thread: u64, report: &Report) -> String {
    let files: Vec<_> = report.changes.iter().map(Change::selection).collect();
    let bytes = serde_json::to_vec(&(folder, thread, &report.head, &report.branch, files))
        .unwrap_or_default();
    format!("{:x}", marks.hash_one(bytes))
}

/// The changes as a phone has seen them. The files have no lines, but the marks of what is in them.
pub(super) struct Snapshot {
    folder: String,
    /// The repository below the folder, if the folder is in none itself.
    repo: String,
    report: Report,
    changes: Changes,
}

fn read(marks: &RandomState, folder: String, thread: u64) -> Result<Snapshot, GitError> {
    let sources = Sources {
        thread,
        ..Sources::default()
    };
    let listed = crate::list_folder(&folder, "", |_| sources.clone())?;
    let (mut report, repo) = (listed.report, listed.repo);
    let place = below(&folder, &repo);
    if !report.changes.is_empty() {
        report.changes = load_marks(&place, &report.comparison, &report.changes)?
    }
    let file = |f: &Change| File {
        path: listed_path(&repo, &f.path),
        added: f.added,
        removed: f.removed,
    };
    let changes = Changes {
        thread,
        ready: true,
        seen: mark(marks, &place, thread, &report),
        branch: match &*repo {
            "" => report.branch.clone(),
            name => format!("{name} · {}", report.branch),
        },
        files: report.changes.iter().map(file).collect(),
        blocked: if report.tracked {
            ""
        } else {
            t!("Not a Git folder.")
        }
        .into(),
    };
    Ok(Snapshot {
        folder,
        repo,
        report,
        changes,
    })
}

#[derive(Default)]
pub(super) struct Review {
    folder: String,
    run: Option<u64>,
    writing: bool,
    wanted: bool,
    began: u64,
    due: u64,
    worker: Option<Worker<Result<Snapshot, GitError>>>,
    current: Option<Arc<Snapshot>>,
    failed: bool,
    sent: Option<Changes>,
}

impl Review {
    pub fn refresh(&mut self) {
        (self.wanted, self.due) = (true, 0)
    }

    /// The changes under a mark, as long as they are the last ones that were read.
    pub fn seen(&self, thread: u64, mark: &str) -> Option<Arc<Snapshot>> {
        self.current
            .clone()
            .filter(|now| now.changes.thread == thread && now.changes.seen == mark)
    }

    /// Reads again when something may have changed. Returns when it wants to look again.
    pub fn poll(
        &mut self,
        s: &State,
        thread: u64,
        now: u64,
        notify: &Notify,
        marks: &RandomState,
    ) -> Option<u64> {
        let i = s.stage.find(thread)?;
        let folder = &s.stage.threads[i].folder;
        let run = s
            .stage
            .busy(thread)
            .then(|| s.stage.began_ns.get(&thread).copied().unwrap_or_default());
        let writing = s.git.thread == Some(thread) && s.git.busy();
        if self.folder != *folder {
            self.folder.clone_from(folder);
            self.current = None;
            self.refresh()
        } else if self.writing && !writing || self.run.is_some() && self.run != run {
            self.refresh()
        }
        (self.run, self.writing) = (run, writing);
        if let Some(worker) = &self.worker
            && let Some(done) = finished(worker)
        {
            self.worker = None;
            match done {
                Ok(Ok(snap)) if snap.folder == self.folder => {
                    self.current = Some(Arc::new(snap));
                    self.failed = false
                }
                // A file that changes while it is read is read again.
                _ => (self.failed, self.wanted) = (true, true),
            }
            if self.due > 0 {
                self.due = now + (now - self.began).saturating_mul(4).max(3_000_000_000)
            }
        }
        let again = self.wanted || run.is_some();
        if again && self.worker.is_none() && !writing && now >= self.due {
            (self.wanted, self.began, self.due) = (false, now, now + 3_000_000_000);
            let (folder, marks) = (folder.clone(), marks.clone());
            self.worker = Worker::start(notify, move || read(&marks, folder, thread)).ok();
            self.failed |= self.worker.is_none()
        }
        (again && self.worker.is_none() && !writing).then_some(self.due)
    }

    pub fn update(&mut self, s: &State, thread: u64) -> Option<Update> {
        let mut changes = match &self.current {
            Some(now) => now.changes.clone(),
            None if self.failed => Changes {
                blocked: tr(READ).into(),
                ..Changes::default()
            },
            None => Changes::default(),
        };
        changes.thread = thread;
        if changes.ready && changes.blocked.is_empty() && !free(s, &self.folder) {
            changes.blocked = tr(BUSY).into()
        }
        if self.sent.as_ref() == Some(&changes) {
            return None;
        }
        self.sent = Some(changes.clone());
        Some(Update::Changes(changes))
    }
}

fn places(file: &Change) -> Vec<Place> {
    let mut start = 0;
    let language = file_language(&file.path);
    file.hunks
        .iter()
        .map(|h| {
            let mut lines = vec![];
            let mut states = [LexState::default(), LexState::default()];
            let mut numbers = crate::LineNumbers::default();
            for run in &file.runs[start..h.end as usize] {
                for raw in run.text.split('\n') {
                    if run.kind == LineKind::Place {
                        numbers = crate::hunk_numbers(raw);
                        states = Default::default();
                        continue;
                    }
                    let number = numbers.next_line(run.kind, raw);
                    if number > 0 {
                        let (sign, text) = raw.split_at(1);
                        let state = &mut states[usize::from(sign == "-")];
                        let mut spans = spans(&code_line(text, language, state, false));
                        if spans.iter().all(|s| s.tone.is_empty()) {
                            spans.clear()
                        }
                        lines.push(Line {
                            number,
                            sign: sign.into(),
                            text: text.into(),
                            spans,
                        })
                    }
                }
            }
            start = h.end as usize;
            Place {
                id: h.id.clone(),
                lines,
            }
        })
        .collect()
}

impl Snapshot {
    /// The path of a file as phones know it.
    fn listed(&self, file: &Change) -> String {
        listed_path(&self.repo, &file.path)
    }

    /// Reads a file with its lines, unless something else is in it by now.
    fn load(&self, path: &str) -> Result<Change, Outcome> {
        let listed = self.report.changes.iter().find(|f| self.listed(f) == path);
        let listed = listed.ok_or(Outcome::Changed)?;
        load_change(
            &below(&self.folder, &self.repo),
            &self.report.comparison,
            listed,
        )
        .ok()
        .filter(|f| f.selection() == listed.selection())
        .ok_or(Outcome::Changed)
    }

    pub fn file(&self, path: &str) -> Found {
        match self.load(path) {
            Ok(file) if file.large => Found::Nothing(tr(LARGE).into()),
            Ok(file) if file.hunks.is_empty() => Found::Nothing(t!("No text changes.").into()),
            Ok(file) => Found::File(places(&file)),
            Err(_) => Found::Nothing(t!("The file has changed.").into()),
        }
    }

    fn work(&self, action: Action) -> Result<GitWork, Outcome> {
        let report = &self.report;
        match action {
            Action::Commit { paths, message, .. } => {
                let wanted: HashSet<_> = paths.iter().collect();
                let files = report.changes.iter();
                let files = files.filter(|f| wanted.contains(&self.listed(f)));
                let files: Vec<_> = files.map(Change::selection).collect();
                if files.is_empty() || files.len() != paths.len() {
                    return Err(Outcome::Changed);
                }
                Ok(GitWork::Commit {
                    head: report.head.clone(),
                    branch: report.branch.clone(),
                    files,
                    message: message.trim().into(),
                })
            }
            Action::Discard { path, place, .. } => {
                let file = self.load(&path)?;
                let mut matching = file.hunks.iter().filter(|h| h.id == place);
                let h = matching.next().ok_or(Outcome::Changed)?;
                if place.is_empty() || matching.next().is_some() {
                    return Err(refused(mark!("Choose this change on the computer.")));
                }
                Ok(GitWork::Apply {
                    text: file.patch(h),
                    reverse: true,
                })
            }
            _ => Err(Outcome::Gone),
        }
    }
}

/// Commits or takes back what a phone has seen. Git compares the content of the files once more.
pub(super) fn write(
    s: &State,
    snap: Arc<Snapshot>,
    action: Action,
    login: Option<String>,
    notify: &Notify,
    live: std::sync::Weak<()>,
) -> Result<Worker<actions::Completion>, Outcome> {
    let i = s.stage.find(snap.changes.thread).ok_or(Outcome::Gone)?;
    if s.stage.threads[i].folder != snap.folder || !snap.report.tracked {
        return Err(Outcome::Changed);
    }
    if crate::is_cut_off(&snap.folder) {
        return Err(refused(HOST));
    }
    if !free(s, &snap.folder) {
        return Err(refused(BUSY));
    }
    if let Action::Commit { message, .. } = &action
        && (message.trim().is_empty() || message.len() > MESSAGE || message.contains('\0'))
    {
        return Err(refused(mark!("Check the commit message.")));
    }
    Worker::start(notify, move || {
        let work = snap.work(action)?;
        if live.strong_count() == 0 {
            return Err(Outcome::Gone);
        }
        git(&below(&snap.folder, &snap.repo), work, login.as_deref())?;
        Ok(None)
    })
    .map_err(|_| refused(mark!("Could not start Git.")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_commits_only_what_it_has_seen() {
        let marks = RandomState::new();
        let snap = |line: &str| {
            let diff =
                format!("diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-old\n+{line}\n");
            let report = Report {
                changes: nimbeam_core::read_diff(diff.as_bytes(), false),
                ..Report::default()
            };
            let changes = Changes {
                thread: 1,
                seen: mark(&marks, "folder", 1, &report),
                ..Changes::default()
            };
            Snapshot {
                folder: "folder".into(),
                repo: String::new(),
                report,
                changes,
            }
        };
        let old = snap("first").changes.seen;
        let now = Arc::new(snap("other"));
        let review = Review {
            current: Some(now.clone()),
            ..Review::default()
        };
        assert!(review.seen(1, &old).is_none() && review.seen(2, &now.changes.seen).is_none());
        assert!(review.seen(1, &now.changes.seen).is_some());
        let commit = |path: &str| Action::Commit {
            thread: 1,
            seen: String::new(),
            paths: vec![path.into()],
            message: "Save".into(),
        };
        assert!(matches!(now.work(commit("b")), Err(Outcome::Changed)));
        let Ok(GitWork::Commit { files, .. }) = now.work(commit("a")) else {
            panic!("no commit")
        };
        assert_eq!(files, [now.report.changes[0].selection()]);
    }
}
