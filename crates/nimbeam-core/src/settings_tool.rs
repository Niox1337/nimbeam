//! What agents learn about the settings, and the changes they propose.

use crate::config::{document, read_config, row_id};
use crate::settings_host::{guide_on_host, settings_on_host};
use crate::*;
use nimbeam_locale::t;
use serde_json::{Value, json};

pub(crate) const SETTINGS: &str = "settings";
/// The topic whose rows are files of their own.
pub const LANGUAGES: &str = "languages";
const GUIDE: &str = include_str!("settings_guide.md");
const MODELS_SHOWN: usize = 40;

const TOPICS: [&str; 15] = [
    "agents",
    "accounts",
    "custom_agents",
    "prefs",
    "choices",
    "favourites",
    "instructions",
    LANGUAGES,
    "projects",
    "templates",
    "workflows",
    "servers",
    "appearance",
    "pictures",
    "shortcuts",
];

/// Lists whose rows have a name, folder, text, id or agent of their own.
const LISTS: [&str; 9] = [
    "accounts",
    "custom_agents",
    "choices",
    "favourites",
    "projects",
    "roadmap",
    "templates",
    "servers",
    "workflows",
];

const RULES: &str = r#"Change only what should differ: {"change": {"prefs": {"theme": "dark"}}}. Nimbeam asks the user when needed, so do not ask first. null restores a default. Rows are matched by id, folder, text, name or agent: given fields change, new rows are added, "remove": true removes one. Other lists are replaced as a whole."#;

pub(crate) fn settings_tool(name: &str, schema: &str) -> Value {
    json!({
        "name": name,
        "description": "Read or change the settings of Nimbeam, including project descriptions and roadmaps, or build a workflow of several agents there. Only when the user asks for it. Read a topic before you change it.",
        "_meta": {"anthropic/alwaysLoad": false},
        schema: {
            "type": "object",
            "properties": {
                "read": {"type": "string", "enum": TOPICS},
                "change": {"type": "object", "description": "Settings by topic."}
            }
        }
    })
}

pub(crate) fn parse_settings(arguments: &Value) -> Result<ServiceAction, String> {
    let change = match &arguments["change"] {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        change => change.clone(),
    };
    let topic = text_at(arguments, "read");
    if change.as_object().is_some_and(|fields| !fields.is_empty()) {
        Ok(ServiceAction::ChangeSettings(change))
    } else if arguments["change"].is_null() && TOPICS.contains(&topic) {
        Ok(ServiceAction::ReadSettings(topic.into()))
    } else {
        let names = TOPICS.join(", ");
        Err(format!(
            "Give an object as change, or one of these topics as read: {names}."
        ))
    }
}

/// Explains one topic and shows how it is set. Skills are those of `folder`, and languages those
/// of `data`.
pub fn explain_settings(
    topic: &str,
    s: &Settings,
    offers: &[Models],
    folder: &str,
    data: &str,
) -> String {
    let mut parts = GUIDE.split("# ");
    let section = parts.find_map(|part| part.strip_prefix(topic)?.strip_prefix('\n'));
    let mut guide = section.unwrap_or_default().to_owned();
    let mut now = visible_document(s).unwrap_or_default()[topic].take();
    let host = host_of(folder);
    if let Some(host) = &host {
        guide = guide_on_host(topic, &guide);
        now = settings_on_host(host, topic, now)
    }
    let now = match topic {
        LANGUAGES => language_list(data),
        _ => now.to_string(),
    };
    let rules = if topic == LANGUAGES { "" } else { RULES };
    let mut out = format!("{rules}\n\n{guide}\nNow: {now}");
    if topic == "agents" {
        out.push_str(&format!("\nKnown: {}", ENSEMBLE.map(agent_name).join(", ")));
        for added in &s.custom_agents {
            out.push_str(&format!(", custom{} ({})", added.id, added.name))
        }
    }
    if topic == "shortcuts" {
        for row in &s.shortcuts.normal.rows {
            let keys = crate::shortcuts::chord_value(&row.keys);
            out.push_str(&format!("\n{}: {} {keys}", row.id, row.label))
        }
    }
    if topic == "workflows" && host.is_none() {
        let skills = skill_names(folder).join(", ");
        out.push_str(&format!("\nSkills: {skills}"))
    }
    if matches!(topic, "workflows" | "choices" | "favourites" | "projects") {
        out.push_str("\nAgents in use with models and efforts:");
        for agent in s.ensemble().into_iter().filter(|&a| s.uses(a)) {
            out.push_str(&format!("\n- {}", agent_name(agent)));
            let Some(offer) = offers.iter().find(|o| o.agent == agent) else {
                continue;
            };
            let ids = |items: &[ModelItem]| {
                let shown = items.iter().take(MODELS_SHOWN).map(|m| m.id.as_str());
                let more = items.len().saturating_sub(MODELS_SHOWN);
                let more = (more > 0).then(|| format!("and {more} more"));
                let all: Vec<_> = shown.map(str::to_owned).chain(more).collect();
                all.join(", ")
            };
            out.push_str(&format!(": {}; {}", ids(&offer.names), ids(&offer.efforts)))
        }
    }
    out
}

