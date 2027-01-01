use super::*;
use std::{borrow::Cow, ops::Range};
#[derive(Default)]
pub struct Activity {
    pub open: HashSet<u64>,
    /// The thread that stops when Escape comes again, and when it came first.
    pub halting: Option<(u64, u64)>,
    /// When a request was last answered, or its confirmation opened or closed.
    answered_ms: u64,
    /// When a prompt was last sent.
    pub sent_ms: u64,
}
pub const HALT_MS: u64 = 2000;
impl State {
    pub fn halting(&self) -> bool {
        self.activity
            .halting
            .is_some_and(|(id, at)| self.current == Some(id) && self.now_ms < at + HALT_MS)
    }
}
/// Whether an answer comes right after another, as from a held key or a double click, which must
/// not answer the requests that follow.
pub fn too_soon(s: &mut State) -> bool {
    let last = std::mem::replace(&mut s.activity.answered_ms, s.now_ms);
    s.now_ms.saturating_sub(last) < 500
}
/// Chooses an option of the open request, and sends it when nothing else is asked.
fn choose(s: &mut State, at: usize, i: usize, k: usize) {
    let ask = &s.stage.questions[at].ask;
    let options = ask.questions.get(i).map_or(0, |item| item.options.len());
    let send = ask.takes_one_choice();
    if k >= options || send && too_soon(s) {
        return;
    }
    let q = &mut s.stage.questions[at];
    let item = &mut q.ask.questions[i];
    if send {
        item.selected.clear()
    }
    item.choose(k);
    if send {
        let (seat, id) = (q.seat, q.ask.id.clone());
        respond(s, seat, &id, FormAction::Accept)
    }
}
fn respond(s: &mut State, seat: Seat, id: &str, action: FormAction) {
    let mut questions = s.stage.questions.iter();
    let form = questions.any(|q| q.seat == seat && q.ask.id == id && q.ask.form);
    if s.stage.respond(seat, id, action) {
        s.focus(Focus::Composer)
    } else {
        s.notice = if form {
            t!("Check the required fields and values.")
        } else {
            t!("Answer each question before sending.")
        }
        .into()
    }
}
/// Presses the main or the other button of the open request.
fn answer_key(s: &mut State, yes: bool) {
    let held = too_soon(s);
    let Some(q) = s
        .current
        .and_then(|id| s.stage.question(id))
        .map(|at| &s.stage.questions[at])
        .filter(|_| !held)
    else {
        return;
    };
    let (seat, id) = (q.seat, q.ask.id.clone());
    if q.ask.form || !q.ask.questions.is_empty() {
        let action = match (yes, q.ask.form) {
            (true, _) => FormAction::Accept,
            (false, true) => FormAction::Decline,
            (false, false) if q.cancels() => FormAction::Cancel,
            (false, false) => return,
        };
        return respond(s, seat, &id, action);
    }
    match (q.confirming, yes) {
        (true, true) => s.stage.answer(seat, &id, Answer::Always),
        (true, false) => confirm_always(s, seat, &id, false),
        (false, true) => s.stage.answer(seat, &id, Answer::Allow),
        (false, false) => s.stage.answer(seat, &id, Answer::Deny),
    }
}
pub enum ActivityMsg {
    MediaError,
    Fold(u64),
    Choose(Seat, String, usize, usize),
    /// Chooses an option of the first question without an answer, or of the last one.
    Digit(usize),
    Permit(Seat, String, usize),
    Write(Seat, String, usize, String),
    Send(Seat, String, FormAction),
    Key(bool),
}
pub fn update_activity(s: &mut State, msg: ActivityMsg) {
    if let ActivityMsg::MediaError = msg {
        s.notice = t!("Could not read the media file.").into();
        return;
    }
    if let ActivityMsg::Fold(id) = msg {
        if !s.activity.open.remove(&id) {
            s.activity.open.insert(id);
        }
        s.reading.above = true;
        return;
    }
    if let ActivityMsg::Key(yes) = msg {
        return answer_key(s, yes);
    }
    let Some(at) = s.current.and_then(|id| s.stage.question(id)) else {
        return;
    };
    let q = &mut s.stage.questions[at];
    match msg {
        ActivityMsg::Choose(seat, id, i, k) if seat == q.seat && id == q.ask.id => {
            choose(s, at, i, k)
        }
        ActivityMsg::Digit(k) => {
            let items = &q.ask.questions;
            let blank = items.iter().position(|item| item.is_blank());
            if let Some(i) = blank.or(items.len().checked_sub(1)) {
                choose(s, at, i, k)
            }
        }
        ActivityMsg::Permit(seat, id, k) => {
            if !too_soon(s) {
                s.stage.permit(seat, &id, k)
            }
        }
        ActivityMsg::Write(seat, id, i, text) if seat == q.seat && id == q.ask.id => {
            if let Some(item) = q.ask.questions.get_mut(i) {
                item.write(text)
            }
        }
        ActivityMsg::Send(seat, id, action) if seat == q.seat && id == q.ask.id => {
            if too_soon(s) {
                return;
            }
            respond(s, seat, &id, action)
        }
        _ => {}
    }
}
pub fn confirm_always(s: &mut State, seat: Seat, id: &str, on: bool) {
    if s.current != Some(seat.thread) {
        return;
    }
    let Some(k) = s.stage.question(seat.thread) else {
        return;
    };
    let q = &mut s.stage.questions[k];
    if q.seat == seat && q.ask.id == id && !q.ask.rules.is_empty() && q.ask.questions.is_empty() {
        q.confirming = on;
        s.activity.answered_ms = s.now_ms
    }
}

