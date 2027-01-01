use super::*;
use std::thread::{self, JoinHandle};

#[derive(Default)]
pub struct Drafts {
    pub saved: Vec<SavedPrompt>,
    pub dirty: bool,
    pub due_ns: u64,
    pub unreadable: bool,
    pub failed: bool,
    /// Writes the drafts and tells whether that worked.
    pub writing: Option<JoinHandle<bool>>,
}
impl Drafts {
    /// Updates the draft of a thread that is not open.
    pub(super) fn edit(&mut self, id: u64, change: impl FnOnce(&mut SavedPrompt)) {
        let thread = Some(id);
        let k = self.saved.iter().position(|d| d.thread == thread);
        let k = k.unwrap_or_else(|| {
            self.saved.push(SavedPrompt {
                thread,
                ..Default::default()
            });
            self.saved.len() - 1
        });
        change(&mut self.saved[k]);
        if self.saved[k].is_empty() {
            self.saved.remove(k);
        }
        self.dirty = true
    }
}
impl Composer {
    pub fn prompt(&self) -> Prompt {
        Prompt {
            text: self.field.clone(),
            files: self.files.clone(),
            from: None,
        }
    }
    pub fn has_prompt(&self) -> bool {
        !self.field.is_empty() || !self.files.is_empty()
    }
}
impl State {
    pub fn has_draft(&self, folder: &str) -> bool {
        if self.current.is_none() && self.setup.folder == folder {
            return self.composer.has_prompt();
        }
        self.composer
            .drafts
            .saved
            .iter()
            .any(|d| d.thread.is_none() && d.folder == folder)
    }
    fn park(&mut self) {
        let mut saved = SavedPrompt {
            thread: self.current,
            prompt: self.composer.prompt(),
            revision: self.sending.revision.clone(),
            editing_cue: self
                .composer
                .editing_cue
                .and_then(|(thread, id)| (self.current == Some(thread)).then_some(id)),
            comments: self.history.comments.clone(),
            commits: self.review.commits.clone(),
            ..Default::default()
        };
        if let Some(note) = &self.review.writing
            && !note.field.trim().is_empty()
        {
            saved.comments.push(Comment {
                line: note.line.clone(),
                text: note.field.trim().into(),
            })
        }
        let r = &self.review;
        if !r.message.is_empty() || !r.excluded.is_empty() {
            saved.commits.insert(
                r.repo.clone(),
                CommitDraft {
                    message: r.message.clone(),
                    excluded: r.excluded.clone(),
                },
            );
        }
        if saved.is_empty() {
            return;
        }
        if self.current.is_none() {
            saved.folder = self.setup.folder.clone();
            saved.setup = Some(self.setup.clone());
            saved.usual_mode = !self.project.mode_chosen;
            saved.own = self.git.own
        }
        self.composer.drafts.saved.push(saved)
    }
    fn recall(&mut self, thread: Option<u64>) {
        self.composer.clear();
        self.review.message.clear();
        self.review.excluded.clear();
        self.review.repo.clear();
        self.review.commits.clear();
        self.review.writing = None;
        self.history.comments.clear();
        self.git.own = false;
        self.sending.revision = None;
        let drafts = &mut self.composer.drafts.saved;
        let Some(k) = drafts.iter().position(|d| {
            d.thread == thread && (thread.is_some() || d.folder == self.setup.folder)
        }) else {
            return;
        };
        let saved = drafts.remove(k);
        if thread.is_none() {
            self.project.chosen = true;
            self.project.mode_chosen = true;
            if let Some(setup) = saved.setup {
                self.setup = setup
            }
            self.setup.mode = saved
                .mode
                .unwrap_or(self.setup.mode)
                .allowed(self.settings.prefs.allow_bypass);
            if saved.usual_mode {
                self.usual_mode()
            }
            self.git.own = saved.own;
            self.keep_own_account();
            self.take_only_agent()
        }
        self.history.comments = saved.comments;
        self.review.commits = saved.commits;
        self.review.change_repo(String::new());
        self.sending.revision = saved.revision;
        self.composer.show(saved.prompt.text);
        self.composer.files = saved.prompt.files;
        self.composer.editing_cue = thread.zip(saved.editing_cue).filter(|&(thread, id)| {
            self.stage
                .find(thread)
                .is_some_and(|i| self.stage.threads[i].cues.iter().any(|c| c.id == id))
        })
    }
    pub fn switch_draft(&mut self, thread: Option<u64>) {
        if self.current != thread {
            self.park();
            self.recall(thread)
        }
    }
    pub fn start_draft(&mut self) {
        let given = self.page.launch.is_some();
        if !given
            && self.current.is_none()
            && (self.composer.has_prompt() || !self.setup.folder.is_empty())
        {
            return;
        }
        self.park();
        self.defaults();
        if !given
            && let Some(d) = self
                .composer
                .drafts
                .saved
                .iter()
                .rev()
                .find(|d| d.thread.is_none())
        {
            self.setup.folder.clone_from(&d.folder)
        }
        self.restore_project(&self.setup.folder.clone());
        self.lead_with_most_used();
        self.project_defaults();
        self.recall(None)
    }
    pub fn choose_draft(&mut self, folder: &str) {
        self.restore_project(folder);
        if self.setup.folder == folder {
            return;
        }
        if self.has_draft(folder) {
            self.park();
            self.setup.folder = folder.into();
            self.recall(None)
        } else {
            self.git.own = false;
            self.enter_project(folder)
        }
        self.composer.drafts.dirty = true
    }
}
pub fn read_drafts(s: &mut State, dir: &str) {
    let Ok(mut saved) = load_drafts(dir) else {
        s.composer.drafts.unreadable = true;
        return;
    };
    saved.retain_mut(|d| {
        if let (Some(id), Some(r)) = (d.thread, &d.revision) {
            s.stage.prompts.editing.insert(id, r.ticket);
        }
        if d.edits.is_empty() {
            return true;
        }
        let edits = take(&mut d.edits);
        if let Some(thread) = d.thread.filter(|&id| s.stage.find(id).is_some()) {
            s.review.edits.extend(edits.into_iter().map(|e| HunkField {
                thread,
                repo: e.repo,
                path: e.path,
                id: e.id,
                edit: e.edit,
                field: e.field,
                saving: false,
                place: None,
            }))
        } else {
            s.composer.drafts.dirty = true
        }
        !d.is_empty()
    });
    s.composer.drafts.saved = saved
}
/// Saves the drafts in the background about once a second, or directly when `closing`.
pub fn keep_drafts(s: &mut State, dir: &str, now: u64, closing: bool) {
    let d = &mut s.composer.drafts;
    if let Some(write) = d.writing.take_if(|w| closing || w.is_finished()) {
        d.failed = !write.join().unwrap_or(false);
        if d.failed {
            s.notice = t!("Drafts could not be saved.").into()
        }
    }
    let next = now.saturating_add(1_000_000_000);
    if !(d.dirty || closing && d.failed) {
        if d.writing.is_none() {
            d.due_ns = 0
        } else if now >= d.due_ns {
            d.due_ns = next
        }
        return;
    }
    if !closing && d.due_ns == 0 {
        d.due_ns = next
    }
    if !closing && now < d.due_ns {
        return;
    }
    if d.writing.is_some() {
        d.due_ns = next;
        return;
    }
    d.due_ns = 0;
    let n = d.saved.len();
    s.park();
    let d = &mut s.composer.drafts;
    for e in &s.review.edits {
        if e.is_changed() && s.stage.find(e.thread).is_some() {
            d.edit(e.thread, |draft| {
                draft.edits.push(SavedEdit {
                    repo: e.repo.clone(),
                    path: e.path.clone(),
                    id: e.id.clone(),
                    edit: e.edit.clone(),
                    field: e.field.clone(),
                })
            });
        }
    }
    d.failed = d.unreadable;
    if !d.failed && closing {
        d.failed = save_drafts(dir, &d.saved).is_err()
    } else if !d.failed {
        let (dir, saved) = (dir.to_owned(), d.saved.clone());
        let write = move || save_drafts(&dir, &saved).is_ok();
        d.writing = thread::Builder::new().spawn(write).ok();
        d.failed = d.writing.is_none();
        d.due_ns = next
    }
    d.saved.truncate(n);
    for draft in &mut d.saved {
        draft.edits.clear()
    }
    if d.failed {
        s.notice = t!("Drafts could not be saved.").into()
    }
    d.dirty = false
}
pub fn forget_draft(s: &mut State, dir: &str, id: u64) {
    s.inbox.forget(id);
    s.review.edits.retain(|e| e.thread != id);
    s.composer.drafts.saved.retain(|d| d.thread != Some(id));
    s.composer.drafts.dirty = true;
    keep_drafts(s, dir, 0, true)
}
