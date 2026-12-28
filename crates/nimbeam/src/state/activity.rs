use super::*;
use std::borrow::Cow;
#[derive(Default)]
pub struct Activity {
    pub open: HashSet<u64>,
}
pub enum ActivityMsg {
    Fold(u64),
    Choose(Seat, String, usize, usize),
    Write(Seat, String, usize, String),
    Send(Seat, String, FormAction),
}
pub fn update_activity(s: &mut State, msg: ActivityMsg) {
    if let ActivityMsg::Fold(id) = msg {
        if !s.activity.open.remove(&id) {
            s.activity.open.insert(id);
        }
        s.reading.above = true;
        return;
    }
    let Some(at) = s.current.and_then(|id| s.stage.question(id)) else {
        return;
    };
    let q = &mut s.stage.questions[at];
    match msg {
        ActivityMsg::Choose(seat, id, i, k) if seat == q.seat && id == q.ask.id => {
            if let Some(item) = q.ask.questions.get_mut(i) {
                item.choose(k)
            }
        }
        ActivityMsg::Write(seat, id, i, text) if seat == q.seat && id == q.ask.id => {
            if let Some(item) = q.ask.questions.get_mut(i) {
                item.write(text)
            }
        }
        ActivityMsg::Send(seat, id, action) if seat == q.seat && id == q.ask.id => {
            let form = q.ask.form;
            if s.stage.respond(seat, &id, action) {
                s.focus(Focus::Composer)
            } else {
                s.notice = if form {
                    "Check the required fields and values."
                } else {
                    "Answer each question before sending."
                }
                .into()
            }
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
        q.confirming = on
    }
}

#[derive(Default)]
pub struct Steps {
    pub children: HashMap<usize, Vec<usize>>,
    pub keep: HashSet<usize>,
    pub found: HashSet<usize>,
    pub detail: HashSet<usize>,
}
pub fn step_text(call: &Tool) -> String {
    let mut lines = vec![];
    if !call.command.is_empty() {
        lines.push(call.command.as_str())
    }
    let code;
    if call.code != 0 {
        code = format!("Exit code {}", call.code);
        lines.push(&code)
    }
    let output = redrawn(&call.output);
    if !output.is_empty() {
        lines.push(&output)
    }
    lines.join("\n")
}

/// Keeps the last state of lines that a progress bar drew over.
fn redrawn(text: &str) -> Cow<'_, str> {
    if !text.contains('\r') {
        return text.into();
    }
    text.split('\n')
        .map(|line| line.rsplit('\r').find(|s| !s.is_empty()).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
        .into()
}
pub fn step_tree(t: &Thread, log: &ToolLog, query: &str) -> Steps {
    let mut rows = Steps::default();
    let needle = query.to_ascii_lowercase();
    let found = |text: &str| text.to_ascii_lowercase().contains(&needle);
    for (n, e) in t.entries.iter().enumerate().rev() {
        if e.kind != EntryKind::Step {
            continue;
        }
        if e.failed {
            rows.keep.insert(n);
        }
        if !needle.is_empty() && found(&e.text) {
            rows.found.insert(n);
        }
        if let Some(call) = log.details.get(&n) {
            if !call.done {
                rows.keep.insert(n);
            }
            if !needle.is_empty()
                && (found(&step_text(call))
                    || call
                        .diffs
                        .iter()
                        .any(|d| found(&d.path) || found(&d.before) || found(&d.after)))
            {
                rows.found.insert(n);
                rows.detail.insert(n);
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
