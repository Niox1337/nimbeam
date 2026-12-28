use crate::*;
use serde_json::Value;
use std::borrow::Cow;

pub(crate) fn claude_confirmation(offered: &Value, scope: &str) -> String {
    let Some((first, rest)) = rows(offered).split_first() else {
        return String::new();
    };
    let destination = text_at(first, "destination");
    if rest
        .iter()
        .any(|item| text_at(item, "destination") != destination)
    {
        return String::new();
    }
    match destination {
        "localSettings" => format!("Always allow {scope} in this project"),
        "projectSettings" => format!("Always allow {scope} in project settings"),
        "userSettings" => format!("Always allow {scope} across projects"),
        "session" => format!("Allow {scope} for this session"),
        _ => String::new(),
    }
}

pub(crate) fn acp_always(options: &Value, ask: &mut Ask) {
    let Some(choice) = acp_option(options, "allow_always") else {
        return;
    };
    for option in rows(options)
        .iter()
        .filter(|o| text_at(o, "optionId") == choice)
    {
        if text_at(option, "kind") != "allow_always" || !ask.rules.is_empty() {
            ask.rules.clear();
            ask.scope.clear();
            return;
        }
        ask.rules = "[]".into();
        ask.scope = text_at(option, "name").into();
    }
    match ask.scope.as_str() {
        "" | "Always" | "Always allow" | "Allow always" => ask.scope.clear(),
        _ => ask.confirmation.clone_from(&ask.scope),
    }
}

fn acp_tool<'a>(part: &'a Value, job: &Job) -> Cow<'a, Value> {
    match job.calls.get(text_at(part, "toolCallId")) {
        Some(previous) => Cow::Owned(acp_fields(previous.clone(), part.clone(), true)),
        None => Cow::Borrowed(part),
    }
}

fn acp_target(call: &Value) -> Cow<'_, str> {
    if text_at(call, "kind") == "execute"
        && let Some(input) = call.get("rawInput")
    {
        if let Some(command) = acp_command(call) {
            return command;
        }
        if value_len(input) > 0 {
            return encode(input).into();
        }
    }
    match text_at(&call["locations"][0], "path") {
        "" => text_at(call, "title"),
        path => path,
    }
    .into()
}

pub(crate) fn acp_step(call: &Value) -> String {
    if let Some(step) = service_step(text_at(call, "title"), &call["rawInput"]) {
        return step;
    }
    let verb = match text_at(call, "kind") {
        "execute" => "Run",
        "edit" => "Edit",
        "read" => "Read",
        "search" => "Search",
        "fetch" => "Fetch",
        _ => "Tool",
    };
    format!("{verb}  {}", headline(&acp_target(call), 120))
}

pub(crate) fn acp_asked(id: String, params: &Value, job: &Job, out: &mut Vec<Event>) -> Event {
    let options = &params["options"];
    let Some(part) = params.get("toolCall") else {
        return Event::Send(acp_outcome(&id, options, Answer::Deny));
    };
    let call = acp_tool(part, job);
    if job.mode == Mode::Bypass {
        let action = if acp_option(options, "allow_once").is_some() {
            "Allowed once"
        } else {
            "Cancelled"
        };
        out.push(Event::Step(format!("{action}  {}", acp_step(&call))));
        return Event::Send(acp_outcome(&id, options, Answer::Allow));
    }
    // Nimbeam asks about the start of a service itself.
    if job.services.is_some() && names_service(&call) {
        return Event::Send(acp_outcome(&id, options, Answer::Allow));
    }
    let kind = text_at(&call, "kind");
    if job.mode == Mode::ReadOnly && !matches!(kind, "read" | "search" | "fetch" | "think") {
        return Event::Send(acp_outcome(&id, options, Answer::Deny));
    }
    let mut tool = match kind {
        "execute" => "Shell",
        "edit" => "File edit",
        _ => text_at(&call, "name"),
    };
    if tool.is_empty() {
        tool = if kind.is_empty() { "Tool" } else { kind }
    }
    let input = params.get("options").map_or_else(|| "[]".into(), encode);
    let mut ask = Ask {
        id,
        tool: tool.into(),
        input,
        detail: acp_detail(&call, kind),
        ..Default::default()
    };
    if let Some(child) = acp_child(&call) {
        ask.child = headline(text_at(child, "title"), 120);
        if ask.child.is_empty() {
            ask.child = child_name(job, text_at(child, "id"))
        }
    }
    acp_always(options, &mut ask);
    Event::Ask(ask)
}

fn acp_detail(call: &Value, kind: &str) -> String {
    let title = text_at(call, "title");
    if title.is_empty() && kind.is_empty() && text_at(call, "name").is_empty() {
        return codex_raw(call);
    }
    if kind == "execute"
        && let Some(command) = acp_command(call)
    {
        return command.into_owned();
    }
    if kind == "edit"
        && let Some(edit) = acp_edit(call)
    {
        return edit;
    }
    if let Some(input) = call.get("rawInput")
        && (value_len(input) > 0 || input.is_boolean() || input.is_number())
    {
        return codex_raw(input);
    }
    if !title.is_empty() && call.get("content").is_none() && call.get("locations").is_none() {
        return title.into();
    }
    codex_raw(call)
}

pub(crate) fn acp_words(input: &Value) -> Cow<'_, str> {
    for field in ["CommandLine", "command"] {
        let Some(command) = input.get(field) else {
            continue;
        };
        if let Some(line) = command.as_str() {
            return line.into();
        }
        let mut line = String::new();
        for (i, word) in rows(command).iter().enumerate() {
            let Some(text) = word.as_str() else {
                return "".into();
            };
            if i > 0 {
                line.push(' ')
            }
            if text.is_empty() || text.contains([' ', '\n']) {
                line.push_str(&encode(text))
            } else {
                line.push_str(text)
            }
        }
        return line.into();
    }
    "".into()
}

fn acp_command(call: &Value) -> Option<Cow<'_, str>> {
    let input = call.get("rawInput")?;
    let plain = 1 + [
        "description",
        "timeout",
        "WaitMsBeforeAsync",
        "toolSummary",
        "toolAction",
    ]
    .iter()
    .filter(|k| input.get(**k).is_some())
    .count();
    if value_len(input) != plain {
        return None;
    }
    let command = acp_words(input);
    (!command.trim().is_empty()).then_some(command)
}

fn acp_edit(call: &Value) -> Option<String> {
    let mut out = String::new();
    for diff in rows(&call["content"]) {
        if text_at(diff, "type") != "diff" {
            return Some(codex_raw(call));
        }
        out.push_str(text_at(diff, "path"));
        out.push('\n');
        for (sign, field) in [('-', "oldText"), ('+', "newText")] {
            let text = text_at(diff, field);
            if text.is_empty() {
                continue;
            }
            for line in text.split('\n') {
                out.push(sign);
                out.push_str(line);
                out.push('\n')
            }
        }
    }
    if out.is_empty() {
        return None;
    }
    if value_len(&call["rawInput"]) > 0 {
        out.push('\n');
        out.push_str(&codex_raw(&call["rawInput"]))
    }
    Some(out)
}
