//! The tool with which agents act in Nimbeam itself.

use crate::*;
use serde_json::{Value, json};

pub(crate) const APP: &str = "app";

pub(crate) const APP_FIELDS: [&str; 13] = [
    "do",
    "thread",
    "query",
    "everywhere",
    "prompt",
    "folder",
    "agent",
    "model",
    "effort",
    "run",
    "report",
    "path",
    "minutes",
];

/// A thread an agent wants to start. Empty fields are as in its own thread.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct NewThread {
    pub prompt: String,
    pub folder: String,
    pub agent: Option<Agent>,
    pub model: String,
    pub effort: String,
    /// The name of a workflow, or `orchestra`.
    pub run: String,
    /// Whether the agent gets a turn when the thread is done.
    pub report: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppAction {
    List {
        query: String,
        everywhere: bool,
    },
    Read(u64),
    Open(u64),
    /// Without an id the thread of the agent.
    Fork(Option<u64>),
    New(Box<NewThread>),
    Send(u64, String),
    /// Gives the thread of the agent a turn after so many minutes.
    Wake(u64, String),
    File(String),
    Changes,
    Terminal,
}

pub(crate) fn app_tool(name: &str, schema: &str) -> Value {
    json!({
        "name": name,
        "description": "Act in Nimbeam, the app the user talks to you in: find, read, open, fork, start or message threads, or show a file, the changes or the terminal. Only when the user asks for it. wake gives you a turn in this thread later, to check on something that takes long. When you ask the user to choose, an option that names a picture file shows the picture.",
        "_meta": {"anthropic/alwaysLoad": false},
        schema: {
            "type": "object",
            "properties": {
                "do": {"type": "string", "enum": ["list", "read", "open", "fork", "new", "send", "wake", "file", "changes", "terminal"]},
                "thread": {"type": "integer", "description": "Id from list. fork without it copies this thread."},
                "query": {"type": "string", "description": "Text to find with list."},
                "everywhere": {"type": "boolean", "description": "list all projects, not only this one."},
                "prompt": {"type": "string", "description": "For new, send and wake."},
                "folder": {"type": "string", "description": "Project for new. This and the next fields are as here if left out."},
                "agent": {"type": "string"},
                "model": {"type": "string"},
                "effort": {"type": "string"},
                "run": {"type": "string", "description": "For new: orchestra or the name of a workflow."},
                "report": {"type": "boolean", "description": "For new: you get a turn when it is done."},
                "path": {"type": "string", "description": "Text file in this project for file, such as src/main.rs:12."},
                "minutes": {"type": "integer", "description": "For wake, 1 to 1440. A new time replaces the last."}
            },
            "required": ["do"]
        }
    })
}

pub(crate) fn parse_app(arguments: &Value) -> Result<ServiceAction, String> {
    let text = |name| text_at(arguments, name).trim().to_owned();
    let id = &arguments["thread"];
    let id = id.as_u64().or_else(|| id.as_str()?.trim().parse().ok());
    let thread = || id.ok_or("Give the id of a thread. list shows them.");
    let prompt = || match text("prompt") {
        text if text.is_empty() => Err("Give a prompt."),
        text => Ok(text),
    };
    let action = match text_at(arguments, "do") {
        "list" => AppAction::List {
            query: text("query"),
            everywhere: arguments["everywhere"] == true,
        },
        "read" => AppAction::Read(thread()?),
        "open" => AppAction::Open(thread()?),
        "fork" => AppAction::Fork(id),
        "send" => AppAction::Send(thread()?, prompt()?),
        "wake" => {
            let minutes = &arguments["minutes"];
            let minutes = minutes
                .as_u64()
                .or_else(|| minutes.as_str()?.trim().parse().ok());
            let minutes = minutes.filter(|n| (1..=1440).contains(n));
            AppAction::Wake(minutes.ok_or("Give 1 to 1440 minutes.")?, prompt()?)
        }
        "new" => {
            let name = text("agent");
            let agent = Agent::parse(&name);
            if agent.is_none() && !name.is_empty() {
                return Err(format!("There is no agent {name}."));
            }
            AppAction::New(Box::new(NewThread {
                prompt: prompt()?,
                folder: text("folder"),
                agent,
                model: text("model"),
                effort: text("effort"),
                run: text("run"),
                report: arguments["report"] == true,
            }))
        }
        "file" if !text("path").is_empty() => AppAction::File(text("path")),
        "file" => return Err("file needs a path.".into()),
        "changes" => AppAction::Changes,
        "terminal" => AppAction::Terminal,
        _ => return Err("do is not valid.".into()),
    };
    Ok(ServiceAction::App(action))
}
