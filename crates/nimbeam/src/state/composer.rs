use super::*;
pub struct PromptEdits {
    pub before: String,
    pub changes: Vec<(std::ops::Range<usize>, String)>,
}
#[derive(Default)]
pub struct Composer {
    pub field: String,
    pub pending: Option<PromptEdits>,
    pub editing_cue: Option<(u64, u64)>,
    pub composing: bool,
    pub files: Vec<String>,
    pub drafts: Drafts,
    pub history: Option<usize>,
    pub mentions: Mentions,
    pub attach: bool,
    pub paste: bool,
    pub selection: std::ops::Range<usize>,
    /// Set while the microphone is on.
    pub voice: Option<Voice>,
}
impl Composer {
    pub fn text(&self) -> &str {
        &self.field
    }
    pub fn show(&mut self, text: impl Into<String>) {
        self.pending = None;
        self.field = text.into();
        if self.field.is_empty() {
            self.editing_cue = None
        }
        let n = self.field.len();
        self.selection = n..n;
        self.composing = false;
        self.voice = None;
        self.history = None;
        self.dismiss()
    }
    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.replace(self.selection.clone(), &text)
    }
    pub(super) fn replace(&mut self, range: std::ops::Range<usize>, text: &str) {
        if self.field.get(range.clone()).is_none() {
            return;
        }
        let at = range.start + text.len();
        let edits = self.pending.get_or_insert_with(|| PromptEdits {
            before: self.field.clone(),
            changes: Vec::new(),
        });
        edits.changes.push((range.clone(), text.into()));
        self.field.replace_range(range, text);
        self.selection = at..at;
        self.edited()
    }
    pub fn clear(&mut self) {
        self.attach = false;
        self.paste = false;
        self.files.clear();
        self.show("")
    }
    pub fn edited(&mut self) {
        if !self.has_prompt() {
            self.editing_cue = None
        }
        self.composing = false;
        self.voice = None;
        self.drafts.dirty = true;
        self.history = None;
        self.match_files()
    }
    pub fn dismiss(&mut self) {
        self.mentions.close()
    }
    pub fn changed(&mut self) {
        self.dismiss();
        self.history = None;
        self.drafts.dirty = true
    }
    fn browse(&mut self, t: &Thread, back: bool) {
        let at = self.history.unwrap_or(t.entries.len()).min(t.entries.len());
        let found = if back {
            (0..at)
                .rev()
                .find(|&i| t.entries[i].kind == EntryKind::Prompt)
        } else {
            (at.saturating_add(1)..t.entries.len())
                .find(|&i| t.entries[i].kind == EntryKind::Prompt)
        };
        if let Some(i) = found {
            self.show(&t.entries[i].text);
            self.history = Some(i);
            self.drafts.dirty = true
        } else if !back {
            self.show("");
            self.changed()
        }
    }
}
pub enum Writing {
    History(bool),
    Attach,
    Speak,
    Paste,
    /// Takes the suggested prompt.
    Suggested,
    Take(u64),
    Remove(Removal),
    Move(bool),
    Mention(usize),
    Edited(std::ops::Range<usize>),
    Dismiss,
}
pub enum Removal {
    Queued(u64),
    File(String),
}
pub fn compose(s: &mut State, action: Writing) {
    match action {
        Writing::History(back) => {
            if let Some(i) = s.at() {
                s.composer.browse(&s.stage.threads[i], back)
            }
        }
        Writing::Attach => {
            s.composer.dismiss();
            s.composer.attach = true
        }
        Writing::Speak => speak(s),
        Writing::Paste => {
            s.composer.paste = true;
            return;
        }
        Writing::Suggested => {
            if let Some(text) = s.suggestion().map(String::from) {
                s.composer.insert(&text)
            }
        }
        Writing::Take(ticket) => edit_queued(s, ticket),
        Writing::Remove(item) => remove_item(s, item),
        Writing::Move(down) => s.composer.mentions.step(down),
        Writing::Mention(at) => s.composer.insert_mention(at),
        Writing::Edited(range) => {
            s.composer.selection = range;
            s.composer.edited();
            s.match_commands();
            return;
        }
        Writing::Dismiss => s.composer.dismiss(),
    }
    s.focus(Focus::Composer)
}
fn remove_item(s: &mut State, item: Removal) {
    match item {
        Removal::Queued(ticket) => {
            if let Some(i) = s.at() {
                s.stage.take_prompt(i, ticket);
            }
        }
        Removal::File(path) => {
            s.composer.files.retain(|file| file != &path);
            if !s.composer.has_prompt() {
                s.composer.editing_cue = None
            }
            s.composer.drafts.dirty = true
        }
    }
}
pub fn send_prompt(s: &mut State) {
    if s.composer.composing || s.composer.paste {
        return;
    }
    if s.sending.revision.is_some() {
        if host_intercepts(s, &Msg::Send) {
            if s.host.again {
                s.host.next.get_or_insert((s.current, Msg::Send));
            }
            return;
        }
        finish_revision(s, true);
        s.focus(Focus::Composer);
        return;
    }
    if s.current.is_some() && aside(s.composer.text()).is_some() {
        s.update(Msg::Side(SideMsg::Ask(None)));
        return;
    }
    let next = if s.sending.background {
        after_send(s)
    } else {
        None
    };
    let prompt = s.composer.prompt();
    if s.current.and_then(|id| s.stage.plans.get(&id)) == Some(&prompt) {
        return;
    }
    if prompt.text.is_empty() && prompt.files.is_empty() {
        let Some(i) = s.at() else { return };
        let t = &s.stage.threads[i];
        if s.stage.busy(t.id) || t.queue.is_empty() {
            return;
        }
        if !s.stage.send_next(i) {
            s.notice = t!("The queued agent is unavailable.").into();
            return;
        }
    } else {
        let stamp = if s.current.is_none() {
            let Some(id) = s.next_thread_id() else { return };
            s.restore_project(&s.setup.folder.clone());
            id
        } else {
            s.now_ms
        };
        let Some(id) = s
            .stage
            .submit(s.current, prompt.clone(), s.setup.clone(), stamp, false)
        else {
            return;
        };
        if !s.sending.background || s.current.is_some() {
            s.select_thread(id);
            s.git.own = false
        }
        s.composer.editing_cue = None;
        s.page.last_folder.clone_from(&s.setup.folder);
        s.setup.workflow.clear();
        if s.current != Some(id) || s.stage.plans.get(&id) != Some(&prompt) {
            s.composer.clear()
        }
        s.composer.drafts.dirty = true;
    }
    if let Some(id) = next {
        if s.stage
            .find(id)
            .is_some_and(|i| s.stage.threads[i].away.is_some())
        {
            s.send(Msg::Open(id))
        } else {
            s.update(Msg::Open(id))
        }
        return;
    }
    keep_comment(s);
    s.review.close();
    s.to_end = true;
    s.focus(Focus::Composer)
}