fn agent_name(agent: Agent) -> String {
    let name = document(&agent).unwrap_or_default();
    name.as_str().unwrap_or_default().to_ascii_lowercase()
}

fn visible_document(s: &Settings) -> serde_json::Result<Value> {
    let mut doc = document(s)?;
    if let Some(rows) = doc["projects"].as_array_mut() {
        rows.retain(|p| p["hidden"] != true);
    }
    Ok(doc)
}

/// The settings after a change, with a text that shows the user what is different.
/// The text is empty when nothing is.
pub fn propose_settings(s: &Settings, change: &Value) -> Result<(Settings, String), String> {
    let before = visible_document(s).map_err(|e| e.to_string())?;
    let mut raw = before.clone();
    patch("", &mut raw, change);
    let mut notice = String::new();
    let mut next = read_config(&raw, &mut notice).map_err(|e| e.to_string())?;
    if !notice.is_empty() {
        let notice = notice.trim_start_matches("config.json: ");
        return Err(format!("Nothing was changed: {notice}."));
    }
    let after = document(&next).map_err(|e| e.to_string())?;
    if let Some(path) = lost("", "", change, &after) {
        return Err(format!(
            "Nothing was changed: {path} is unknown or its value is not valid."
        ));
    }
    if let Some(why) = refusal(s, &next, change) {
        return Err(format!("Nothing was changed: {why}."));
    }
    let mut text = String::new();
    describe("", "", &before, &after, &mut text);
    for (i, p) in s.projects.iter().enumerate() {
        if p.hidden || next.project(&p.folder).is_none() {
            let mut kept = p.clone();
            kept.hidden = true;
            next.projects.insert(i.min(next.projects.len()), kept);
        }
    }
    next.restrict_modes();
    Ok((next, text.trim_end().into()))
}

/// Whether a change still does what the user saw when the settings were `shown`.
pub fn still_fits(shown: &Settings, now: &Settings, change: &Value) -> bool {
    let (Ok(before), Ok(after)) = (document(shown), document(now)) else {
        return false;
    };
    let text = |s| propose_settings(s, change).map(|(_, text)| text);
    let mut topics = change.as_object().into_iter().flatten();
    topics.all(|(topic, _)| before.get(topic) == after.get(topic)) && text(shown) == text(now)
}

/// Applies a change to the document of the settings.
fn patch(name: &str, now: &mut Value, change: &Value) {
    match (now, change) {
        (Value::Object(now), Value::Object(change)) => {
            for (key, value) in change {
                if value.is_null() {
                    now.remove(key);
                } else {
                    patch(key, now.entry(key).or_insert(Value::Null), value)
                }
            }
        }
        (Value::Array(now), Value::Array(change)) if LISTS.contains(&name) => {
            for row in change {
                let id = row_id(name, row);
                let at = now.iter().position(|old| row_id(name, old) == id);
                match (at, row["remove"] == true) {
                    (Some(at), true) => {
                        now.remove(at);
                    }
                    (Some(at), false) => patch("", &mut now[at], row),
                    (None, true) => {}
                    (None, false) if name == "projects" && row.get("roadmap").is_some() => {
                        let mut project = json!({"roadmap":[]});
                        patch("", &mut project, row);
                        now.push(project)
                    }
                    (None, false) => now.push(row.clone()),
                }
            }
        }
        (now, change) => now.clone_from(change),
    }
}

