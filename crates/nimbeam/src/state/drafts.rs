use super::*;
#[derive(Default)]
pub struct Drafts {
    pub saved: Vec<SavedPrompt>,
    pub dirty: bool,
    pub due_ns: u64,
    pub unreadable: bool,
    pub failed: bool,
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
        if !self.composer.has_prompt() && self.sending.revision.is_none() {
            return;
        }
        let mut saved = SavedPrompt {
            thread: self.current,
            prompt: self.composer.prompt(),
            revision: self.sending.revision.clone(),
            ..Default::default()
        };
        if self.current.is_none() {
            saved.folder = self.setup.folder.clone();
            saved.setup = Some(self.setup.clone());
            saved.own = self.git.own
        }
        self.composer.drafts.saved.push(saved)
    }
    fn recall(&mut self, thread: Option<u64>) {
        self.composer.clear();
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
            self.git.own = saved.own;
            self.take_only_agent()
        }
        self.sending.revision = saved.revision;
        self.composer.show(saved.prompt.text);
        self.composer.files = saved.prompt.files
    }
    pub fn switch_draft(&mut self, thread: Option<u64>) {
        if self.current != thread {
            self.park();
            self.recall(thread)
        }
    }
    pub fn start_draft(&mut self) {
        let given = self.page.launch.is_some();
        if !given && self.current.is_none() && self.composer.has_prompt() {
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
        self.lead_with_most_used();
        self.project_defaults();
        self.recall(None)
    }
    pub fn choose_draft(&mut self, folder: &str) {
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
    let Ok(saved) = load_drafts(dir) else {
        s.composer.drafts.unreadable = true;
        return;
    };
    for d in &saved {
        if let (Some(id), Some(r)) = (d.thread, &d.revision) {
            s.stage.prompts.editing.insert(id, r.ticket);
        }
    }
    s.composer.drafts.saved = saved
}
pub fn keep_drafts(s: &mut State, dir: &str, now: u64, closing: bool) {
    let d = &mut s.composer.drafts;
    if !(d.dirty || closing && d.failed) {
        return;
    }
    if !closing && d.due_ns == 0 {
        d.due_ns = now.saturating_add(1_000_000_000)
    }
    if !closing && now < d.due_ns {
        return;
    }
    d.due_ns = 0;
    let n = d.saved.len();
    s.park();
    let d = &mut s.composer.drafts;
    d.failed = d.unreadable || save_drafts(dir, &d.saved).is_err();
    d.saved.truncate(n);
    if d.failed {
        s.notice = "Drafts could not be saved.".into()
    }
    d.dirty = false
}
pub fn forget_draft(s: &mut State, dir: &str, id: u64) {
    s.inbox.forget(id);
    s.composer.drafts.saved.retain(|d| d.thread != Some(id));
    s.composer.drafts.dirty = true;
    keep_drafts(s, dir, 0, true)
}
