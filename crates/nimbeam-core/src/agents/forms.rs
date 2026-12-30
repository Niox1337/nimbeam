use crate::*;
use nimbeam_locale::{mark, t};
use serde_json::Value;

pub(crate) fn form_reply(id: &str, action: &str, content: &str) -> String {
    let extra = if action == "accept" {
        format!(",\"content\":{{{content}}}")
    } else {
        String::new()
    };
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"action\":\"{action}\"{extra}}}}}\n")
}

pub(crate) fn acp_elicit(v: &Value, id: &str, job: &Job, out: &mut Vec<Event>) {
    if !v["id"].is_string() && v["id"].as_i64().is_none() {
        return;
    }
    let event = form_event(&v["params"], id, job);
    let declined = matches!(event, Event::Send(_));
    out.push(event);
    if declined {
        out.push(Event::Step(mark!("Unsupported form declined.").into()));
    }
}

/// Asks the user to fill in a form, or declines one that cannot be shown.
pub(crate) fn form_event(params: &Value, id: &str, job: &Job) -> Event {
    if id.len() <= 1024
        && encode(params).len() <= 65536
        && let Some(ask) = form_ask(params, id, job)
    {
        return Event::Ask(ask);
    }
    Event::Send(form_reply(id, "decline", ""))
}

fn form_keys(v: &Value, allowed: &[&str]) -> bool {
    let Some(map) = v.as_object() else {
        return false;
    };
    map.len() <= allowed.len() + 1
        && map.iter().all(|(name, value)| {
            (name == "_meta" || allowed.contains(&name.as_str()))
                && (!matches!(name.as_str(), "title" | "description")
                    || value.is_null()
                    || value.is_string())
        })
}

fn form_ask(params: &Value, id: &str, job: &Job) -> Option<Ask> {
    if text_at(params, "mode") != "form" {
        return None;
    }
    if let Some(session) = params.get("sessionId") {
        if job.session.is_empty()
            || session.as_str()? != job.session
            || params.get("requestId").is_some()
        {
            return None;
        }
        if !params["toolCallId"].is_null() && !params["toolCallId"].is_string() {
            return None;
        }
    } else {
        let parent = params.get("requestId")?;
        if params.get("toolCallId").is_some() {
            return None;
        }
        if let Some(request) = parent.as_str() {
            if job.steer_id.is_empty() || request != job.steer_id {
                return None;
            }
        } else if job.acp_request == 0 || parent.as_u64()? != job.acp_request {
            return None;
        }
    }
    let schema = params.get("requestedSchema")?;
    if !form_keys(
        schema,
        &["type", "properties", "required", "title", "description"],
    ) || text_at(schema, "type") != "object"
    {
        return None;
    }
    let properties = schema["properties"].as_object()?;
    if properties.len() > 64 {
        return None;
    }
    let mut required = Vec::new();
    if !schema["required"].is_null() {
        let names = schema["required"].as_array()?;
        if names.len() > properties.len() {
            return None;
        }
        for item in names {
            let name = item.as_str()?;
            if !properties.contains_key(name) || required.contains(&name) {
                return None;
            }
            required.push(name);
        }
    }
    let message = text_at(params, "message");
    if message.trim().is_empty() {
        return None;
    }
    let mut ask = Ask {
        id: id.into(),
        tool: mark!("Question").into(),
        detail: message.into(),
        form: true,
        ..Default::default()
    };
    for (name, value) in properties {
        if name.trim().is_empty() {
            return None;
        }
        ask.questions
            .push(form_field(name, value, required.contains(&name.as_str()))?);
    }
    Some(ask)
}

fn form_options(v: &Value, titled: &str) -> Option<Vec<OptionRow>> {
    let plain = !v["enum"].is_null();
    let options = v[if plain { "enum" } else { titled }].as_array()?;
    if options.is_empty() || options.len() > 128 || plain && !v[titled].is_null() {
        return None;
    }
    let mut rows = Vec::<OptionRow>::new();
    for opt in options {
        if !plain && !form_keys(opt, &["const", "title", "description"]) {
            return None;
        }
        let value = if plain {
            opt.as_str()?
        } else {
            opt["const"].as_str()?
        };
        let label = if plain { value } else { text_at(opt, "title") };
        if label.trim().is_empty()
            || rows
                .iter()
                .any(|row| row.value == value || row.label == label)
        {
            return None;
        }
        rows.push(OptionRow {
            label: label.into(),
            value: value.into(),
            description: text_at(opt, "description").into(),
            ..Default::default()
        });
    }
    Some(rows)
}