/// The first part of a change that the settings did not take over.
fn lost(name: &str, path: &str, change: &Value, after: &Value) -> Option<String> {
    match (change, after) {
        (Value::Object(change), Value::Object(after)) => change.iter().find_map(|(key, value)| {
            let path = match path {
                "" => key.clone(),
                _ => format!("{path}.{key}"),
            };
            lost(key, &path, value, after.get(key).unwrap_or(&Value::Null))
        }),
        (Value::Array(change), Value::Array(after)) => {
            change.iter().enumerate().find_map(|(at, row)| {
                if !LISTS.contains(&name) {
                    return lost("", path, row, after.get(at)?);
                }
                let id = row_id(name, row);
                let kept = after.iter().find(|new| row_id(name, new) == id)?;
                lost("", &format!("{path} {id}"), row, kept)
            })
        }
        (change, Value::Null) => {
            // The document of a workflow leaves out empty fields.
            let empty = path.starts_with("workflows") && (*change == 0 || *change == false);
            (!empty && !change.is_null() && *change != "").then(|| path.into())
        }
        _ => None,
    }
}

/// Why the user would not get what the change asks for.
fn refusal(s: &Settings, next: &Settings, change: &Value) -> Option<String> {
    if next.prefs.allow_bypass && !s.prefs.allow_bypass {
        return Some("only the user can turn on allow_bypass, in Settings → Threads".into());
    }
    let bypass = |row: &Value| text_at(row, "mode").eq_ignore_ascii_case("bypass");
    let denied = |path: &str| t!("Only the user can set {path} to Bypass", path);
    if bypass(&change["prefs"]) || next.prefs.mode == Mode::Bypass && s.prefs.mode != Mode::Bypass {
        return Some(denied("prefs.mode"));
    }
    let mut rows = change["projects"].as_array().into_iter().flatten();
    if rows
        .clone()
        .any(|row| row.get("hidden").is_some() || s.project_hidden(text_at(row, "folder")))
    {
        return Some(t!("Only visible projects can be edited").into());
    }
    if let Some(row) = rows.find(|row| bypass(row)) {
        return Some(denied(&format!("projects {}.mode", text_at(row, "folder"))));
    }
    if next.prefs.mode == Mode::Bypass && change.get("projects").is_some() {
        for project in s.visible_projects() {
            let folder = &project.folder;
            if project.mode.is_some_and(|m| m != Mode::Bypass)
                && next.mode_for(folder) == Mode::Bypass
            {
                return Some(denied(&format!("projects {folder}.mode")));
            }
        }
    }
    if next.prefs.computer && !s.prefs.computer {
        return Some("only the user can turn on computer, in Settings → Threads".into());
    }
    if next.prefs.computer_browsers && !s.prefs.computer_browsers {
        return Some("only the user can turn on computer_browsers, in Settings → Threads".into());
    }
    let shared = &s.prefs.proxy_hosts;
    if next.prefs.proxy_hosts.iter().any(|x| !shared.contains(x)) {
        return Some("only the user can add to proxy_hosts, in Settings → Network".into());
    }
    if next.prefs.phones && !s.prefs.phones {
        return Some("only the user can turn on phones, in Settings → Devices".into());
    }
    if next.prefs.relay && !s.prefs.relay {
        return Some("only the user can turn on relay, in Settings → Devices".into());
    }
    if next.prefs.relay_address != s.prefs.relay_address {
        return Some("only the user can change relay_address, in Settings → Devices".into());
    }
    if next.prefs.phones_choose && !s.prefs.phones_choose {
        return Some("only the user can turn on phones_choose, in Settings → Devices".into());
    }
    if next.shortcuts.normal.notice != s.shortcuts.normal.notice
        && !next.shortcuts.normal.notice.is_empty()
    {
        return Some(next.shortcuts.normal.notice.clone());
    }
    let server = next.servers.iter().find(|x| !s.servers.contains(x));
    if let Some(server) = server.filter(|x| !x.usable()) {
        return Some(format!(
            "the server \"{}\" needs a valid name and a command or an address",
            server.name
        ));
    }
    let mut flows = next.workflows.iter().filter(|x| !s.workflows.contains(x));
    flows.find_map(|flow| {
        let why = flow_refusal(flow, next)?;
        Some(format!("in the workflow \"{}\", {why}", flow.name))
    })
}