#[derive(Default)]
pub struct Steps {
    pub children: HashMap<usize, Vec<usize>>,
    pub keep: HashSet<usize>,
    pub found: HashSet<usize>,
    pub detail: HashSet<usize>,
}
/// The name of what an agent asks for, for the user to read.
pub fn asked_tool(ask: &Ask) -> &str {
    match ask.tool.as_str() {
        "Shell" | "File edit" | "More permissions" | "Question" | "Tool" => tr(&ask.tool),
        tool if ask.service => tr(tool),
        tool => tool,
    }
}
pub fn step_text(call: &Tool) -> String {
    let mut lines = vec![];
    if !call.command.is_empty() {
        lines.push(call.command.as_str())
    }
    let code;
    if let Some(bad) = call.bad_code() {
        code = t!("Exit code {code}", code = bad);
        lines.push(&code)
    }
    let output = plain_console(&call.output);
    if !output.is_empty() {
        lines.push(&output)
    }
    lines.join("\n")
}

/// Keeps the last state of lines that a progress bar drew over.
pub fn redrawn(text: &str) -> Cow<'_, str> {
    if !text.contains('\r') {
        return text.into();
    }
    text.split('\n')
        .map(|line| line.rsplit('\r').find(|s| !s.is_empty()).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
        .into()
}
pub fn plain_console(text: &str) -> Cow<'_, str> {
    let redrawn = redrawn(text);
    if !redrawn.contains(control) {
        return redrawn;
    }
    clean_console(&redrawn, |_, _| {}).into()
}
fn control(c: char) -> bool {
    c.is_control() && !matches!(c, '\t' | '\n')
}

// Only graphics settings survive, as offsets into the visible text.
pub fn clean_console(text: &str, mut sgr: impl FnMut(usize, &str)) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        if !control(c) {
            out.push(c);
            continue;
        }
        let kind = match c {
            '\x1b' => {
                let Some(&(_, next)) = chars.peek() else {
                    break;
                };
                if !(' '..='~').contains(&next) {
                    continue;
                }
                chars.next();
                next
            }
            '\u{9b}' => '[',
            '\u{90}' | '\u{9d}' | '\u{98}' | '\u{9e}' | '\u{9f}' => ']',
            _ => continue,
        };
        match kind {
            '[' => {
                let Some(&(start, _)) = chars.peek() else {
                    break;
                };
                while let Some(&(end, c)) = chars.peek() {
                    if !(' '..='~').contains(&c) {
                        break;
                    }
                    chars.next();
                    if c >= '@' {
                        if c == 'm' {
                            sgr(out.len(), &text[start..end])
                        }
                        break;
                    }
                }
            }
            ']' | 'P' | 'X' | '^' | '_' => {
                while let Some(&(_, c)) = chars.peek() {
                    if c == '\n' {
                        break;
                    }
                    chars.next();
                    if matches!(c, '\x07' | '\u{9c}') {
                        break;
                    }
                    if c == '\x1b' && chars.next_if(|&(_, c)| c == '\\').is_some() {
                        break;
                    }
                }
            }
            ' '..='/' => {
                while chars.next_if(|&(_, c)| (' '..='/').contains(&c)).is_some() {}
                chars.next_if(|&(_, c)| ('0'..='~').contains(&c));
            }
            _ => (),
        }
    }
    out
}

/// The steps of some entries. Their parents are part of these entries too.
pub fn step_tree(t: &Thread, log: &ToolLog, query: &str, part: Range<usize>) -> Steps {
    StepSearch::default().tree(t, log, query, part)
}

#[derive(Default)]
pub struct StepSearch {
    query: String,
    details: HashMap<usize, (u64, bool)>,
}
impl StepSearch {
    pub fn tree(&mut self, t: &Thread, log: &ToolLog, query: &str, part: Range<usize>) -> Steps {
        if self.query != query {
            query.clone_into(&mut self.query);
            self.details.clear()
        }
        let mut rows = Steps::default();
        let needle = query.to_ascii_lowercase();
        let found = |text: &str| text.to_ascii_lowercase().contains(&needle);
        for (n, e) in part.clone().zip(&t.entries[part]).rev() {
            if e.kind != EntryKind::Step {
                continue;
            }
            if !needle.is_empty()
                && found(&crate::view::steps::heading(&e.text, log.details.get(&n)))
            {
                rows.found.insert(n);
            }
            if let Some(call) = log.details.get(&n) {
                if !call.done {
                    rows.keep.insert(n);
                }
                if !needle.is_empty() {
                    let hit = match self.details.get(&n) {
                        Some(&(rev, hit)) if rev == e.rev => hit,
                        _ => {
                            let hit = found(&step_text(call))
                                || call
                                    .diffs
                                    .iter()
                                    .any(|d| found(&d.path) || found(&d.before) || found(&d.after));
                            self.details.insert(n, (e.rev, hit));
                            hit
                        }
                    };
                    if hit {
                        rows.found.insert(n);
                        rows.detail.insert(n);
                    }
                }
            }
            if let Some(p) = e.parent
                && p < n
                && t.entries[p].kind == EntryKind::Step
            {
                rows.children.entry(p).or_default().push(n);
                if rows.keep.contains(&n) {
                    rows.keep.insert(p);
                }
                if rows.found.contains(&n) {
                    rows.found.insert(p);
                    rows.detail.insert(p);
                }
            }
        }
        rows
    }
}
