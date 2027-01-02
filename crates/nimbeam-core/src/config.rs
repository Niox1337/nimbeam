use crate::*;
use nimbeam_locale::t;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Modules {
    pub projects: bool,
    pub workflows: bool,
    pub routines: bool,
    pub usage: bool,
    /// The threads that wait for an answer.
    pub waiting: bool,
}

impl Default for Modules {
    fn default() -> Self {
        Self {
            projects: true,
            workflows: true,
            routines: true,
            usage: true,
            waiting: true,
        }
    }
}

pub(crate) fn document<T: Serialize>(x: &T) -> serde_json::Result<Value> {
    serde_json::to_value(x)
}

fn variant<T: Serialize>(value: &Value, variants: &[T], writing: bool) -> Value {
    let Some(name) = value.as_str() else {
        return Value::Null;
    };
    if writing {
        return Value::String(name.to_ascii_lowercase());
    }
    variants
        .iter()
        .filter_map(|item| document(item).ok())
        .find(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(name)))
        .unwrap_or_default()
}

fn agent_name(value: &Value, writing: bool) -> Value {
    if value.as_str().and_then(custom_name::number).is_some() {
        return variant::<Agent>(value, &[], true);
    }
    variant(value, &ENSEMBLE, writing)
}

/// Whether a row names an agent that this version does not know.
fn unknown_agent(section: &str, row: &Value) -> bool {
    let unknown = |name: &Value| name.is_string() && agent_name(name, false).is_null();
    match section {
        "agents" => unknown(row),
        "accounts" | "choices" | "favourites" => unknown(&row["agent"]),
        "workflows" => {
            let mut steps = row["steps"].as_array().into_iter().flatten();
            steps.any(|step| unknown(&step["agent"]))
        }
        _ => false,
    }
}

fn contains_word(value: &Value, words: &[&str]) -> bool {
    value
        .as_str()
        .is_some_and(|s| words.iter().any(|w| s.eq_ignore_ascii_case(w)))
}

fn config_value(section: &str, name: &str, value: &Value, writing: bool) -> Value {
    const MODES: [Mode; 4] = [Mode::ReadOnly, Mode::Ask, Mode::Auto, Mode::Bypass];
    match (section, name) {
        ("prefs", "theme") => {
            return variant(value, &[Theme::System, Theme::Light, Theme::Dark], writing);
        }
        ("prefs", "orchestra") => return variant(value, &Policy::ALL, writing),
        ("prefs", "mode") => return variant(value, &MODES, writing),
        ("prefs", "proxy") => {
            let text = value.as_str().unwrap_or_default().trim();
            return if text.is_empty() {
                String::new().into()
            } else if text.eq_ignore_ascii_case(PROXY_OFF) {
                PROXY_OFF.into()
            } else {
                proxy_address(text).into()
            };
        }
        ("prefs", "relay_address") => {
            let text = value.as_str().unwrap_or_default().trim();
            // A wrong address stays, so that the relay of Nimbeam does not take its place.
            return relay_address(text).unwrap_or_else(|| text.into()).into();
        }
        ("prefs", "text_size") if !matches!(value.as_u64(), Some(12..=18)) => return Value::Null,
        ("appearance", "density")
            if !writing && !contains_word(value, &["compact", "normal", "roomy"]) =>
        {
            return Value::Null;
        }
        ("pictures", _) if !writing => {
            let good = match name {
                "background_fit" => contains_word(value, &["cover", "contain", "tile", "center"]),
                "background_area" => contains_word(value, &["conversation", "window"]),
                "background_opacity" => value.as_f64().is_some_and(|v| (0.0..=1.0).contains(&v)),
                "background_blur" => value.as_f64().is_some_and(|v| (0.0..=100.0).contains(&v)),
                _ => true,
            };
            if !good {
                return Value::Null;
            }
            if matches!(name, "background_fit" | "background_area")
                && let Some(word) = value.as_str()
            {
                return Value::String(word.to_ascii_lowercase());
            }
        }
        ("", _) if value.is_array() => {
            let mut rows = Vec::new();
            for row in value.as_array().into_iter().flatten() {
                if !writing && unknown_agent(name, row) {
                    continue;
                }
                if name == "agents" {
                    rows.push(agent_name(row, writing));
                    continue;
                }
                if matches!(
                    name,
                    "projects" | "templates" | "servers" | "workflows" | "custom_agents"
                ) {
                    if !row.is_object() {
                        return Value::Null;
                    }
                    let mut next = row.clone();
                    if name == "projects" {
                        next["agent"] = agent_name(&row["agent"], writing);
                        next["mode"] = variant(&row["mode"], &MODES, writing);
                    }
                    if let Some(steps) = next.get_mut("steps").and_then(Value::as_array_mut) {
                        for step in steps.iter_mut().filter(|step| step.is_object()) {
                            step["agent"] = agent_name(&step["agent"], writing)
                        }
                    }
                    rows.push(next);
                    continue;
                }
                let Some(agent) = row.get("agent") else {
                    return Value::Null;
                };
                if name == "accounts" && row.get("name").is_none() {
                    return Value::Null;
                }
                let mut next = row.clone();
                next["agent"] = agent_name(agent, writing);
                rows.push(next);
            }
            return Value::Array(rows);
        }
        ("", "shortcuts") if !value.is_object() => return Value::Null,
        _ => {}
    }
    value.clone()
}