fn flow_refusal(flow: &Workflow, s: &Settings) -> Option<String> {
    if flow.name.trim().is_empty() {
        return Some("the name is missing".into());
    }
    let mut places = std::collections::HashSet::new();
    for step in &flow.steps {
        let (id, title) = (step.id, step.title());
        if !s.uses(step.agent) {
            let agent = agent_name(step.agent);
            return Some(format!(
                "step {id} \"{title}\" needs {agent}, which is not in use"
            ));
        }
        if !places.insert((step.x, step.y)) {
            return Some(format!(
                "step {id} \"{title}\" lies on another one, so give it its own x and y"
            ));
        }
    }
    if let Some(problem) = flow.problem() {
        return Some(problem.to_lowercase());
    }
    let mut tidy = flow.clone();
    tidy.tidy();
    if let Some(link) = flow.links.iter().find(|link| !tidy.links.contains(link)) {
        let (from, to) = (link.from, link.to);
        return Some(format!(
            "the link from {from} to {to} does not fit. Both steps must exist and be joined once. Only a link that closes a loop has rounds or exact, and a step has one such link. With session both steps have the same agent, and a session goes to one step"
        ));
    }
    (tidy.links.len() != flow.links.len() || tidy != *flow).then(|| {
        "a link is there twice, or chat is set for more than one step or for one after another"
            .into()
    })
}

/// Lists the differences in words.
fn describe(name: &str, path: &str, old: &Value, new: &Value, out: &mut String) {
    let below = |key: &str| match path {
        "" => key.to_owned(),
        _ => format!("{path}.{key}"),
    };
    match (old, new) {
        _ if old == new => {}
        (Value::Object(before), Value::Object(after)) => {
            for (key, value) in after {
                let prior = before.get(key).unwrap_or(&Value::Null);
                describe(key, &below(key), prior, value, out)
            }
            for (key, value) in before.iter().filter(|(key, _)| !after.contains_key(*key)) {
                describe(key, &below(key), value, &Value::Null, out)
            }
        }
        (Value::Array(before), Value::Array(after)) if LISTS.contains(&name) => {
            let find = |rows: &[Value], row: &Value| {
                let id = row_id(name, row);
                rows.iter().find(|x| row_id(name, x) == id).cloned()
            };
            for row in after {
                let title = format!("{path} \"{}\"", row_id(name, row));
                match find(before, row) {
                    Some(prior) => describe("", &title, &prior, row, out),
                    None => {
                        out.push_str(&t!("Add {name}", name = title));
                        outline(row, 1, out);
                        out.push('\n')
                    }
                }
            }
            for row in before.iter().filter(|row| find(after, row).is_none()) {
                let title = format!("{path} \"{}\"", row_id(name, row));
                out.push_str(&t!("Remove {name}", name = title));
                out.push('\n')
            }
        }
        _ => {
            out.push_str(path);
            out.push(':');
            if !new.is_array() && !new.is_object() && !old.is_array() && !old.is_object() {
                outline(old, 1, out);
                out.push_str(" →")
            }
            outline(new, 1, out);
            out.push('\n')
        }
    }
}

/// Writes a value as indented lines, without empty fields and places on the canvas.
fn outline(value: &Value, depth: usize, out: &mut String) {
    let line = format!("\n{}", "  ".repeat(depth));
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                let empty = match value {
                    Value::Null => true,
                    Value::Array(rows) => rows.is_empty(),
                    Value::String(text) => text.is_empty(),
                    _ => *value == false || key == "x" || key == "y",
                };
                if !empty {
                    out.push_str(&format!("{line}{key}:"));
                    outline(value, depth + 1, out)
                }
            }
        }
        Value::Array(rows) if !rows.is_empty() => {
            for row in rows {
                let mut text = String::new();
                outline(row, depth + 1, &mut text);
                out.push_str(&format!("{line}- {}", text.trim_start()))
            }
        }
        Value::String(text) if !text.is_empty() => {
            out.push(' ');
            out.push_str(&text.replace('\n', &line))
        }
        Value::Bool(on) => {
            out.push(' ');
            out.push_str(if *on { t!("on") } else { t!("off") })
        }
        Value::Number(number) => out.push_str(&format!(" {number}")),
        _ => {
            out.push(' ');
            out.push_str(t!("none"))
        }
    }
}
