use crate::*;
use nimbeam_core::{Report, Scope};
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
    pub loading: bool,
    pub load: Option<usize>,
    pub selected: Option<usize>,
    pub find: DiffFind,
    pub grid: DiffGrid,
    pub offset: f32,
    pub height: f32,
    pub reveal: Option<f32>,
    pub excluded: Vec<String>,
    pub message: String,
    pub open_file: Option<String>,
    pub undo: Option<String>,
    pub pending: Option<Patch>,
    pub applying: Option<Patch>,
}
pub struct Patch {
    pub text: String,
    pub reverse: bool,
    pub thread: u64,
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
            loading: false,
            load: None,
            selected: None,
            find: DiffFind::default(),
            grid: DiffGrid::default(),
            offset: 0.,
            height: 0.,
            reveal: None,
            excluded: Vec::new(),
            message: String::new(),
            open_file: None,
            undo: None,
            pending: None,
            applying: None,
        }
    }
}
impl Review {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.wanted = self.open;
        if !self.open {
            self.menu = false;
            self.writing = None;
            self.report = untracked();
            self.find = DiffFind::default();
            self.grid = DiffGrid::default();
            self.selected = None;
            self.load = None;
            self.undo = None;
            self.pending = None
        }
    }
    pub fn close(&mut self) {
        *self = Self {
            scanning: self.scanning,
            applying: self.applying.take(),
            ..Self::default()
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
}
impl State {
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
        if let Some(path) = r.open_file.take() {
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
            })
        }
    } else {
        let t = &mut s.stage.threads[i];
        if t.accepted.iter().any(|x| x == id) {
            t.accepted.retain(|x| x != id)
        } else {
            t.accepted.push(id.into())
        }
        s.stage.saves.push(t.id)
    }
}
pub enum Inspect {
    Menu,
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
    r.reveal = Some(0.);
    r.report = untracked();
    r.find.restart();
    r.selected = None;
    r.load = None;
    r.grid.clear();
    s.focus = Some(Focus::Menu("source"))
}