/// The rows of a list that can be used, and those that only stay in the file.
fn split_rows(name: &str, raw: &Value) -> (Vec<Value>, Vec<Value>) {
    let rows = raw[name].as_array().map_or(&[][..], Vec::as_slice);
    let numbered = matches!(name, "accounts" | "custom_agents");
    let accounts = match name {
        "custom_agents" => split_rows("accounts", raw).0,
        _ => Vec::new(),
    };
    let accounts: Vec<Account> = serde_json::from_value(accounts.into()).unwrap_or_default();
    let (mut good, mut rest) = (Vec::new(), Vec::new());
    let mut agents = Vec::new();
    for row in rows {
        let twice = numbered && rows.iter().filter(|r| r["id"] == row["id"]).count() > 1;
        let field = config_value("", name, &json!([row]), false);
        let trial = Value::Object(Map::from_iter([(name.to_owned(), field.clone())]));
        let fits = !twice
            && serde_json::from_value::<Settings>(trial).is_ok_and(|s| {
                agents.extend(s.custom_agents);
                let mut ids = s.accounts.iter().map(|a| a.id);
                ids.all(|id| (1..u64::MAX / 256).contains(&id)) && sound(&agents, &accounts)
            });
        match field {
            Value::Array(field) if fits && !field.is_empty() => good.extend(field),
            _ => {
                agents.truncate(good.len());
                rest.push(row.clone())
            }
        }
    }
    (good, rest)
}

/// Validate each setting separately so one bad value cannot discard the other changes.
fn overlay<T: Default + Serialize + DeserializeOwned>(
    input: &Value,
    section: &str,
    invalid: &mut Vec<String>,
) -> serde_json::Result<T> {
    let mut accepted = Map::new();
    if let Value::Object(shape) = document(&T::default())? {
        for (name, default) in shape {
            let legacy;
            let raw = if let Some(raw) = input.get(&name) {
                raw
            } else if section == "prefs"
                && name == "mode"
                && let Some(edits) = input.get("edits")
            {
                legacy = match edits.as_bool() {
                    Some(true) => Value::from("Ask"),
                    Some(false) => Value::from("ReadOnly"),
                    None => edits.clone(),
                };
                &legacy
            } else {
                continue;
            };
            let nested = section.is_empty() || name == "modules";
            let field = if nested && default.is_object() && raw.is_object() {
                match name.as_str() {
                    "prefs" => document(&overlay::<Prefs>(raw, &name, invalid)?)?,
                    "modules" => document(&overlay::<Modules>(raw, &name, invalid)?)?,
                    "appearance" => document(&overlay::<Appearance>(raw, &name, invalid)?)?,
                    "pictures" => document(&overlay::<Pictures>(raw, &name, invalid)?)?,
                    _ => raw.clone(),
                }
            } else if section.is_empty() && default.is_array() && raw.is_array() {
                let (good, rest) = split_rows(&name, input);
                if !rest.is_empty() {
                    invalid.push(name.clone())
                }
                good.into()
            } else {
                config_value(section, &name, raw, false)
            };
            let trial = Value::Object(Map::from_iter([(name.clone(), field.clone())]));
            if (section.is_empty() && default.is_object() && !field.is_object())
                || serde_json::from_value::<T>(trial).is_err()
            {
                invalid.push(name);
            } else {
                accepted.insert(name, field);
            }
        }
    }
    serde_json::from_value(Value::Object(accepted))
}

