use crate::*;
use nimbeam_locale::t;
use serde_json::Value;

/// The change a call of Claude's file tools makes.
pub(crate) fn claude_diff(tool: &str, input: &Value) -> Option<ToolDiff> {
    let text = |field: &str| input.get(field)?.as_str().map(str::to_owned);
    let (before, after) = match tool {
        "Edit" => (text("old_string")?, text("new_string")?),
        "Write" => (String::new(), text("content")?),
        _ => return None,
    };
    Some(ToolDiff {
        path: text("file_path")?,
        before,
        after,
    })
}

/// The change as signed lines, or nothing when the input has a member they would not show.
pub(crate) fn claude_preview(tool: &str, input: &Value, members: usize) -> Option<String> {
    let diff = claude_diff(tool, input)?;
    let every = input.get("replace_all");
    if members != 2 + usize::from(tool == "Edit") + usize::from(every.is_some()) {
        return None;
    }
    let note = match (tool, every.map(Value::as_bool)) {
        ("Write", None) => format!("  ({})", t!("whole file")),
        ("Edit", None | Some(Some(false))) => String::new(),
        ("Edit", Some(Some(true))) => format!("  ({})", t!("every match")),
        _ => return None,
    };
    let out = format!("{}{note}\n{}", diff.path, signed(&diff.before, &diff.after));
    Some(out.trim_end_matches('\n').into())
}

/// The change as signed lines, with up to three equal lines at both ends.
pub fn signed(before: &str, after: &str) -> String {
    // A break at the end starts no line.
    let whole = |text: &str| text.is_empty() || text.len() > 1 && text.ends_with('\n');
    let cut = usize::from(whole(before) && whole(after));
    let end = |text: &str| text[..text.len().saturating_sub(cut)].to_owned();
    let diff = ToolDiff {
        path: String::new(),
        before: end(before),
        after: end(after),
    };
    let (old, new, head, tail) = diff.lines();
    let rest = old.len() - tail;
    let mut out = String::new();
    for (sign, lines) in [
        (' ', &old[head.saturating_sub(3)..head]),
        ('-', &old[head..rest]),
        ('+', &new[head..new.len() - tail]),
        (' ', &old[rest..rest + tail.min(3)]),
    ] {
        for line in lines {
            out.push(sign);
            out.push_str(line);
            out.push('\n')
        }
    }
    out
}

pub(crate) fn codex_edit(params: &Value, id: &str) -> Edit {
    Edit {
        id: id.into(),
        thread: text_at(params, "threadId").into(),
        turn: text_at(params, "turnId").into(),
        ..Default::default()
    }
}

pub(crate) fn same_edit(edit: &Edit, other: &Edit) -> bool {
    !edit.id.is_empty()
        && !edit.thread.is_empty()
        && edit.id == other.id
        && edit.thread == other.thread
        && edit.turn == other.turn
}

pub(crate) fn remember_edit(job: &mut Job, edit: Edit) {
    job.edits_seen.retain(|old| !same_edit(old, &edit));
    job.edits_seen.push(edit);
}

pub(crate) fn patch_preview(changes: &Value) -> String {
    if rows(changes).is_empty() {
        return codex_raw(changes);
    }
    let mut detail = String::new();
    for change in rows(changes) {
        let path = text_at(change, "path");
        let Some(diff) = change["diff"].as_str() else {
            return codex_raw(changes);
        };
        if path.is_empty() {
            return codex_raw(changes);
        }
        if !detail.is_empty() {
            detail.push_str("\n\n")
        }
        detail.push_str(path);
        if let Some(kind) = change.get("kind") {
            match text_at(kind, "type") {
                "add" => detail.push_str(&format!("  ({})", t!("add"))),
                "delete" => detail.push_str(&format!("  ({})", t!("delete"))),
                "update" => {
                    let dest = text_at(kind, "move_path");
                    if !dest.is_empty() {
                        detail.push_str(" → ");
                        detail.push_str(dest)
                    }
                }
                _ => return codex_raw(changes),
            }
        }
        detail.push('\n');
        detail.push_str(diff);
    }
    detail
}

pub(crate) fn codex_patch(params: &Value, job: &mut Job) -> Option<Event> {
    let mut edit = codex_edit(params, text_at(params, "itemId"));
    if edit.id.is_empty() || edit.turn.is_empty() || edit.thread.is_empty() {
        return None;
    }
    edit.detail = params
        .get("changes")
        .map_or_else(|| codex_raw(params), patch_preview);
    if edit.thread == job.session || job.children.contains_key(&edit.thread) {
        remember_edit(job, edit.clone())
    }
    Some(Event::Patch(edit))
}

pub(crate) fn revise_patch(g: &mut Stage, seat: Seat, edit: &Edit) {
    for q in &mut g.questions {
        if q.seat != seat {
            continue;
        }
        let Some(patch) = q.ask.patch.as_ref().filter(|p| same_edit(p, edit)) else {
            continue;
        };
        if q.ask.detail.strip_prefix(&edit.detail) == Some(patch.detail.as_str()) {
            continue;
        }
        q.ask.detail.clone_from(&edit.detail);
        q.ask.detail.push_str(&patch.detail);
        q.changed_ns = Some(g.now_ns);
        q.confirming = false;
    }
}
