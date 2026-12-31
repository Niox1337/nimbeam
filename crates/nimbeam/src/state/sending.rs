use super::*;
#[derive(Default)]
pub struct Sending {
    pub background: bool,
    /// The prompt whose files go to the host of its folder first.
    pub copy: Option<Copying>,
    pub revision: Option<Revision>,
    pub drag: Option<QueueDrag>,
    pub reveal: Option<u64>,
}
/// A prompt on its way to a host, with its folder, its thread and whether it is sent in the
/// background.
pub struct Copying {
    pub folder: String,
    pub thread: Option<u64>,
    pub background: bool,
    pub prompt: Prompt,
    pub store: Option<Storing>,
}
/// Where a prompt goes that is not sent now.
pub enum Storing {
    Cue(Box<Cue>, Option<(u64, u64)>),
    /// The ticket of a queued prompt.
    Revision(u64),
}
#[derive(Default)]
pub struct QueueDrag {
    pub thread: u64,
    pub ticket: u64,
    pub top: f32,
    pub y: f32,
    pub viewport: Rect,
    pub moved: bool,
    pub before: Option<u64>,
    pub scroll_ns: u64,
}
pub enum PromptMsg {
    Background,
    Steer(u64, u64),
    Drag(u64, u64, DragEvent),
    CancelDrag,
    Move(u64, u64, Option<u64>),
    Cancel,
}
#[derive(PartialEq)]
pub enum DragKind {
    Start,
    Move,
    End,
    Cancel,
}
pub struct DragEvent {
    pub kind: DragKind,
    pub rect: Rect,
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
}
pub fn update_prompt(s: &mut State, action: PromptMsg) {
    match action {
        PromptMsg::Background => {
            s.sending.background = true;
            s.update(Msg::Send);
            s.sending.background = false
        }
        PromptMsg::Steer(thread, ticket) => {
            if s.current == Some(thread) && !s.stage.steer(thread, ticket) {
                s.notice = t!("The turn is no longer available.").into()
            }
        }
        PromptMsg::Drag(thread, ticket, event) => drag_prompt(s, thread, ticket, event),
        PromptMsg::CancelDrag => s.sending.drag = None,
        PromptMsg::Move(thread, ticket, before) => {
            if s.current == Some(thread)
                && s.sending.drag.is_none()
                && s.stage.move_prompt(thread, ticket, before)
            {
                s.sending.reveal = Some(ticket)
            }
        }
        PromptMsg::Cancel => {
            let held = |id| s.stage.prompts.held.contains(&id);
            // The end of this edit sends the queue.
            if s.current.is_some_and(held) && git_intercepts(s, &Msg::Send) {
                if s.notice.is_empty() {
                    s.notice = t!("Wait for Git to finish.").into()
                }
                return;
            }
            finish_revision(s, false);
            s.focus(Focus::Composer)
        }
    }
}
impl QueueDrag {
    pub fn aim(&mut self, t: &Thread) {
        let y = if self.viewport.h > 0. {
            self.y.max(self.viewport.y).min(self.viewport.bottom())
        } else {
            self.y
        };
        let at = t.queued_index(self.ticket).unwrap_or_default();
        self.before = t.queue.iter().enumerate().find_map(|(k, item)| {
            let middle = self.top + (k as f32 + 0.5) * QUEUE_H;
            (y < middle || y == middle && k < at).then_some(item.id)
        })
    }
}
fn drag_prompt(s: &mut State, thread: u64, ticket: u64, e: DragEvent) {
    let held = s.sending.drag.take();
    if e.kind == DragKind::Cancel
        || s.current != Some(thread)
        || s.stage.prompts.locked(thread, ticket)
    {
        return;
    }
    let Some(i) = s.at() else { return };
    let t = &s.stage.threads[i];
    let Some(k) = t.queued_index(ticket) else {
        return;
    };
    if e.kind == DragKind::Start {
        s.sending.drag = Some(QueueDrag {
            thread,
            ticket,
            y: e.y,
            top: e.rect.y - k as f32 * QUEUE_H,
            ..Default::default()
        });
        return;
    }
    let Some(mut d) = held else { return };
    if d.thread != thread || d.ticket != ticket {
        return;
    }
    let changed = if d.moved {
        d.y != e.y
    } else {
        e.dx.abs() + e.dy.abs() >= 3.
    };
    if changed {
        d.moved = true;
        d.y = e.y;
        d.aim(t)
    }
    if e.kind == DragKind::Move {
        s.sending.drag = Some(d)
    } else if d.moved {
        s.stage.move_prompt(thread, ticket, d.before);
    } else if e.x >= e.rect.x
        && e.x < e.rect.right()
        && e.y >= e.rect.y
        && e.y < e.rect.bottom()
        && s.sending.revision.is_none()
    {
        compose(s, Writing::Take(ticket))
    }
}
pub fn edit_queued(s: &mut State, ticket: u64) {
    let Some(i) = s.at() else { return };
    let t = &s.stage.threads[i];
    if s.sending.revision.is_some() || s.stage.prompts.sending(t.id) == Some(ticket) {
        return;
    }
    if let Some(item) = t.queue.iter().find(|item| item.id == ticket) {
        s.sending.revision = Some(Revision {
            ticket,
            draft: s.composer.prompt(),
        });
        s.stage.prompts.editing.insert(t.id, ticket);
        s.composer.show(&item.prompt.text);
        s.composer.files.clone_from(&item.prompt.files);
        s.composer.drafts.dirty = true
    }
}
pub fn finish_revision(s: &mut State, save: bool) {
    let Some(id) = s.current else { return };
    if save {
        let Some(r) = &s.sending.revision else { return };
        let prompt = s.composer.prompt();
        if prompt.request().is_empty() {
            return;
        }
        if !s.stage.revise(id, r.ticket, prompt) {
            s.notice = t!("The queued prompt is no longer available.").into();
            return;
        }
    }
    let Some(r) = s.sending.revision.take() else {
        return;
    };
    s.stage.prompts.editing.remove(&id);
    s.composer.show(r.draft.text);
    s.composer.files = r.draft.files;
    s.composer.drafts.dirty = true;
    if s.stage.prompts.held.remove(&id)
        && !s.stage.busy(id)
        && let Some(i) = s.stage.find(id)
    {
        if s.stage.send_next(i) {
            s.to_end = true
        } else {
            s.notice = t!("The queued agent is unavailable.").into()
        }
    }
}
impl State {
    pub fn next_thread_id(&mut self) -> Option<u64> {
        if self.skipped.folder {
            self.notice = t!("Could not read the conversation folder.").into();
            return None;
        }
        let mut id = self.now_ms;
        let pending = self.git.fork.as_ref().map(|(t, _)| t.id);
        while pending == Some(id)
            || self.stage.find(id).is_some()
            || self.skipped.files.contains(&format!("{id}.json"))
        {
            id = id.checked_add(1)?
        }
        Some(id)
    }
}
pub fn after_send(s: &State) -> Option<u64> {
    let current = s.current?;
    let rows = timeline(s);
    let start = rows
        .iter()
        .position(|&i| s.stage.threads[i].id == current)
        .map_or(0, |k| k + 1);
    let mut next = None;
    for &i in rows.iter().cycle().skip(start).take(rows.len()) {
        let id = s.stage.threads[i].id;
        if id == current {
            continue;
        }
        if news_for(s, id).is_some() {
            return Some(id);
        }
        next.get_or_insert(id);
    }
    next
}