pub(crate) fn read_config(raw: &Value, notice: &mut String) -> serde_json::Result<Settings> {
    let mut invalid = Vec::new();
    let mut settings = overlay::<Settings>(raw, "", &mut invalid)?;
    settings.restrict_modes();
    if !invalid.is_empty() {
        let names = invalid.join(", ");
        let text = if invalid.len() == 1 {
            t!("{names} is not valid", names)
        } else {
            t!("{names} are not valid", names)
        };
        *notice = format!("config.json: {text}");
    }
    Ok(settings)
}

impl Settings {
    pub fn restrict_modes(&mut self) {
        if !self.prefs.allow_bypass {
            self.prefs.mode = self.prefs.mode.allowed(false);
            for project in &mut self.projects {
                project.mode = project.mode.map(|mode| mode.allowed(false))
            }
        }
    }
}

fn extras(out: &mut Map<String, Value>, known: &Value, base: &Value, raw: &Value, section: &str) {
    if let Some(fields) = raw.as_object() {
        for (k, v) in fields {
            if section == "prefs" && k == "edits" {
                continue;
            }
            if known.get(k).is_none() && base.get(k).is_none() {
                out.insert(k.clone(), v.clone());
            }
        }
    }
}

pub(crate) fn row_id(name: &str, row: &Value) -> String {
    if matches!(name, "accounts" | "custom_agents") {
        return row["id"].to_string();
    }
    match name {
        "projects" => return text_at(row, "folder").into(),
        "roadmap" => return text_at(row, "text").into(),
        "templates" | "servers" | "workflows" => return text_at(row, "name").into(),
        _ => {}
    }
    let agent = text_at(row, "agent").to_ascii_lowercase();
    if name == "choices" {
        agent
    } else {
        format!("{agent}/{}", text_at(row, "model"))
    }
}

fn keep_row_fields(name: &str, rows: &mut [Value], raw: &Value) {
    let Some(old) = raw.as_array() else { return };
    let previous: HashMap<_, _> = old.iter().map(|r| (row_id(name, r), r)).collect();
    for (i, row) in rows.iter_mut().enumerate() {
        let id = row_id(name, row);
        let Some(prior) = old
            .get(i)
            .filter(|r| row_id(name, r) == id)
            .or_else(|| previous.get(&id).copied())
        else {
            continue;
        };
        if let (Some(fields), Some(before)) = (row.as_object_mut(), prior.as_object()) {
            for (k, v) in before {
                if !(fields.contains_key(k) || name == "projects" && k == "hidden") {
                    fields.insert(k.clone(), v.clone());
                }
            }
        }
    }
}

