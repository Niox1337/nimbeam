use crate::*;
use nimbeam_locale::t;
use serde_json::Value;
use std::{
    fs,
    io::{self, Read},
    ops::ControlFlow,
    process::Stdio,
    sync::mpsc,
};

/// A value sent to an agent and the name shown in the menu.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct ModelItem {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Models {
    pub agent: Agent,
    #[serde(default)]
    pub names: Vec<ModelItem>,
    #[serde(default)]
    pub efforts: Vec<ModelItem>,
    /// The model and the effort of a new session for which none is chosen.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub level: String,
}

pub(crate) const CLAUDE_MODELS: [&str; 3] = ["fable", "opus", "sonnet"];
pub(crate) const CLAUDE_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
pub(crate) const AGY_EFFORTS: [&str; 4] = ["low", "medium", "high", "xhigh"];

/// One request for the models of an installed program.
pub struct ModelSearch {
    agent: Agent,
    work: Work,
}

enum Work {
    /// A command that prints the models.
    Print(Box<Print>),
    /// The agent itself, which tells its models when a session starts.
    Run(Box<Aside>),
}

struct Print {
    child: std::process::Child,
    out: Vec<u8>,
    until_ns: u64,
    rx: mpsc::Receiver<Vec<u8>>,
    eof: bool,
}

/// Whether the program of the agent tells its models without a session.
pub fn prints_models(agent: Agent) -> bool {
    matches!(agent, Agent::Claude | Agent::Codex | Agent::Antigravity)
}

pub(crate) fn named(id: &str, name: &str) -> ModelItem {
    ModelItem {
        id: id.into(),
        name: if name.is_empty() { id } else { name }.into(),
        ..Default::default()
    }
}

pub fn claude_models() -> Models {
    Models {
        agent: Agent::Claude,
        names: CLAUDE_MODELS
            .map(|id| ModelItem {
                levels: CLAUDE_EFFORTS.map(String::from).into(),
                ..named(id, "")
            })
            .into(),
        efforts: CLAUDE_EFFORTS.map(|id| named(id, "")).into(),
        ..Default::default()
    }
}

/// The models in the greeting of Claude, without the entry that stands for no choice.
pub(crate) fn offered_models(list: &Value) -> Models {
    let mut found = Models {
        agent: Agent::Claude,
        ..Default::default()
    };
    for m in rows(list) {
        let id = text_at(m, "value");
        if matches!(id, "" | "default") {
            continue;
        }
        let mut item = named(id, text_at(m, "displayName"));
        let levels = rows(&m["supportedEffortLevels"]).iter();
        item.levels = levels.filter_map(Value::as_str).map(String::from).collect();
        for level in &item.levels {
            if !found.efforts.iter().any(|e| e.id == *level) {
                found.efforts.push(named(level, ""))
            }
        }
        found.names.push(item)
    }
    found
}

impl Models {
    pub fn levels(&self, model: &str) -> Vec<ModelItem> {
        if matches!(
            self.agent,
            Agent::Claude | Agent::Codex | Agent::Pi | Agent::PiRust
        ) && let Some(item) = self.names.iter().find(|m| m.id == model)
        {
            return item.levels.iter().map(|id| named(id, "")).collect();
        }
        self.efforts.clone()
    }
}

impl Stage {
    pub fn default_choice(&self, agent: Agent) -> Choice {
        self.choices
            .iter()
            .find(|c| c.agent == agent)
            .cloned()
            .unwrap_or_else(|| Choice {
                agent,
                ..Default::default()
            })
    }
}

pub(crate) fn run_choice(g: &Stage, i: usize, agent: Agent) -> Choice {
    let Some(t) = g.threads.get(i).filter(|t| t.conductor == agent) else {
        return g.default_choice(agent);
    };
    Choice {
        agent,
        model: t.model.clone(),
        effort: t.effort.clone(),
    }
}

pub(crate) fn run_error(job: &Job, detail: &str) -> String {
    let message = if detail.is_empty() {
        t!(
            "{agent} refused the request.",
            agent = job.seat.agent.label()
        )
    } else {
        detail.into()
    };
    if job.model.is_empty() || message.contains(&job.model) {
        return message;
    }
    format!("{} ({})\n{message}", job.seat.agent.label(), job.model)
}

