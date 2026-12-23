use super::*;
#[derive(Default)]
pub struct Reading {
    pub pages: Pages,
    pub files: Files,
    pub search: Find,
    pub offset: f32,
    pub jump: bool,
    pub above: bool,
    pub menu: bool,
    pub branch: String,
    pub refresh: bool,
    pub pending: bool,
    pub open: Option<Destination>,
    pub edit: Option<u64>,
    pub focus: Option<cpui::Id>,
}
#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub field: String,
    pub current: usize,
    pub count: usize,
    pub reveal: bool,
}
#[derive(PartialEq, Debug)]
pub enum Destination {
    Editor,
    Terminal,
    Finder,
    Link(String),
    DefaultApp(String),
}
pub enum Read {
    Find,
    Query(String),
    Move(bool),
    Close,
    End,
    Menu,
    Pages,
    Path,
    Open(Destination),
    Copy(String),
    LastReply,
    Edit(usize),
    Retry,
}
pub fn reading(s: &mut State, msg: Read) {
    let Some(i) = s.at() else { return };
    s.reading.menu = false;
    s.reading.pages.open = false;
    let f = &mut s.reading.search;
    let t = &s.stage.threads[i];
    match msg {
        Read::Find => {
            f.open = true;
            s.focus(Focus::Menu("find"))
        }
        Read::Query(change) => {
            f.field = change;
            f.current = 0;
            f.reveal = true
        }
        Read::Move(back) => {
            if f.count > 0 {
                f.current = cycle(f.current, f.count, !back);
                f.reveal = true
            }
            s.focus(Focus::Menu("find"))
        }
        Read::Close => {
            *f = Find::default();
            s.focus(Focus::Composer)
        }
        Read::End => s.reading.jump = true,
        Read::Menu => s.reading.menu = true,
        Read::Pages => s.reading.pages.open = s.reading.pages.urls.len() > 1,
        Read::Path => s.copy = Some(t.folder.clone()),
        Read::Open(dest) => s.reading.open = Some(dest),
        Read::LastReply => {
            if let Some(e) = t
                .entries
                .iter()
                .rev()
                .find(|e| e.kind == EntryKind::Reply && !e.open)
            {
                s.copy = Some(e.text.clone())
            }
        }
        Read::Copy(text) => s.copy = Some(text),
        Read::Edit(e) => {
            let Some(item) = t.entries.get(e) else { return };
            if item.kind != EntryKind::Prompt {
                return;
            }
            if !s.composer.text().is_empty() {
                s.notice = "Clear the prompt before editing an earlier one.".into();
                return;
            }
            s.composer.insert(&item.text);
            s.reading.edit = Some(e as u64);
            s.focus(Focus::Composer)
        }
        Read::Retry => retry(s, i),
    }
}
pub fn cycle(at: usize, n: usize, forward: bool) -> usize {
    if n == 0 {
        return 0;
    }
    if forward {
        (at % n + 1) % n
    } else {
        (at % n).checked_sub(1).unwrap_or(n - 1)
    }
}
pub fn branch_off(s: &mut State, e: u64, prompt: &Prompt) -> Option<u64> {
    let i = s.at()?;
    let e = usize::try_from(e).ok()?;
    if !s.ready() || s.stage.threads[i].entries.get(e)?.kind != EntryKind::Prompt {
        return None;
    }
    let id = s.next_thread_id()?;
    let mut branch = Thread::new(id, headline(&prompt.request(), 60), s.setup.clone());
    branch.entries = s.stage.threads[i].entries.get(..e)?.to_vec();
    for item in &mut branch.entries {
        item.checkpoint = 0
    }
    if branch.entries.iter().any(|e| e.kind == EntryKind::Score) {
        branch.score = s.stage.threads[i].score.clone()
    }
    s.stage.restore(branch);
    s.stage
        .submit(Some(id), prompt.clone(), s.setup.clone(), s.now_ms, false)
}
pub fn can_retry(g: &Stage, i: usize) -> bool {
    let Some(t) = g.threads.get(i) else {
        return false;
    };
    let n = t.entry_count();
    n > 0
        && t.failed_at == Some((n - 1) as usize)
        && !t.orchestra
        && t.phase == Phase::Idle
        && !g.busy(t.id)
}
fn retry(s: &mut State, i: usize) {
    if !can_retry(&s.stage, i) {
        return;
    }
    let t = &s.stage.threads[i];
    let setup = t.setup();
    if let Some(e) = t.entries.iter().rev().find(|e| e.kind == EntryKind::Prompt) {
        let prompt = e.text.clone();
        if s.stage
            .request(s.current, &prompt, &setup, s.now_ms, false)
            .is_some()
        {
            s.to_end = true
        } else {
            s.notice = format!("Could not try again with {}.", setup.conductor.label())
        }
    }
}
#[derive(Clone, Copy)]
pub struct Passage {
    pub row: usize,
    pub top: f32,
}
pub fn track_passage(s: &mut State, first: Passage, offset: f32, end: f32) {
    s.reading.offset = offset;
    if offset + 8. >= end {
        s.reading.above = false
    }
    if let Some(id) = s.current {
        if s.reading.above {
            s.timeline.places.insert(id, first);
        } else {
            s.timeline.places.remove(&id);
        }
    }
}
