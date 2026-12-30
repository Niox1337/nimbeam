use crate::*;
use defaults::bindings;
use serde_json::Value;
use std::collections::HashMap;

mod defaults;
#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash, Default)]
pub enum ShortcutScope {
    #[default]
    Window,
    Prompt,
    Transcript,
    Changes,
    File,
    Shared,
    Menu,
    Field,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Chord {
    pub name: String,
    pub primary: bool,
    pub secondary: bool,
    pub alt: bool,
    pub shift: bool,
}

pub(crate) const NAMED_KEYS: [&str; 15] = [
    "tab",
    "enter",
    "escape",
    "backspace",
    "space",
    "insert",
    "delete",
    "home",
    "end",
    "pageup",
    "pagedown",
    "left",
    "right",
    "up",
    "down",
];

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Shortcut {
    pub id: String,
    pub label: String,
    pub group: String,
    pub scope: ShortcutScope,
    pub defaults: Vec<Chord>,
    pub keys: Vec<Chord>,
    pub invalid: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Bindings {
    pub rows: Vec<Shortcut>,
    pub index: HashMap<String, usize>,
    pub notice: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcuts {
    pub(crate) raw: serde_json::Value,
    pub(crate) normal: std::sync::Arc<Bindings>,
    pub(crate) modified: std::sync::Arc<Bindings>,
}

impl serde::Serialize for Shortcuts {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.raw.serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for Shortcuts {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::from(Value::deserialize(d)?))
    }
}

impl Default for Shortcuts {
    fn default() -> Self {
        static EMPTY: std::sync::LazyLock<Shortcuts> =
            std::sync::LazyLock::new(|| Shortcuts::from(Value::Object(Default::default())));
        EMPTY.clone()
    }
}

impl From<Value> for Shortcuts {
    fn from(mut raw: Value) -> Self {
        // The notifications are a part of the general settings.
        if let Some(map) = raw.as_object_mut()
            && let Some(keys) = map.shift_remove("settings_notifications")
        {
            map.entry("settings_general").or_insert(keys);
        }
        Self {
            normal: bindings(&raw, false).into(),
            modified: bindings(&raw, true).into(),
            raw,
        }
    }
}

impl ShortcutScope {
    pub fn overlaps(self, other: Self) -> bool {
        use ShortcutScope::*;
        match (self, other) {
            (Menu, _) | (_, Menu) => self == other,
            (Field, _) | (_, Field) => self != Prompt && other != Prompt,
            (Shared, _) | (_, Shared) => true,
            (File, _) | (_, File) => self == other,
            (Transcript, Changes) | (Changes, Transcript) => false,
            _ => true,
        }
    }
}

const PRIMARY: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};
const OTHER: &str = if cfg!(target_os = "macos") {
    "ctrl"
} else {
    "cmd"
};

impl Chord {
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() || text.len() > 64 {
            return None;
        }
        let mut lower: String = text
            .chars()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect();
        if lower.ends_with("++") {
            lower.pop();
            lower.push_str("plus");
        }
        let mut c = Self::default();
        for part in lower.split('+').map(str::trim) {
            let flag = match part {
                "" => return None,
                "mod" | PRIMARY => &mut c.primary,
                OTHER => &mut c.secondary,
                "alt" => &mut c.alt,
                "shift" => &mut c.shift,
                _ if !c.name.is_empty() => return None,
                _ => {
                    c.name = if part == "plus" { "+" } else { part }.into();
                    continue;
                }
            };
            if *flag {
                return None;
            }
            *flag = true;
        }
        let key = c.name.as_str();
        if let Some(num) = key.strip_prefix('f').filter(|s| !s.is_empty()) {
            let n = num.parse::<u8>().ok()?;
            if !(1..=12).contains(&n) || num != n.to_string() {
                return None;
            }
        } else {
            let named = NAMED_KEYS.contains(&key);
            if (!named || key == "space") && !c.primary && !c.secondary && !c.alt {
                return None;
            }
            if !named {
                let mut chars = key.chars();
                let first = chars.next()?;
                if first.is_control() || first.is_whitespace() || chars.next().is_some() {
                    return None;
                }
            }
        }
        Some(c)
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        for (on, name) in [
            (self.primary, "mod"),
            (self.secondary, OTHER),
            (self.alt, "alt"),
            (self.shift, "shift"),
        ] {
            if on {
                text.push_str(name);
                text.push('+');
            }
        }
        text.push_str(&self.name);
        text
    }
}

