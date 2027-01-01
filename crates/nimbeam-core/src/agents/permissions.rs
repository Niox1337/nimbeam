use crate::*;
use nimbeam_locale::{mark, t};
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
        "localSettings" => t!("Always allow {scope} in this project", scope),
        "projectSettings" => t!("Always allow {scope} in project settings", scope),
        "userSettings" => t!("Always allow {scope} across projects", scope),
        "session" => t!("Allow {scope} for this session", scope),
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

/// Lets the user allow a tool whose agent can only be told once.
pub(crate) fn allow_by_tool(ask: &mut Ask) {
    ask.by_tool = true;
    ask.rules = "[]".into();
    let tool = headline(&ask.tool, 120);
    ask.scope = t!("Allow {tool} in this thread until Nimbeam quits", tool);
    ask.confirmation.clone_from(&ask.scope)
}

/// The options of the agent, unless they are at most one of each plain kind and one allows once.
fn acp_permits(options: &Value) -> Vec<Permit> {
    let mut plain = vec!["allow_once", "allow_always", "reject_once"];
    let mut own = acp_option(options, "allow_once").is_none();
    let mut permits = Vec::new();
    for option in rows(options) {
        let (id, kind) = (text_at(option, "optionId"), text_at(option, "kind"));
        if id.is_empty() {
            continue;
        }
        match plain.iter().position(|k| *k == kind) {
            Some(at) => drop(plain.remove(at)),
            None => own = true,
        }
        let name = text_at(option, "name").trim();
        permits.push(Permit {
            name: permit_name(kind, if name.is_empty() { id } else { name }),
            kind: kind.into(),
            id: id.into(),
        })
    }
    if own { permits } else { vec![] }
}

/// The name of an option, which always says when the answer lasts.
fn permit_name(kind: &str, name: &str) -> String {
    let lasting = match kind {
        "allow_always" => t!("Always allow"),
        "reject_always" => t!("Always deny"),
        _ => return name.into(),
    };
    match name.to_ascii_lowercase().as_str() {
        "allow" | "yes" | "deny" | "reject" | "no" => lasting.into(),
        lower if lower.contains("always") => name.into(),
        _ => format!("{lasting} ({name})"),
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
        "execute" => mark!("Run"),
        "edit" => mark!("Edit"),
        "read" => mark!("Read"),
        "search" => mark!("Search"),
        "fetch" => mark!("Fetch"),
        _ => mark!("Tool"),
    };
    let target = acp_target(call);
    // Titles often begin with the same verb.
    let rest = target.strip_prefix(verb).and_then(|t| t.strip_prefix(' '));
    format!("{verb}  {}", headline(rest.unwrap_or(&target), 120))
}

pub(crate) fn acp_asked(id: String, params: &Value, job: &mut Job, out: &mut Vec<Event>) -> Event {
    let options = &params["options"];
    let Some(part) = params.get("toolCall") else {
        return Event::Send(acp_outcome(&id, options, Answer::Deny));
    };
    // Some agents announce a call only with this request and send nothing but updates afterwards.
    let tool = text_at(part, "toolCallId");
    if !tool.is_empty() && !job.calls.contains_key(tool) {
        if acp_child(part).is_none() {
            settle_message(job, out)
        }
        job.calls.insert(tool.into(), part.clone());
    }
    let call = acp_tool(part, job);
    let answers = rows(options).iter();
    let answers = answers.filter(|o| !text_at(o, "optionId").is_empty());
    if job.mode == Mode::Bypass || answers.count() == 0 {
        let action = if acp_option(options, "allow_once").is_some() {
            mark!("Allowed once")
        } else {
            mark!("Cancelled")
        };
        out.push(Event::Step(format!("{action}  {}", acp_step(&call))));
        return Event::Send(acp_outcome(&id, options, Answer::Allow));
    }
    // Nimbeam asks about the start of a service itself, and a question is no risk.
    if job.services.as_ref().is_some_and(|link| link.offers(&call))
        && acp_option(options, "allow_once").is_some()
    {
        return Event::Send(acp_outcome(&id, options, Answer::Allow));
    }
    let kind = text_at(&call, "kind");
    if job.mode == Mode::ReadOnly && !matches!(kind, "read" | "search" | "fetch" | "think") {
        return Event::Send(acp_outcome(&id, options, Answer::Deny));
    }
    let mut tool = match kind {
        "execute" => mark!("Shell"),
        "edit" => mark!("File edit"),
        _ => text_at(&call, "name"),
    };
    if tool.is_empty() {
        tool = text_at(&call, "title")
    }
    let named = !tool.is_empty();
    if !named {
        tool = if kind.is_empty() { mark!("Tool") } else { kind }
    }
    let input = params.get("options").map_or_else(|| "[]".into(), encode);
    let mut ask = Ask {
        id,
        tool: tool.into(),
        input,
        detail: acp_detail(&call, kind),
        changes: kind == "edit" && acp_edit(&call).is_some(),
        ..Default::default()
    };
    if let Some(child) = acp_child(&call) {
        ask.child = headline(text_at(child, "title"), 120);
        if ask.child.is_empty() {
            ask.child = child_name(job, text_at(child, "id"))
        }
    }
    // Several options of the agent may allow once.
    let once = rows(options)
        .iter()
        .filter(|o| text_at(o, "kind") == "allow_once");
    let wish = acp_wish(&call, job.seat.agent);
    // Commands and changes of files differ from call to call.
    let plain = named
        && !matches!(kind, "execute" | "edit" | "delete" | "move" | "switch_mode")
        && !matches!(wish, Some(Wish::Run(..) | Wish::Edit(_)))
        && acp_words(&call["rawInput"]).is_empty();
    if job.acp.judged && once.count() == 1 {
        ask.wish = wish
    }
    ask.permits = acp_permits(options);
    if ask.permits.is_empty() {
        acp_always(options, &mut ask);
        if plain && acp_option(options, "allow_always").is_none() {
            allow_by_tool(&mut ask)
        }
    }
    Event::Ask(ask)
}

fn acp_wish(call: &Value, agent: Agent) -> Option<Wish> {
    let title = text_at(call, "title");
    let kind = match (agent, title) {
        // The title is the name of the tool.
        (Agent::DeepSeek, "bash") => "execute",
        (Agent::DeepSeek, "edit" | "write" | "apply_patch") => "edit",
        (Agent::DeepSeek, "read") => "read",
        _ => text_at(call, "kind"),
    };
    let diffs = rows(&call["content"]).iter();
    let diffs = diffs.filter(|part| text_at(part, "type") == "diff");
    let named = rows(&call["locations"]).iter().chain(diffs);
    let paths = named.map(|part| text_at(part, "path").into()).collect();
    // Gemini sends no input. Its title is the whole command, and its diff names the file.
    match (agent, kind) {
        (Agent::Gemini, "execute") => wish(kind, &serde_json::json!({"command": title}), paths),
        (Agent::Gemini, "edit") => wish(kind, &serde_json::json!({}), paths),
        _ => wish(kind, call.get("rawInput")?, paths),
    }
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
        out.push_str(&signed(text_at(diff, "oldText"), text_at(diff, "newText")))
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