fn form_field(name: &str, v: &Value, required: bool) -> Option<Enquiry> {
    let kind = text_at(v, "type");
    let title = text_at(v, "title");
    let mut text = if title.trim().is_empty() { name } else { title }.to_owned();
    if !required {
        text.push_str(&format!(" ({})", t!("optional")))
    }
    let description = text_at(v, "description");
    if !description.is_empty() {
        text.push('\n');
        text.push_str(description)
    }
    let mut q = Enquiry {
        id: name.into(),
        text,
        kind: kind.into(),
        required,
        valid: !required,
        ..Default::default()
    };
    let mut allowed = vec!["type", "title", "description", "default"];
    let (low, high) = match kind {
        "string" => {
            allowed.extend(["enum", "oneOf", "format", "pattern"]);
            if !v["format"].is_null() || !v["pattern"].is_null() {
                return None;
            }
            if !v["enum"].is_null() || !v["oneOf"].is_null() {
                q.options = form_options(v, "oneOf")?
            }
            ("minLength", "maxLength")
        }
        "boolean" => {
            q.options = [(t!("Yes"), "true"), (t!("No"), "false")]
                .map(|(label, value)| OptionRow {
                    label: label.into(),
                    value: value.into(),
                    ..Default::default()
                })
                .into();
            ("", "")
        }
        "number" | "integer" => ("minimum", "maximum"),
        "array" => {
            allowed.push("items");
            let items = v.get("items")?;
            if items.get("type").is_some() {
                if text_at(items, "type") != "string" || !form_keys(items, &["type", "enum"]) {
                    return None;
                }
            } else if !form_keys(items, &["anyOf"]) {
                return None;
            }
            q.multiple = true;
            q.options = form_options(items, "anyOf")?;
            ("minItems", "maxItems")
        }
        _ => return None,
    };
    q.custom = q.options.is_empty();
    if !low.is_empty() {
        allowed.extend([low, high]);
        for field in [low, high] {
            let n = &v[field];
            if !n.is_null() {
                n.as_f64()?;
                if kind == "string" || q.multiple {
                    n.as_u64()?;
                }
                q.text.push_str(" · ");
                q.text.push_str(&if field == low {
                    t!("min {n}", n)
                } else {
                    t!("max {n}", n)
                });
            }
        }
        if let (Some(lo), Some(hi)) = (v[low].as_f64(), v[high].as_f64())
            && lo > hi
        {
            return None;
        }
        if required && (kind == "string" && q.custom || q.multiple) && count_at(v, high) == Some(0)
        {
            return None;
        }
        if q.multiple && count_at(v, low).unwrap_or_default() > q.options.len() as u64 {
            return None;
        }
    }
    if !form_keys(v, &allowed) {
        return None;
    }
    let d = &v["default"];
    if !d.is_null() {
        let valid = match kind {
            "boolean" => d.is_boolean(),
            "integer" => d.as_i64().is_some(),
            "number" => d.as_f64().is_some(),
            "string" => {
                d.is_string()
                    && (q.custom
                        || q.options
                            .iter()
                            .any(|r| r.value == d.as_str().unwrap_or_default()))
            }
            _ => {
                let values = d.as_array()?;
                if values.len() > q.options.len() {
                    return None;
                }
                let mut seen = Vec::new();
                for item in values {
                    let value = item.as_str()?;
                    if seen.contains(&value) || !q.options.iter().any(|r| r.value == value) {
                        return None;
                    }
                    seen.push(value);
                }
                true
            }
        };
        if !valid {
            return None;
        }
    }
    q.bounds = v.clone();
    Some(q)
}

pub(crate) fn form_value(q: &Enquiry) -> Option<String> {
    if q.selected.is_empty() && q.own.is_empty() {
        return (!q.required).then(String::new);
    }
    if q.multiple {
        let n = q.selected.len() as u64;
        if n < count_at(&q.bounds, "minItems").unwrap_or(0)
            || n > count_at(&q.bounds, "maxItems").unwrap_or(n)
        {
            return None;
        }
        let mut values = Vec::new();
        for &i in &q.selected {
            values.push(&q.options.get(i)?.value)
        }
        return Some(encode(&values));
    }
    let value = if q.custom {
        &q.own
    } else {
        &q.options.get(*q.selected.first()?)?.value
    };
    if q.kind == "boolean" {
        return Some(value.clone());
    }
    if q.kind == "string" {
        let n = value.chars().count() as u64;
        if q.custom && value.trim().is_empty()
            || n < count_at(&q.bounds, "minLength").unwrap_or(0)
            || n > count_at(&q.bounds, "maxLength").unwrap_or(n)
        {
            return None;
        }
        return Some(encode(value));
    }
    let number: serde_json::Number = serde_json::from_str(value).ok()?;
    let n = number.as_f64()?;
    if q.kind == "integer" && number.as_i64().is_none() {
        return None;
    }
    if q.bounds["minimum"].as_f64().is_some_and(|lo| n < lo)
        || q.bounds["maximum"].as_f64().is_some_and(|hi| n > hi)
    {
        return None;
    }
    Some(value.trim().into())
}

pub(crate) fn form_accept(ask: &Ask) -> Option<String> {
    let mut answers = Vec::new();
    for q in &ask.questions {
        let value = form_value(q)?;
        if !value.is_empty() {
            answers.push(format!("{}:{value}", encode(&q.id)))
        }
    }
    Some(form_reply(&ask.id, "accept", &answers.join(",")))
}