fn read_chords(value: &Value) -> Option<Vec<Chord>> {
    if let Some(s) = value.as_str() {
        return Some(if s.is_empty() {
            vec![]
        } else {
            vec![Chord::parse(s)?]
        });
    }
    let items = value.as_array()?;
    if !(1..=16).contains(&items.len()) {
        return None;
    }
    let mut keys = Vec::new();
    for item in items {
        let c = Chord::parse(item.as_str()?)?;
        if !keys.contains(&c) {
            keys.push(c);
        }
    }
    Some(keys)
}

impl Bindings {
    fn add(
        &mut self,
        raw: &Value,
        group: &str,
        scope: ShortcutScope,
        id: &str,
        label: &str,
        standard: &str,
    ) {
        let defaults: Vec<_> = standard
            .split_whitespace()
            .filter_map(Chord::parse)
            .collect();
        let custom = raw
            .get(id)
            .and_then(read_chords)
            .filter(|keys| id == "close_or_stop" || !keys.iter().any(|c| c.text() == "escape"));
        let invalid = raw.get(id).is_some() && custom.is_none();
        let keys = custom.unwrap_or_else(|| defaults.clone());
        self.index.insert(id.into(), self.rows.len());
        self.rows.push(Shortcut {
            id: id.into(),
            label: label.into(),
            group: group.into(),
            scope,
            defaults,
            keys,
            invalid,
        });
    }

    pub fn conflicts(&self, at: usize, keys: &[Chord]) -> Vec<usize> {
        let Some(row) = self.rows.get(at) else {
            return vec![];
        };
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                (i != at && row.scope.overlaps(r.scope) && keys.iter().any(|c| r.keys.contains(c)))
                    .then_some(i)
            })
            .collect()
    }

    fn validate(&mut self, raw: &Value) {
        // A restored default can displace another custom binding.
        loop {
            let rejected: Vec<_> = self
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| {
                    (r.keys != r.defaults && !self.conflicts(i, &r.keys).is_empty()).then_some(i)
                })
                .collect();
            if rejected.is_empty() {
                break;
            }
            for i in rejected {
                let r = &mut self.rows[i];
                r.keys.clone_from(&r.defaults);
                r.invalid = true;
            }
        }
        let mut bad: Vec<&str> = self
            .rows
            .iter()
            .filter(|r| r.invalid)
            .map(|r| r.id.as_str())
            .collect();
        if let Some(map) = raw.as_object() {
            for name in map.keys() {
                if bad.len() > 3 {
                    break;
                }
                if !self.index.contains_key(name) {
                    bad.push(&name[..name.floor_char_boundary(32)]);
                }
            }
        } else {
            bad.push("shortcuts");
        }
        if !bad.is_empty() {
            let more = if bad.len() > 3 { "…" } else { "" };
            bad.truncate(3);
            self.notice = format!("Invalid shortcuts · {}{more}", bad.join(", "));
        }
    }
}

pub(crate) fn chord_value(keys: &[Chord]) -> Value {
    match keys {
        [] => Value::String(String::new()),
        [c] => Value::String(c.text()),
        _ => Value::Array(keys.iter().map(|c| Value::String(c.text())).collect()),
    }
}

impl Shortcuts {
    fn apply(&mut self, changes: Vec<(String, Value)>) {
        let mut raw = match self.raw.take() {
            Value::Object(m) => m,
            _ => Default::default(),
        };
        for (id, _) in &changes {
            raw.shift_remove(id);
        }
        raw.extend(changes.into_iter().filter(|(_, value)| !value.is_null()));
        *self = Value::Object(raw).into();
    }
}

impl Settings {
    pub fn bindings(&self) -> &Bindings {
        if self.prefs.send_with_cmd {
            &self.shortcuts.modified
        } else {
            &self.shortcuts.normal
        }
    }

    pub fn rebind(&mut self, at: usize, keys: &[Chord]) {
        let rows = &self.bindings().rows;
        let Some(row) = rows.get(at) else { return };
        let mut changes = Vec::new();
        for i in self.bindings().conflicts(at, keys) {
            let keep: Vec<_> = rows[i]
                .keys
                .iter()
                .filter(|c| !keys.contains(c))
                .cloned()
                .collect();
            changes.push((rows[i].id.clone(), chord_value(&keep)));
        }
        changes.push((
            row.id.clone(),
            if keys == row.defaults {
                Value::Null
            } else {
                chord_value(keys)
            },
        ));
        self.shortcuts.apply(changes);
    }

    pub fn send_preset(&mut self, cmd: bool) {
        self.shortcuts.apply(vec![
            ("send".into(), Value::Null),
            ("new_line".into(), Value::Null),
        ]);
        self.prefs.send_with_cmd = cmd;
    }
}
