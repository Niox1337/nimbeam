//! The settings as agents on a host see and change them. Nothing in them tells of the computer of
//! the user.

use crate::*;
use serde_json::Value;

/// The fields that only concern the computer of the user.
const OWN: [(&str, &[&str]); 4] = [
    (
        "prefs",
        &[
            "computer",
            "computer_browsers",
            "editor",
            "end_with_connection",
            "folded",
            "folded_threads",
            "keep_awake",
            "phones",
            "phones_choose",
            "pins",
            "proxy",
            "proxy_hosts",
            "relay",
            "relay_address",
        ],
    ),
    (
        "pictures",
        &["agents", "background", "background_dark", "welcome"],
    ),
    ("custom_agents", &["icon"]),
    ("projects", &["icon"]),
];

fn is_own(topic: &str, field: &str) -> bool {
    let mut all = OWN.iter();
    all.any(|(name, fields)| *name == topic && fields.contains(&field))
}

fn is_path(text: &str) -> bool {
    let drive = text.as_bytes().get(1) == Some(&b':');
    text.starts_with(['/', '\\', '~']) || drive
}

/// The lines of a guide without those about fields that are left out.
pub(crate) fn guide_on_host(topic: &str, guide: &str) -> String {
    let own = |line: &&str| {
        let names = line.split_once(':').map_or("", |(names, _)| names);
        !names.split(", ").any(|name| is_own(topic, name))
    };
    guide.lines().filter(own).collect::<Vec<_>>().join("\n")
}

/// What agents on the host read of a topic.
pub(crate) fn settings_on_host(target: &Target, topic: &str, mut value: Value) -> Value {
    if let Value::Array(rows) = &mut value {
        if topic == "projects" {
            rows.retain(|row| host_of(text_at(row, "folder")).as_ref() == Some(target))
        }
        let rows = rows.iter_mut().filter_map(Value::as_object_mut);
        rows.for_each(|row| row.retain(|field, _| !is_own(topic, field)))
    } else if let Value::Object(fields) = &mut value {
        fields.retain(|field, _| !is_own(topic, field))
    }
    let paths = matches!(topic, "appearance" | "custom_agents" | "prefs" | "servers");
    let home = crate::runtime::locate::home_dir().filter(|home| home.len() > 1);
    tell(target, paths, home.as_deref(), &mut value);
    value
}

/// Names paths as the host does. Returns whether the value may be shown there.
fn tell(target: &Target, paths: bool, home: Option<&str>, value: &mut Value) -> bool {
    match value {
        Value::String(text) => {
            if let Some(host) = host_of(text) {
                *text = own_path(text).into_owned();
                return host == *target;
            }
            if let Some(home) = home {
                *text = text.replace(home, "~")
            }
            !paths || !is_path(text)
        }
        Value::Array(items) => {
            items.retain_mut(|item| tell(target, paths, home, item));
            true
        }
        Value::Object(fields) => {
            fields.retain(|_, field| tell(target, paths, home, field));
            true
        }
        _ => true,
    }
}

/// A change by an agent in this folder, with paths as this computer names them.
pub fn change_from(folder: &str, mut change: Value) -> Result<Value, String> {
    let Some(target) = host_of(folder) else {
        return Ok(change);
    };
    for (topic, value) in change.as_object_mut().into_iter().flatten() {
        let rows = match value {
            Value::Array(rows) => rows.iter_mut().collect(),
            value => vec![value],
        };
        for row in rows.into_iter().filter_map(Value::as_object_mut) {
            for (field, value) in row {
                let path = value.as_str().filter(|text| !text.is_empty());
                let folder = field == "folder" && matches!(topic.as_str(), "prefs" | "projects");
                let known = match path {
                    Some(text) if folder => is_path(text) && !text.starts_with('~'),
                    Some(text) if topic == "appearance" => !is_path(text),
                    _ => !is_own(topic, field),
                };
                if !known {
                    return Err(format!(
                        "Nothing was changed: {topic}.{field} is unknown or its value is not valid."
                    ));
                }
                if let Some(text) = path.filter(|_| folder) {
                    *value = remote_folder(&target, text).into()
                }
            }
        }
    }
    Ok(change)
}
