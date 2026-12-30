use crate::*;
use nimbeam_locale::t;
use serde_json::Value;
use std::{
    fs,
    io::{self, Read},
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
    #[serde(default)]
    pub automatic: bool,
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
    pub agent: Agent,
    pub(crate) child: std::process::Child,
    pub(crate) out: Vec<u8>,
    pub(crate) until_ns: u64,
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    eof: bool,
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
        names: CLAUDE_MODELS.map(|id| named(id, "")).into(),
        efforts: CLAUDE_EFFORTS.map(|id| named(id, "")).into(),
        ..Default::default()
    }
}

impl Models {
    pub fn levels(&self, model: &str) -> Vec<ModelItem> {
        if matches!(self.agent, Agent::Codex | Agent::Pi)
            && let Some(item) = self.names.iter().find(|m| m.id == model)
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

pub fn list_models(agent: Agent, now_ns: u64) -> Option<ModelSearch> {
    let args: &[&str] = match agent {
        Agent::Codex => &["debug", "models", "--bundled"],
        Agent::Antigravity => &["models"],
        _ => return None,
    };
    let home = home_dir().unwrap_or_else(|| "/".into());
    let mut cmd = command(
        agent.program(),
        args.iter().copied().map(String::from).collect(),
        &home,
        false,
    )
    .ok()?;
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut cmd,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    let child = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let (tx, rx) = mpsc::sync_channel(2);
    let mut search = ModelSearch {
        agent,
        child,
        out: Vec::new(),
        until_ns: now_ns.saturating_add(ERRAND_NS),
        rx,
        eof: false,
    };
    let mut pipe = search.child.stdout.take()?;
    std::thread::Builder::new()
        .spawn(move || {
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
        })
        .ok()?;
    Some(search)
}

impl ModelSearch {
    pub fn poll(mut self, now_ns: u64, list: &mut Models) -> Option<Self> {
        let from = self.out.len();
        while now_ns < self.until_ns && self.out.len() < 16_777_216 {
            if self.out.len() - from >= TURN_BYTES as usize {
                return Some(self);
            }
            if !self.eof {
                match self.rx.try_recv() {
                    Ok(chunk) if chunk.is_empty() => self.eof = true,
                    Ok(chunk) => {
                        self.out.extend(chunk);
                        continue;
                    }
                    Err(mpsc::TryRecvError::Empty) => return Some(self),
                    Err(mpsc::TryRecvError::Disconnected) => return None,
                }
            }
            let Some(exit) = self.child.try_wait().ok()? else {
                return Some(self);
            };
            if exit.success() {
                let text = std::str::from_utf8(&self.out).unwrap_or_default();
                *list = if self.agent == Agent::Codex {
                    bundled_models(text)
                } else {
                    agy_models(text)
                };
            }
            return None;
        }
        None
    }
}

impl Drop for ModelSearch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