fn merge_project_rows(name: &str, base: &Value, local: &Value, disk: &Value) -> Value {
    let (Some(base), Some(local), Some(disk)) =
        (base.as_array(), local.as_array(), disk.as_array())
    else {
        return local.clone();
    };
    let id = |row: &Value| row_id(name, row);
    let same_order = base.iter().map(id).eq(local.iter().map(id));
    let before: HashMap<_, _> = base.iter().map(|r| (id(r), r)).collect();
    let mut remote: HashMap<_, _> = disk
        .iter()
        .enumerate()
        .map(|(i, r)| (id(r), (i, r)))
        .collect();
    let mut out = Vec::new();
    let empty = if name == "projects" {
        json!(Project::default())
    } else {
        json!(RoadmapRow::default())
    };
    for mut row in local.iter().cloned() {
        let key = id(&row);
        let previous = before.get(&key).copied();
        let Some((i, current)) = remote.remove(&key) else {
            if previous != Some(&row) {
                out.push((usize::MAX, row));
            }
            continue;
        };
        let prior = previous.unwrap_or(&empty);
        if let Some(fields) = row.as_object_mut() {
            if name == "projects" && fields.get("hidden") == prior.get("hidden") {
                fields.remove("hidden");
                if current["hidden"] == true {
                    fields.insert("hidden".into(), true.into());
                }
            }
            for (field, value) in fields {
                if *value == prior[field] {
                    value.clone_from(&current[field]);
                } else if field == "roadmap" && current[field] != prior[field] {
                    *value = merge_project_rows(field, &prior[field], value, &current[field]);
                }
            }
        }
        out.push((i, row));
    }
    for (i, row) in disk.iter().enumerate() {
        let key = id(row);
        if remote.contains_key(&key) && !before.contains_key(&key) {
            out.push((i, row.clone()));
        }
    }
    if same_order {
        out.sort_by_key(|(i, _)| *i);
    }
    let out = out.into_iter().map(|(_, row)| row).collect();
    Value::Array(out)
}

/// Only controls changed since the last displayed snapshot override the editor's values.
pub(crate) fn merge_config(
    base: &Value,
    local: &Value,
    disk: &Value,
    raw: &Value,
    section: &str,
    notice: &mut String,
) -> Value {
    let mut out = Map::new();
    if let Some(fields) = local.as_object() {
        for (name, value) in fields {
            let before = &base[name];
            let remote = &disk[name];
            let previous = &raw[name];
            if value.is_object() && (section.is_empty() || name == "modules") {
                out.insert(
                    name.clone(),
                    merge_config(before, value, remote, previous, name, notice),
                );
                continue;
            }
            let changed = value != before;
            if !changed && disk.get(name).is_none() {
                continue;
            }
            if changed && remote != before && remote != value {
                *notice = format!(
                    "config.json: {}",
                    t!("kept your Settings change to {name}", name)
                );
            }
            let kept = !changed && raw.get(name).is_some();
            let merged;
            let chosen = if name == "projects" && changed && remote != before && remote != value {
                merged = merge_project_rows(name, before, value, remote);
                &merged
            } else if changed {
                value
            } else if kept {
                previous
            } else {
                remote
            };
            let mut field = config_value(section, name, chosen, true);
            // An ignored Bypass in the file must not return when the switch is enabled.
            if kept
                && section == "prefs"
                && name == "mode"
                && disk["allow_bypass"] != true
                && field == "bypass"
            {
                field = "ask".into()
            }
            if kept && name == "projects" && disk["prefs"]["allow_bypass"] != true {
                for project in field.as_array_mut().into_iter().flatten() {
                    if project["mode"] == "bypass" {
                        project["mode"] = "ask".into()
                    }
                }
            }
            if kept && field.is_null() {
                field = previous.clone();
            }
            if section.is_empty()
                && matches!(
                    name.as_str(),
                    "accounts"
                        | "custom_agents"
                        | "choices"
                        | "favourites"
                        | "projects"
                        | "templates"
                        | "servers"
                        | "workflows"
                )
                && let Some(rows) = field.as_array_mut()
            {
                keep_row_fields(name, rows, previous);
            }
            if changed
                && section.is_empty()
                && let Some(rows) = field.as_array_mut()
            {
                let mut rest = split_rows(name, raw).1;
                if matches!(name.as_str(), "accounts" | "custom_agents") {
                    rest.retain(|old| rows.iter().all(|row| row["id"] != old["id"]))
                }
                rows.extend(rest)
            }
            out.insert(name.clone(), field);
        }
    }
    extras(&mut out, local, base, raw, section);
    Value::Object(out)
}
