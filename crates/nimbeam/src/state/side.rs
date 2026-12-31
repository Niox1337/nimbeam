use super::*;
/// The command that asks what follows it beside the conversation.
pub(super) const BTW: &str = "btw";
pub enum SideMsg {
    /// Asks what is in the prompt field or a prompt of the queue.
    Ask(Option<u64>),
    Close,
}
/// What follows the command.
pub(super) fn aside(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix('/')?.strip_prefix(BTW)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then_some(rest)
}
impl State {
    /// Whether a question beside the thread has no answer yet.
    pub fn side_open(&self, id: u64) -> bool {
        let mut notes = self.sides.get(&id).into_iter().flatten();
        notes.any(|n| matches!(n.state, SideState::Waiting | SideState::Running))
    }
}
pub fn update_sides(s: &mut State, action: SideMsg) {
    let Some(i) = s.at() else {
        s.notice = t!("Send a prompt first.").into();
        return;
    };
    let id = s.stage.threads[i].id;
    let ticket = match action {
        SideMsg::Ask(ticket) => ticket,
        SideMsg::Close => {
            s.sides.remove(&id);
            s.focus(Focus::Composer);
            return;
        }
    };
    let prompt = if ticket.is_some() {
        ticket.and_then(|ticket| s.stage.take_prompt(i, ticket))
    } else if s.composer.composing || s.composer.paste || s.sending.revision.is_some() {
        None
    } else {
        Some(s.composer.prompt())
    };
    let question = prompt.map(|p| p.request());
    let question = question
        .as_deref()
        .map(|text| aside(text).unwrap_or(text).trim());
    let Some(question) = question.filter(|text| !text.is_empty()) else {
        return;
    };
    if ticket.is_none() {
        s.composer.clear();
        s.composer.drafts.dirty = true
    }
    s.sides.entry(id).or_default().push(SideNote {
        question: question.into(),
        ..Default::default()
    });
    s.focus(Focus::Composer)
}
