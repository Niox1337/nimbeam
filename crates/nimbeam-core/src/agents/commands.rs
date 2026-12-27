use crate::*;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Slash {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub hint: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct CommandList {
    pub agent: Agent,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub items: Vec<Slash>,
}

/// Both Claude messages describe the same run and can arrive in either order.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TurnCommands {
    pub(crate) claude: CommandList,
    pub(crate) terminal: Vec<String>,
    pub(crate) skill: String,
}

impl CommandList {
    fn add(&mut self, name: &str, detail: &str, hint: &str) {
        if name.is_empty()
            || name.starts_with('/')
            || name
                .chars()
                .any(|c| c.is_ascii_control() || c.is_whitespace())
            || self.items.iter().any(|item| item.name == name)
        {
            return;
        }
        self.items.push(Slash {
            name: name.into(),
            description: headline(detail, 100),
            hint: headline(hint, 100),
        });
    }
}

pub(crate) fn acp_commands(update: &Value, agent: Agent, out: &mut Vec<Event>) {
    let Some(commands) = update["availableCommands"].as_array() else {
        return;
    };
    let mut list = CommandList {
        agent,
        ..Default::default()
    };
    for row in commands {
        list.add(
            text_at(row, "name"),
            text_at(row, "description"),
            text_at(&row["input"], "hint"),
        )
    }
    out.push(Event::Commands(list))
}

pub(crate) fn pi_commands(v: &Value, out: &mut Vec<Event>) {
    if !flag_at(v, "success") {
        return;
    }
    let Some(commands) = v["data"]["commands"].as_array().filter(|c| c.len() <= 4096) else {
        return;
    };
    let mut list = CommandList {
        agent: Agent::Pi,
        ..Default::default()
    };
    for row in commands {
        list.add(text_at(row, "name"), text_at(row, "description"), "")
    }
    out.push(Event::Commands(list))
}

impl TurnCommands {
    pub fn names(&mut self, v: &Value, out: &mut Vec<Event>) {
        for name in rows(&v["terminal_slash_commands"]) {
            self.terminal.push(name.as_str().unwrap_or_default().into())
        }
        let mut found = false;
        for field in ["slash_commands", "skills"] {
            let Some(names) = v[field].as_array() else {
                continue;
            };
            found = true;
            for name in names {
                self.claude.add(name.as_str().unwrap_or_default(), "", "")
            }
        }
        if found || !self.terminal.is_empty() {
            self.publish(out)
        }
    }

    pub fn details(&mut self, body: &Value, out: &mut Vec<Event>, replace: bool) {
        let Some(commands) = body["commands"].as_array() else {
            return;
        };
        let mut list = CommandList::default();
        for row in commands {
            list.add(
                text_at(row, "name"),
                text_at(row, "description"),
                text_at(row, "argumentHint"),
            )
        }
        if !replace {
            for item in &self.claude.items {
                list.add(&item.name, &item.description, &item.hint)
            }
        }
        self.claude = list;
        self.publish(out)
    }

    fn publish(&mut self, out: &mut Vec<Event>) {
        self.claude
            .items
            .retain(|item| !self.terminal.contains(&item.name));
        out.push(Event::Commands(self.claude.clone()))
    }
}

pub(crate) fn codex_skills(v: &Value, job: &mut Job) -> Vec<Event> {
    let mut out = Vec::new();
    let wanted = slash_name(&job.prompt);
    for entry in rows(&v["result"]["data"]) {
        if text_at(entry, "cwd") != job.folder {
            continue;
        }
        let Some(skills) = entry["skills"].as_array() else {
            continue;
        };
        let mut list = CommandList {
            agent: Agent::Codex,
            ..Default::default()
        };
        for row in skills {
            let path = text_at(row, "path");
            if !flag_at(row, "enabled") || path.is_empty() {
                continue;
            }
            let name = text_at(row, "name");
            let mut detail = text_at(&row["interface"], "shortDescription");
            if detail.is_empty() {
                detail = text_at(row, "shortDescription")
            }
            if detail.is_empty() {
                detail = text_at(row, "description")
            }
            let before = list.items.len();
            list.add(name, detail, "");
            if before != list.items.len() && job.commands.skill.is_empty() && wanted == name {
                job.commands.skill = format!(
                    r#",{{"type":"skill","name":{},"path":{}}}"#,
                    encode(name),
                    encode(path)
                );
            }
        }
        out.push(Event::Commands(list));
        break;
    }
    if job.prompt.starts_with('/') {
        out.push(Event::Send(codex_session(job)))
    }
    out
}

/// Whether an agent runs this prompt as a command. A path is not one.
pub(crate) fn is_command(prompt: &str) -> bool {
    let name = slash_name(prompt);
    !name.is_empty() && !name.contains('/')
}

pub(crate) fn slash_name(text: &str) -> &str {
    text.strip_prefix('/')
        .and_then(|s| s.split(char::is_whitespace).next())
        .unwrap_or_default()
}
