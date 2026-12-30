use crate::*;
use nimbeam_locale::mark;
use serde_json::Value;

pub(crate) fn child_name(job: &Job, id: &str) -> String {
    job.children
        .get(id)
        .cloned()
        .unwrap_or_else(|| headline(id, 120))
}

pub(crate) fn note_child(
    job: &mut Job,
    id: &str,
    title: &str,
    out: &mut Vec<Event>,
    status: &str,
    message: &str,
) {
    if id.is_empty() || id == job.session {
        return;
    }
    let mut name = headline(title, 120);
    if name.is_empty() {
        name = child_name(job, id)
    }
    if job.children.get(id) == Some(&name) && status.is_empty() && message.is_empty() {
        return;
    }
    let mut call = Tool {
        id: id.into(),
        child: true,
        label: format!("{}  {name}", mark!("Agent")),
        output: output_tail(message),
        ..Default::default()
    };
    job.children.insert(id.into(), name);
    match status {
        "running" | "started" => {}
        "pendingInit" => call.pending = true,
        "errored" => {
            call.failed = true;
            call.done = true
        }
        "completed" => {
            if !message.is_empty() {
                call.result = mark!("Completed").into()
            }
            call.done = true
        }
        "interrupted" => {
            call.result = mark!("Interrupted").into();
            call.done = true
        }
        "shutdown" | "notFound" => call.done = true,
        _ => call.unreported = job.seat.agent == Agent::Codex,
    }
    out.push(Event::Tool(call))
}

pub(crate) fn child_text(id: &str, text: String, append: bool) -> Event {
    Event::Tool(Tool {
        id: id.into(),
        child: true,
        output: if append { text } else { output_tail(&text) },
        append,
        ..Default::default()
    })
}

pub(crate) fn acp_child(update: &Value) -> Option<&Value> {
    update["_meta"].get("opencode/child-session")
}

pub(crate) fn codex_children(item: &Value, job: &mut Job) -> Vec<Event> {
    let mut out = Vec::new();
    if text_at(item, "type") == "subAgentActivity" {
        let kind = text_at(item, "kind");
        if matches!(kind, "started" | "interacted" | "interrupted" | "completed") {
            note_child(
                job,
                text_at(item, "agentThreadId"),
                text_at(item, "agentPath"),
                &mut out,
                if kind == "interacted" { "" } else { kind },
                "",
            );
        }
        return out;
    }
    let states = &item["agentsStates"];
    for id in rows(&item["receiverThreadIds"])
        .iter()
        .filter_map(Value::as_str)
    {
        if states.get(id).is_none() {
            note_child(job, id, "", &mut out, "", "")
        }
    }
    if let Some(map) = states.as_object() {
        for (id, value) in map {
            if value.is_object() {
                note_child(
                    job,
                    id,
                    "",
                    &mut out,
                    text_at(value, "status"),
                    text_at(value, "message"),
                )
            }
        }
    }
    out
}
