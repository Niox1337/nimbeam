use super::*;
pub enum CueMsg {
    Open,
    Edit(String),
    Repeat(Repetition),
    Choose(CueChoice),
    Resume(u64),
    Item {
        thread: u64,
        id: u64,
        action: CueAction,
    },
}
#[derive(Clone, Copy, PartialEq)]
pub enum CueAction {
    Take,
    Send,
    Remove,
}
#[derive(Default)]
pub struct CueState {
    pub open: bool,
    pub field: String,
    pub repeat: Repetition,
    pub pending: Option<CueMsg>,
    pub due_ns: u64,
    pub local: u64,
    pub reset: Option<u64>,
    pub labels: HashMap<u64, String>,
    pub created: Option<(Cue, Worktree)>,
}
fn ready(s: &State) -> bool {
    s.ready() && !s.composer.composing && !s.composer.paste && s.git.first.is_none()
}
pub fn cue_update(s: &mut State, action: CueMsg) {
    match action {
        CueMsg::Open => {
            if !ready(s) {
                return;
            }
            s.composer.dismiss();
            s.cue.open = true;
            s.cue.repeat = Repetition::Once;
            s.cue.field.clear();
            s.focus(Focus::Menu("time"))
        }
        CueMsg::Edit(change) => s.cue.field = change,
        CueMsg::Repeat(repeat) => s.cue.repeat = repeat,
        other => {
            if matches!(other, CueMsg::Choose(_)) && !s.cue.open {
                return;
            }
            s.cue.pending = Some(other);
            s.cue.open = false;
            s.focus(Focus::Composer)
        }
    }
}
pub fn cue_reset(s: &State) -> Option<u64> {
    let model = if s.setup.model.is_empty() {
        s.window_usage().model
    } else {
        s.setup.model.clone()
    };
    s.stage.usage.cue_reset(&s.setup, &model, false)
}
pub fn chosen_cue(s: &State, choice: CueChoice) -> Option<Cue> {
    let mut repeat = s.cue.repeat;
    let mut title = String::new();
    match choice {
        CueChoice::Reset(at) => {
            if cue_reset(s) != Some(at) {
                return None;
            }
            repeat = Repetition::Once
        }
        CueChoice::After(id) => {
            if s.current == Some(id) || !s.stage.busy(id) {
                return None;
            }
            title = s.stage.threads[s.stage.find(id)?].title.clone();
            repeat = Repetition::Once
        }
        _ => {}
    }
    let hour = cue_local(s.now_ms.checked_add(HOUR_MS)?);
    let trigger = cue_trigger(choice, repeat, &s.cue.field, s.now_ms, s.cue.local, hour)?;
    Some(Cue {
        id: s.now_ms,
        trigger,
        repeat,
        title,
        setup: s.setup.clone(),
        prompt: s.composer.prompt(),
        fault: None,
    })
}
pub fn cue_work(s: &mut State, dir: &str) -> bool {
    if let Some((c, copy)) = s.cue.created.take() {
        store_cue(s, dir, c, Some(copy));
        return true;
    }
    let Some(action) = s.cue.pending.take() else {
        return false;
    };
    match action {
        CueMsg::Choose(choice) => {
            s.cue.local = cue_local(s.now_ms);
            if !ready(s) {
                return false;
            }
            let Some(c) = chosen_cue(s, choice) else {
                s.notice = if choice == CueChoice::Custom {
                    t!("Enter a time like 14:30.")
                } else {
                    t!("This cue is no longer available.")
                }
                .into();
                return true;
            };
            if s.current.is_none() && s.git.own {
                if s.git.busy() {
                    s.notice = t!("Wait for the folder to be ready.").into()
                } else {
                    s.git.pending = Some(GitWork::Create(copy_name(&c.prompt.request())));
                    s.git.first = Some(FirstPrompt {
                        setup: c.setup.clone(),
                        prompt: c.prompt.clone(),
                        cue: Some(c),
                        background: false,
                    })
                }
            } else {
                store_cue(s, dir, c, None)
            }
        }
        CueMsg::Resume(thread) => {
            let Some(i) = s.stage.find(thread) else {
                return false;
            };
            let t = &s.stage.threads[i];
            if s.current != Some(thread) || !can_retry(&s.stage, i) {
                return false;
            }
            let Some(at) = t.limit_reset(&s.stage.usage) else {
                return false;
            };
            if let Some(e) = t.entries.iter().rev().find(|e| e.kind == EntryKind::Prompt) {
                let c = Cue {
                    id: s.now_ms,
                    prompt: Prompt {
                        text: e.text.clone(),
                        ..Default::default()
                    },
                    setup: t.setup(),
                    trigger: Trigger::Instant(at),
                    fault: t.failed_at.map(|e| e as u64),
                    ..Default::default()
                };
                add_cue(s, dir, i, c);
            }
        }
        CueMsg::Item { thread, id, action } => {
            let Some(i) = s.stage.find(thread) else {
                return false;
            };
            if s.current != Some(thread) && action != CueAction::Remove {
                return false;
            }
            if let Some(k) = s.stage.threads[i].cues.iter().position(|c| c.id == id) {
                change_cue(s, dir, i, k, action)
            }
        }
        _ => {}
    }
    true
}
pub fn add_cue(s: &mut State, dir: &str, i: usize, mut c: Cue) -> bool {
    let t = &mut s.stage.threads[i];
    c.id = t.cue_id(s.now_ms);
    t.cues.push(c);
    if save_thread(dir, t, &mut s.unsaved).is_ok() {
        return true;
    }
    t.cues.pop();
    s.notice = t!("The cue could not be saved.").into();
    false
}
fn store_cue(s: &mut State, dir: &str, mut c: Cue, copy: Option<Worktree>) {
    let here = copy
        .as_ref()
        .is_none_or(|w| s.current.is_none() && s.setup.folder == w.origin);
    let unchanged = here && c.prompt.text == s.composer.field && c.prompt.files == s.composer.files;
    if copy.is_none()
        && let Some(i) = s.at()
    {
        if !add_cue(s, dir, i, c) {
            return;
        }
    } else {
        let Some(id) = s.next_thread_id() else { return };
        if let Some(w) = &copy {
            c.setup.folder.clone_from(&w.path)
        }
        let mut held = None;
        if let Some(w) = &copy
            && let Some(command) = s.setup_command(&w.origin)
        {
            held = Some(CopySetup {
                thread: id,
                command,
                origin: w.origin.clone(),
                cue: Some((c.id, Trigger::Waiting)),
                step: SetupStep::New,
            })
        }
        let mut t = Thread::new(id, headline(&c.prompt.request(), 60), c.setup.clone());
        t.worktree = copy;
        t.cues.push(c);
        if save(dir, &t).is_err() {
            s.notice = t!("The cue could not be saved in {folder}.", folder = t.folder);
            return;
        }
        s.project.copies.extend(held);
        if here {
            s.setup = t.setup();
            s.page.last_folder = t.home().into();
            s.current = Some(id);
            s.git.own = false;
            s.reading = Reading {
                refresh: true,
                pending: s.reading.pending,
                ..Default::default()
            };
            s.pick = Pick::default();
            s.review.close()
        }
        s.stage.restore(t)
    }
    if unchanged {
        s.setup.workflow.clear();
        s.composer.clear();
        s.composer.drafts.dirty = true;
        keep_drafts(s, dir, 0, true)
    }
}
fn change_cue(s: &mut State, dir: &str, i: usize, k: usize, action: CueAction) {
    let id = s.stage.threads[i].id;
    if action == CueAction::Send && (s.git.thread == s.current || s.project.preparing(id)) {
        s.notice = t!("Wait for the folder to be ready.").into();
        return;
    }
    let mut c = s.stage.threads[i].cues[k].clone();
    if c.fault.is_some() {
        s.guard.checks.remove(&s.stage.threads[i].id);
        if action == CueAction::Send {
            s.stage.threads[i].cues[k].trigger = Trigger::Instant(s.now_ms);
            return;
        }
    }
    if action == CueAction::Take {
        let draft = s.composer.prompt();
        let mut text = draft.text.clone();
        if !text.is_empty() && !c.prompt.text.is_empty() {
            text.push('\n')
        }
        text.push_str(&c.prompt.text);
        s.composer.show(text);
        s.composer.add_files(c.prompt.files.clone());
        keep_drafts(s, dir, 0, true);
        if s.composer.drafts.failed {
            s.composer.show(draft.text);
            s.composer.files = draft.files;
            return;
        }
    }
    if action == CueAction::Send && c.repeat != Repetition::Once {
        let at = match c.trigger {
            Trigger::Instant(ms) => cue_local(ms),
            Trigger::Local(ms) => ms,
            _ => return,
        };
        let local = occurrence(at, c.repeat, cue_local(s.now_ms));
        s.stage.threads[i].release_cue(k, s.now_ms, local, s.now_ms);
    } else {
        s.stage.threads[i].cues.remove(k);
    }
    if action == CueAction::Send {
        deliver_cue(s, dir, i, c)
    } else if save_thread(dir, &s.stage.threads[i], &mut s.unsaved).is_err() {
        c.trigger = Trigger::Waiting;
        c.repeat = Repetition::Once;
        s.stage.threads[i].cues.push(c);
        s.notice = t!("The cue could not be removed.").into()
    }
}
