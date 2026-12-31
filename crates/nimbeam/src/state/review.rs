use crate::*;
use nimbeam_core::{Change, CommitDraft, Report, Scope};
use nimbeam_locale::t;
use std::collections::{BTreeMap, HashSet};
use std::mem::take;
pub struct Review {
    pub open: bool,
    pub scope: Scope,
    pub menu: bool,
    pub ignore: bool,
    pub writing: Option<NoteField>,
    pub wanted: bool,
    pub scanning: bool,
    /// Whether the last attempt to list the changes has failed.
    pub failed: bool,
    pub report: Report,
    /// The repository below the folder whose changes are shown, if the folder is in none itself.
    pub repo: String,
    /// All of those repositories with the number of files changed in each.
    pub repos: Vec<(String, usize)>,
    pub loading: bool,
    pub load: Option<usize>,
    pub selected: Option<usize>,
    pub find: DiffFind,
    pub grid: DiffGrid,
    pub offset: f32,
    pub height: f32,
    pub reveal: Option<f32>,
    /// The paths below the folder of the thread that are not committed.
    pub excluded: Vec<String>,
    /// The files whose changes the user has reviewed.
    pub seen: HashSet<String>,
    /// The files whose review marks change once they are read.
    pub marking: Vec<String>,
    /// Whether the next report opens at the first file that was not reviewed.
    pub resume: bool,
    pub message: String,
    pub open_file: Option<String>,
    pub commits: BTreeMap<String, CommitDraft>,
    pub pending: Option<Patch>,
    pub applying: Option<Patch>,
}
pub struct Patch {
    pub text: String,
    pub reverse: bool,
    pub thread: u64,
    pub repo: String,
}
pub fn untracked() -> Report {
    Report {
        tracked: false,
        ..Report::default()
    }
}
impl Default for Review {
    fn default() -> Self {
        Self {
            open: false,
            scope: Scope::Working,
            menu: false,
            ignore: false,
            writing: None,
            wanted: false,
            scanning: false,
            failed: false,
            report: untracked(),
            repo: String::new(),
            repos: Vec::new(),
            loading: false,
            load: None,
            selected: None,
            find: DiffFind::default(),
            grid: DiffGrid::default(),
            offset: 0.,
            height: 0.,
            reveal: None,
            excluded: Vec::new(),
            seen: HashSet::new(),
            marking: Vec::new(),
            resume: false,
            message: String::new(),
            open_file: None,
            commits: BTreeMap::new(),
            pending: None,
            applying: None,
        }
    }
}
impl Review {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.wanted = self.open;
        self.resume = self.open;
        self.marking.clear();
        if !self.open {
            self.menu = false;
            self.writing = None;
            self.report = untracked();
            self.find = DiffFind::default();
            self.grid = DiffGrid::default();
            self.selected = None;
            self.load = None;
            self.pending = None
        }
    }
    pub fn close(&mut self) {
        *self = Self {
            repo: take(&mut self.repo),
            message: take(&mut self.message),
            excluded: take(&mut self.excluded),
            commits: take(&mut self.commits),
            scanning: self.scanning,
            applying: self.applying.take(),
            ..Self::default()
        }
    }
    pub fn change_repo(&mut self, name: String) {
        if !self.message.is_empty() || !self.excluded.is_empty() {
            self.commits.insert(
                take(&mut self.repo),
                CommitDraft {
                    message: take(&mut self.message),
                    excluded: take(&mut self.excluded),
                },
            );
        }
        self.repo = name;
        if let Some(draft) = self.commits.remove(&self.repo) {
            self.message = draft.message;
            self.excluded = draft.excluded
        }
    }
    pub fn select_file(&mut self, index: Option<usize>) {
        if let Some(old) = self.selected.and_then(|i| self.report.changes.get_mut(i)) {
            old.fold()
        }
        self.selected = index.filter(|&i| i < self.report.changes.len());
        self.load = self.selected;
        self.open_file = self.selected.map(|i| self.report.changes[i].path.clone());
        self.grid.clear();
        if self.selected.is_some() {
            self.scanning = true
        }
    }
    pub fn unfold(&mut self, path: &str) {
        let Some(k) = self.report.changes.iter().position(|c| c.path == path) else {
            return;
        };
        if self.selected == Some(k) {
            self.select_file(None)
        } else {
            if self.selected.is_some_and(|old| old < k) {
                self.reveal = Some(k as f32 * FILE_STEP)
            }
            self.select_file(Some(k))
        }
    }
    /// Opens the next file after `from` that was not reviewed, or folds the open one.
    pub fn next_unseen(&mut self, from: usize) {
        let files = &self.report.changes;
        let mut order = (from..files.len()).chain(0..from.min(files.len()));
        let next = order.find(|&k| !files[k].large && !self.seen.contains(&files[k].path));
        self.reveal = next.map(|k| k as f32 * FILE_STEP).or(self.reveal);
        self.select_file(next)
    }
    /// The name under which the mark of a file or a change is kept.
    pub fn mark_of(&self, id: &str) -> String {
        own_mark(&self.repo, id)
    }
}
pub fn listed_path(repo: &str, path: &str) -> String {
    match repo {
        "" => path.into(),
        repo => format!("{repo}/{path}"),
    }
}
pub fn own_mark(repo: &str, id: &str) -> String {
    match repo {
        "" => id.into(),
        repo => format!("{repo} {id}"),
    }
}
impl State {
    /// The folder of the repository whose changes are shown.
    pub fn review_folder(&self, i: usize) -> String {
        nimbeam_core::below(&self.stage.threads[i].folder, &self.review.repo)
    }
    /// The path of a changed file below the folder of the thread.
    pub fn listed_path(&self, path: &str) -> String {
        listed_path(&self.review.repo, path)
    }
    /// Whether a changed file goes into the next commit.
    pub fn included(&self, path: &str) -> bool {
        !self.review.excluded.contains(&self.listed_path(path))
    }
    /// Marks a file as reviewed, or takes the mark back. A file that is not open is read first.
    pub fn mark_file(&mut self, path: &str) {
        let r = &mut self.review;
        let Some(k) = r.report.changes.iter().position(|c| c.path == path) else {
            return;
        };
        if r.selected == Some(k) && r.report.changes[k].loaded() {
            let change = r.report.changes[k].clone();
            self.file_marked(k, &change)
        } else if let Some(k) = r.marking.iter().position(|p| p == path) {
            r.marking.remove(k);
        } else {
            r.marking.push(path.into());
            r.scanning = true
        }
    }
    pub fn file_marked(&mut self, k: usize, change: &Change) {
        let Some(i) = self.at() else { return };
        let r = &mut self.review;
        let Some(listed) = r.report.changes.get_mut(k) else {
            return;
        };
        let same = |c: &Change| (c.path.clone(), c.added, c.removed);
        if change.mark().is_empty() {
            listed.large = change.large;
            self.notice = t!("This file is too large to be marked.").into();
            return;
        }
        if same(listed) != same(change) {
            r.wanted = true;
            return;
        }
        if r.selected != Some(k) {
            *listed = change.clone();
            listed.fold()
        }
        let seen = r.seen.contains(&change.path);
        let t = &mut self.stage.threads[i];
        let marks = change.hunks.iter().map(|h| h.id.as_str());
        let marks = marks.chain([change.mark()]).filter(|m| !m.is_empty());
        let marks: HashSet<_> = marks.map(|m| own_mark(&r.repo, m)).collect();
        t.accepted.retain(|x| !marks.contains(x));
        if !seen {
            t.accepted.extend(marks)
        }
        self.stage.saves.push(t.id);
        if seen {
            r.seen.remove(&change.path);
        } else {
            r.seen.insert(change.path.clone());
            if r.selected == Some(k) {
                r.next_unseen(k + 1)
            }
        }
    }
    /// Keeps the mark of a file in step with those of its changes.
    pub fn count_hunks(&mut self, k: usize) {
        let Some(i) = self.at() else { return };
        let r = &mut self.review;
        let Some(change) = r.report.changes.get(k) else {
            return;
        };
        if change.hunks.is_empty() || change.hunks.iter().any(|h| h.id.is_empty()) {
            return;
        }
        let t = &mut self.stage.threads[i];
        let known: HashSet<_> = t.accepted.iter().map(String::as_str).collect();
        let all = change
            .hunks
            .iter()
            .all(|h| known.contains(&*r.mark_of(&h.id)));
        if all == r.seen.contains(&change.path) {
            return;
        }
        let mark = r.mark_of(change.mark());
        t.accepted.retain(|x| *x != mark);
        if all {
            t.accepted.push(mark);
            r.seen.insert(change.path.clone());
        } else {
            r.seen.remove(&change.path);
        }
        self.stage.saves.push(t.id)
    }
    pub fn undo_reject(&self) -> Option<&Patch> {
        let id = self.current?;
        self.history
            .rejected
            .iter()
            .find(|p| p.thread == id && p.repo == self.review.repo)
    }
    pub fn can_apply(&self) -> bool {
        !self.review.ignore && self.git_ready()
    }
    pub fn git_ready(&self) -> bool {
        let r = &self.review;
        r.open
            && r.report.tracked
            && r.scope == Scope::Working
            && !r.loading
            && !r.wanted
            && self
                .at()
                .is_some_and(|i| self.can_restore(&self.stage.threads[i].folder))
    }
    pub fn show_report(&mut self, report: Report) {
        let r = &mut self.review;
        r.scope = report.scope;
        r.report = report;
        r.selected = None;
        r.load = None;
        r.grid.clear();
        r.loading = false;
        r.failed = false;
        let open = r.open_file.take();
        let resumed = std::mem::take(&mut r.resume) && !r.seen.is_empty();
        let left = |path: &String| {
            !r.seen.contains(path) && r.report.changes.iter().any(|c| c.path == *path)
        };
        if resumed && !open.as_ref().is_some_and(left) {
            r.next_unseen(0)
        } else if let Some(path) = open {
            r.unfold(&path)
        }
        if let Some(k) = r.selected
            && r.report.changes[k].loaded()
        {
            r.load = None;
            r.grid.read(&r.report.changes[k]);
            self.layout_review()
        }
        self.review.find.restart()
    }
}
pub fn decide(s: &mut State, file: usize, hunk: usize, id: &str, reject: bool) {
    let Some(i) = s.at() else { return };
    let r = &s.review;
    let Some(change) = r.report.changes.get(file) else {
        return;
    };
    let Some(h) = change.hunks.get(hunk) else {
        return;
    };
    if r.selected != Some(file)
        || r.scope != Scope::Working
        || id.is_empty()
        || h.id != id
        || !r.report.tracked
    {
        return;
    }
    if reject {
        if s.can_apply() {
            s.review.pending = Some(Patch {
                text: change.patch(h),
                reverse: true,
                thread: s.stage.threads[i].id,
                repo: s.review.repo.clone(),
            })
        }
    } else {
        let id = s.review.mark_of(id);
        let t = &mut s.stage.threads[i];
        if t.accepted.contains(&id) {
            t.accepted.retain(|x| *x != id)
        } else {
            t.accepted.push(id)
        }
        s.stage.saves.push(t.id);
        s.count_hunks(file)
    }
}
pub enum Inspect {
    Menu,
    Repository(String),
    Scope(Scope),
    Whitespace,
    Split,
    Page(bool),
    Find,
    Query(String),
    Move(bool),
    Close,
}
pub fn inspect(s: &mut State, action: Inspect) {
    let step = s.code_step();
    let r = &mut s.review;
    if !r.open {
        return;
    }
    match action {
        Inspect::Menu => {
            r.menu = !r.menu;
            if r.menu {
                s.focus = Some(Focus::Menu("working"))
            }
            return;
        }
        Inspect::Repository(name) => {
            r.change_repo(name);
            r.resume = true
        }
        Inspect::Scope(scope) => r.scope = scope,
        Inspect::Whitespace => r.ignore = !r.ignore,
        Inspect::Split => {
            s.settings.prefs.split_diff = !s.settings.prefs.split_diff;
            s.save_settings = true;
            return;
        }
        Inspect::Page(down) => {
            let distance = step.max(r.height - step);
            r.reveal = Some((r.offset + if down { distance } else { -distance }).max(0.));
            return;
        }
        Inspect::Find => {
            r.find.open = true;
            s.focus = Some(Focus::Menu("diff_find"));
            return;
        }
        Inspect::Query(change) => {
            r.find.field = change;
            r.find.restart();
            r.scanning = true;
            return;
        }
        Inspect::Move(back) => {
            let n = r.find.hits.len();
            if n > 0 {
                r.find.current = (r.find.current + if back { n - 1 } else { 1 }) % n;
                r.goto_hit()
            }
            s.focus = Some(Focus::Menu("diff_find"));
            return;
        }
        Inspect::Close => {
            r.find = DiffFind::default();
            s.focus = Some(Focus::Menu("source"));
            return;
        }
    }
    r.wanted = true;
    r.marking.clear();
    r.reveal = Some(0.);
    r.report = untracked();
    r.find.restart();
    r.selected = None;
    r.load = None;
    r.grid.clear();
    s.focus = Some(Focus::Menu("source"))
}