pub fn load_models(dir: &str) -> Vec<Models> {
    fs::read(format!("{dir}/../models.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_models(dir: &str, lists: &[Models]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = format!("{dir}/../models.json");
    match fs::read(&path) {
        Ok(bytes) => {
            serde_json::from_slice::<Vec<Models>>(&bytes)?;
        }
        Err(e)
            if e.kind() == io::ErrorKind::NotFound && !std::path::Path::new(&path).is_symlink() => {
        }
        Err(e) => return Err(e),
    }
    write_whole(&path, &serde_json::to_string(lists)?)
}

pub(crate) fn bundled_models(text: &str) -> Models {
    let mut list = Models {
        agent: Agent::Codex,
        ..Default::default()
    };
    let Ok(data) = serde_json::from_str::<Value>(text) else {
        return list;
    };
    for m in rows(&data["models"]) {
        let id = text_at(m, "slug");
        if id.is_empty() || text_at(m, "visibility") == "hide" {
            continue;
        }
        let mut item = named(id, text_at(m, "display_name"));
        for level in rows(&m["supported_reasoning_levels"]) {
            let effort = text_at(level, "effort");
            if effort.is_empty() {
                continue;
            }
            item.levels.push(effort.into());
            if !list.efforts.iter().any(|e| e.id == effort) {
                list.efforts.push(named(effort, ""))
            }
        }
        list.names.push(item);
    }
    list
}

/// Tells what a new session uses when no model is chosen.
pub(crate) fn note_default(job: &Job, model: &str, level: &str, out: &mut Vec<Event>) {
    if job.session.is_empty() && job.model.is_empty() && !model.is_empty() {
        let level = if job.effort.is_empty() { level } else { "" };
        out.push(Event::Models(Models {
            agent: job.seat.agent,
            default: model.into(),
            level: level.into(),
            ..Models::default()
        }))
    }
}

/// The model and the effort in an id of Antigravity.
pub fn agy_parts(id: &str) -> (&str, &str) {
    id.rsplit_once('-')
        .filter(|(_, level)| AGY_EFFORTS.contains(level))
        .unwrap_or((id, ""))
}

/// The model in the settings of Antigravity, which name it as "Gemini 4 Neon (High)".
pub(crate) fn agy_default(settings: &[u8]) -> String {
    let settings: Value = serde_json::from_slice(settings).unwrap_or_default();
    agy_id(text_at(&settings, "model"))
}

/// The id that a name of Antigravity stands for.
pub fn agy_id(name: &str) -> String {
    let name = name.to_lowercase();
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join("-")
}

fn agy_models(text: &str) -> Models {
    let mut list = Models {
        agent: Agent::Antigravity,
        ..Default::default()
    };
    for line in text.lines() {
        let Some((mut id, mut name)) = line.split_once('\t') else {
            continue;
        };
        if id.is_empty() || name.contains('\t') {
            continue;
        }
        let (base, level) = agy_parts(id);
        if !level.is_empty() {
            id = base;
            if let Some((prefix, _)) = name.split_once(" (") {
                name = prefix
            }
            if !list.efforts.iter().any(|e| e.id == level) {
                list.efforts.push(named(level, ""))
            }
        }
        if !list.names.iter().any(|m| m.id == id) {
            list.names.push(named(id, name))
        }
    }
    list
}

pub fn list_models(
    agent: Agent,
    g: &mut Stage,
    now_ns: u64,
    wake: &Wake,
) -> io::Result<ModelSearch> {
    let until_ns = now_ns.saturating_add(ERRAND_NS);
    let args: &[&str] = match agent {
        Agent::Codex => &["debug", "models", "--bundled"],
        Agent::Antigravity => &["models"],
        _ => {
            let run = Aside::list_models(g, agent, until_ns, wake)?;
            let work = Work::Run(Box::new(run));
            return Ok(ModelSearch { agent, work });
        }
    };
    let home = home_dir().unwrap_or_else(|| "/".into());
    let mut cmd = command(
        agent.program(),
        args.iter().copied().map(String::from).collect(),
        &home,
        false,
    )?;
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut cmd,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    let child = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let (tx, rx) = mpsc::sync_channel(2);
    let mut print = Box::new(Print {
        child,
        out: Vec::new(),
        until_ns,
        rx,
        eof: false,
    });
    let pipe = print.child.stdout.take();
    let mut pipe = pipe.ok_or(io::ErrorKind::BrokenPipe)?;
    std::thread::Builder::new().spawn(move || {
        loop {
            let mut bytes = vec![0; 65536];
            let n = match pipe.read(&mut bytes) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            bytes.truncate(n);
            if tx.send(bytes).is_err() || n == 0 {
                break;
            }
        }
    })?;
    let work = Work::Print(print);
    Ok(ModelSearch { agent, work })
}

impl ModelSearch {
    /// Goes on, or ends with the models and what the agent said when it failed.
    pub fn poll(mut self, now_ns: u64, wake: &Wake) -> ControlFlow<(Models, String), Self> {
        let agent = self.agent;
        let none = Models {
            agent,
            ..Models::default()
        };
        match &mut self.work {
            Work::Run(run) => {
                if !run.over(now_ns, wake) {
                    return ControlFlow::Continue(self);
                }
                ControlFlow::Break(match run.models() {
                    Some(list) => (list, String::new()),
                    None => (
                        none,
                        run.fault().map_or_else(|| no_models(agent), String::from),
                    ),
                })
            }
            Work::Print(print) => match print.poll(now_ns) {
                Some(true) => {
                    let text = std::str::from_utf8(&print.out).unwrap_or_default();
                    let list = if agent == Agent::Codex {
                        bundled_models(text)
                    } else {
                        agy_models(text)
                    };
                    ControlFlow::Break((list, String::new()))
                }
                Some(false) => ControlFlow::Break((none, no_models(agent))),
                None => ControlFlow::Continue(self),
            },
        }
    }
}

pub fn no_models(agent: Agent) -> String {
    t!("Could not list models for {agent}.", agent = agent.label())
}

impl Print {
    /// Whether the command has succeeded, once it has ended.
    fn poll(&mut self, now_ns: u64) -> Option<bool> {
        let from = self.out.len();
        while now_ns < self.until_ns && self.out.len() < 16_777_216 {
            if self.out.len() - from >= TURN_BYTES as usize {
                return None;
            }
            if !self.eof {
                match self.rx.try_recv() {
                    Ok(chunk) if chunk.is_empty() => self.eof = true,
                    Ok(chunk) => {
                        self.out.extend(chunk);
                        continue;
                    }
                    Err(mpsc::TryRecvError::Empty) => return None,
                    Err(mpsc::TryRecvError::Disconnected) => return Some(false),
                }
            }
            return match self.child.try_wait() {
                Ok(exit) => exit.map(|exit| exit.success()),
                Err(_) => Some(false),
            };
        }
        Some(false)
    }
}

impl Drop for Print {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
