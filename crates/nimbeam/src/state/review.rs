use crate::*;
use nimbeam_core::{Change, CommitDraft, LineKind, Report, Scope};
use nimbeam_locale::t;
use std::collections::{BTreeMap, HashSet};
use std::mem::take;
pub struct Review {
    pub open: bool,
    pub scope: Scope,
    pub menu: bool,
    pub ignore: bool,
    pub writing: Option<NoteField>,
    /// The changes that the user edits. They stay while the review is closed.
    pub edits: Vec<HunkField>,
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
    pub opened: BTreeMap<String, DiffContext>,
    pub offset: f32,
    pub height: f32,
    pub reveal: Option<f32>,
    /// The offset at which the open file was before it is read again.
    pub back: Option<f32>,
    /// The saved change, whose button gets the focus once the file is read again.
    pub saved: Option<usize>,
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
    /// The id and text submitted for saving.
    pub edit: Option<(String, String)>,
}
pub struct HunkField {
    pub thread: u64,
    pub repo: String,
    /// The path in the repository.
    pub path: String,
    pub id: String,
    pub edit: nimbeam_core::HunkEdit,
    pub field: String,
    pub saving: bool,
    /// The matching hunk in the last reading of this file.
    pub place: Option<usize>,
}
impl HunkField {
    pub fn is_changed(&self) -> bool {
        self.saving || self.field != self.edit.text
    }
    pub fn rows(&self) -> usize {
        (self.field.split('\n').count() + 1).clamp(3, 14)
    }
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
            edits: Vec::new(),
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
            opened: BTreeMap::new(),
            offset: 0.,
            height: 0.,
            reveal: None,
            back: None,
            saved: None,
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
    pub fn close_saved_edits(&mut self, thread: u64, k: usize) -> bool {
        if self.scope != Scope::Working || self.edits.is_empty() {
            return false;
        }
        let mut dirty = false;
        let file = &self.report.changes[k];
        self.edits.retain_mut(|e| {
            if e.thread != thread || e.repo != self.repo || e.path != file.path {
                return true;
            }
            e.place = file.hunks.iter().position(|h| h.id == e.id);
            if self.ignore || e.saving || !e.is_changed() {
                return true;
            }
            for (index, h) in file.hunks.iter().enumerate() {
                if !h.id.is_empty()
                    && let Some(now) = file.edit(h)
                    && now.same_place(&e.edit)
                {
                    if now.text == e.field {
                        dirty = true;
                        return false;
                    }
                    e.place.get_or_insert(index);
                    if now.text == e.edit.text {
                        dirty |= e.id != h.id || e.edit != now;
                        e.id.clone_from(&h.id);
                        e.edit = now;
                        e.place = Some(index);
                    }
                    break;
                }
            }
            true
        });
        dirty
    }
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
            self.opened.clear();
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
            edits: take(&mut self.edits),
            scanning: self.scanning,
            applying: self.applying.take(),
            ..Self::default()
        }
    }
    pub fn change_repo(&mut self, name: String) {
        self.opened.clear();
        self.grid.context = DiffContext::default();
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
    fn open_path(&self) -> Option<String> {
        Some(self.report.changes.get(self.selected?)?.path.clone())
    }
    fn remember_gaps(&mut self) {
        if let Some(path) = &self.open_file
            && !self.grid.context.shown.is_empty()
        {
            let mut folded = self.grid.context.clone();
            folded.text = None;
            self.opened.insert(path.clone(), folded);
        }
    }
    pub fn select_file(&mut self, index: Option<usize>) {
        self.back = None;
        if let Some(file) = self.selected {
            self.find.set_grid(file, Some(&self.grid), None);
            self.remember_gaps();
        }
        let context = take(&mut self.grid.context);
        if let Some(old) = self.selected.and_then(|i| self.report.changes.get_mut(i)) {
            old.fold()
        }
        self.selected = index.filter(|&i| i < self.report.changes.len());
        self.load = self.selected;
        self.open_file = self.selected.map(|i| self.report.changes[i].path.clone());
        self.grid.clear();
        if let Some(path) = &self.open_file {
            self.grid.context = self.opened.remove(path).unwrap_or_default();
            if self.grid.context.mark == context.mark {
                self.grid.context.text = context.text;
            }
            self.scanning = true
        } else {
            self.grid.context = context;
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
    fn in_open_file(&self, e: &HunkField) -> bool {
        let r = &self.review;
        Some(e.thread) == self.current && e.repo == r.repo && Some(&e.path) == r.open_file.as_ref()
    }
    /// The edit with this id in the open file.
    pub fn edit_at(&self, id: &str) -> Option<usize> {
        self.review
            .edits
            .iter()
            .position(|e| e.id == id && self.in_open_file(e))
    }
    /// The edit below the head of a change.
    pub fn edit_below(&self, hunk: usize) -> Option<&HunkField> {
        let r = &self.review;
        if r.scope != Scope::Working {
            return None;
        }
        let hunks = &r.report.changes.get(r.selected?)?.hunks;
        let id = &hunks.get(hunk)?.id;
        r.edits
            .iter()
            .filter(|e| e.place == Some(hunk) && self.in_open_file(e))
            .max_by_key(|e| e.id == *id)
    }
    /// The height of an edit below the head of its change.
    pub fn edit_height(&self, e: &HunkField) -> f32 {
        e.rows() as f32 * self.code_step() + 62.
    }
    pub fn remove_saved_edit(&mut self, k: usize) -> HunkField {
        let r = &self.review;
        let edit = &r.edits[k];
        let height = self.edit_height(edit);
        if let Some(file) = r.selected
            && r.grid.edit_rows.iter().any(|&at| {
                let row = &r.grid.rows[at];
                let line = &r.grid.lines[row.line];
                let top = file as f32 * FILE_STEP + 50. + row.top;
                let header = if r.grid.joined(line) { 0. } else { 28. };
                top + header + height <= r.offset
                    && self
                        .edit_below(line.index)
                        .is_some_and(|e| std::ptr::eq(e, edit))
            })
        {
            self.review.offset -= height;
            self.review.reveal = Some(self.review.offset);
        }
        self.review.edits.remove(k)
    }
    /// Scrolls so far that an edit in the open file is in view with its buttons.
    pub fn show_edit(&mut self, id: &str) {
        let r = &self.review;
        let shown = |row: &&DiffRow| {
            let line = &r.grid.lines[row.line];
            let edit = (line.kind == LineKind::Place).then(|| self.edit_below(line.index));
            edit.flatten().is_some_and(|e| e.id == id)
        };
        if let (Some(k), Some(row)) = (r.selected, r.grid.rows.iter().find(shown)) {
            let top = k as f32 * FILE_STEP + 50. + row.top;
            let end = top + row.height - r.height;
            if r.height > 0. && end > r.offset {
                self.review.reveal = Some(end.min(top))
            }
        }
    }
    pub fn unsaved_edits(&self) -> impl Iterator<Item = (usize, &HunkField)> {
        let r = &self.review;
        r.edits.iter().enumerate().filter(|(_, e)| {
            r.scope == Scope::Working
                && Some(e.thread) == self.current
                && e.repo == r.repo
                && e.is_changed()
        })
    }
    /// The edits of this thread that no change in the list has room for, with their places.
    pub fn lost_edits(&self) -> impl Iterator<Item = (usize, &HunkField)> {
        let r = &self.review;
        let ready = r.report.tracked && !r.loading && !r.wanted;
        let gone = move |e: &HunkField| {
            let listed = r.report.changes.iter().find(|c| c.path == e.path);
            listed.is_none_or(|c| c.large || !c.mark().is_empty() && e.place.is_none())
        };
        self.unsaved_edits().filter(move |(_, e)| ready && gone(e))
    }
    pub fn can_save_edit(&self) -> bool {
        self.git_ready() && self.review.pending.is_none() && self.review.applying.is_none()
    }
    /// Whether an edit of a change would be lost.
    pub fn has_edits(&self) -> bool {
        let mut edits = self.review.edits.iter();
        edits.any(|e| e.is_changed() && self.stage.find(e.thread).is_some())
    }
    pub fn has_thread_edits(&self, id: u64) -> bool {
        self.review
            .edits
            .iter()
            .any(|e| e.thread == id && e.is_changed())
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
        let old = r.open_path().filter(|_| r.report.scope == report.scope);
        let offset = r.back.unwrap_or(r.offset);
        let context = take(&mut r.grid.context);
        if r.scope != report.scope {
            r.opened.clear();
        }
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
        let same = old.is_some() && old == r.open_path();
        if same {
            r.grid.context = context;
        }
        if let Some(k) = r.selected
            && r.report.changes[k].loaded()
        {
            r.load = None;
            if let Some(thread) = self.current {
                self.composer.drafts.dirty |= r.close_saved_edits(thread, k)
            }
            r.grid.read(&r.report.changes[k]);
            self.layout_review()
        }
        let r = &mut self.review;
        if same {
            if r.grid.rows.is_empty() {
                r.back = Some(offset)
            } else {
                r.reveal = Some(offset)
            }
        }
        r.find.restart();
        r.find.keep_place = same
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
                edit: None,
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
    Expand(usize, bool),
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
        Inspect::Scope(scope) => {
            if r.scope != scope {
                r.opened.clear();
            } else {
                r.remember_gaps();
            }
            r.scope = scope
        }
        Inspect::Whitespace => {
            r.remember_gaps();
            r.ignore = !r.ignore
        }
        Inspect::Expand(gap, all) => {
            let Some(k) = r.selected else { return };
            let Some(&Some(count)) = r.grid.hidden.get(gap) else {
                return;
            };
            let shown = r.grid.context.shown.entry(r.grid.gaps[gap]).or_default();
            *shown += if all { count } else { count.min(EXPAND_LINES) };
            r.load = Some(k);
            r.scanning = true;
            return;
        }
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
