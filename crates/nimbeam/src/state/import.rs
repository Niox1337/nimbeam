use super::*;
use nimbeam_core::{Conversation, conversations, import_conversation};

pub enum ImportMsg {
    Open,
    Query(String),
    Select(usize, bool),
    Choose,
}

pub enum ImportResult {
    List(Vec<Conversation>),
    Thread(Box<Result<(Thread, bool), String>>, u64),
}

#[derive(Default)]
pub struct ImportState {
    pub open: bool,
    pub query: String,
    /// The conversations found, those of the current folder first. Nothing while they are read.
    pub list: Option<Vec<Conversation>>,
    pub hits: Vec<usize>,
    pub selected: usize,
    /// Rises when the list has to scroll to the selected row.
    pub reveal: u64,
    /// The conversation that is being read.
    pub chosen: Option<Conversation>,
    pub problem: String,
}

impl State {
    /// The agents in use whose stored conversations can be read.
    pub fn import_agents(&self) -> Vec<Agent> {
        [Agent::Claude, Agent::Codex]
            .into_iter()
            .filter(|&a| self.settings.uses(a))
            .collect()
    }

    fn import_folder(&self) -> &str {
        self.at()
            .map_or(&self.setup.folder, |i| self.stage.threads[i].home())
    }
}

pub fn update_import(s: &mut State, msg: ImportMsg) {
    let m = &mut s.import;
    match msg {
        ImportMsg::Open => {
            *m = ImportState {
                open: true,
                ..Default::default()
            };
            s.focus(Focus::Menu("import_query"))
        }
        ImportMsg::Query(query) => {
            m.query = query;
            m.problem.clear();
            match_conversations(m)
        }
        ImportMsg::Select(i, reveal) => {
            m.selected = i;
            m.reveal += u64::from(reveal)
        }
        ImportMsg::Choose => {
            if m.chosen.is_none()
                && let Some(list) = &m.list
            {
                m.problem.clear();
                m.chosen = m.hits.get(m.selected).map(|&i| list[i].clone())
            }
        }
    }
}

fn match_conversations(m: &mut ImportState) {
    let query = folded_text(m.query.trim());
    m.hits = m
        .list
        .iter()
        .flatten()
        .enumerate()
        .filter(|(_, c)| {
            [&c.title, &c.folder]
                .iter()
                .any(|t| match_at(t, &query).is_some())
        })
        .map(|(i, _)| i)
        .collect();
    m.selected = 0;
    m.reveal += 1
}

/// Lists and reads stored conversations on a thread of its own.
pub fn import_work(
    s: &mut State,
    dir: &str,
    job: &mut Option<Worker<ImportResult>>,
    notify: &Notify,
) {
    if let Some(worker) = job {
        let result = match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            result => result.ok(),
        };
        *job = None;
        if s.import.open {
            match result {
                Some(ImportResult::List(list)) => show_conversations(s, list),
                Some(ImportResult::Thread(read, at)) => {
                    if s.import.chosen.is_some() {
                        add_conversation(s, dir, *read, at)
                    }
                }
                None => {
                    s.import.list.get_or_insert_default();
                    s.import.chosen = None;
                    s.import.problem = t!("Could not read the conversations.").into()
                }
            }
        }
    }
    if !s.import.open {
        return;
    }
    let started = if let Some(c) = s.import.chosen.clone() {
        Worker::start(notify, move || {
            ImportResult::Thread(Box::new(import_conversation(&c)), c.at_ms)
        })
    } else if s.import.list.is_none() {
        let members: Vec<_> = s
            .import_agents()
            .into_iter()
            .flat_map(|a| s.settings.members(a))
            .collect();
        let mut known: HashSet<String> = s.stage.threads.iter().flat_map(sessions).collect();
        let dir = dir.to_owned();
        Worker::start(notify, move || {
            known.extend(nimbeam_core::archived(&dir).0.iter().flat_map(sessions));
            ImportResult::List(conversations(&members, &known))
        })
    } else {
        return;
    };
    match started {
        Ok(worker) => *job = Some(worker),
        Err(_) => {
            s.import = ImportState::default();
            s.notice = t!("Could not read the conversations.").into()
        }
    }
}

fn sessions(t: &Thread) -> impl Iterator<Item = String> {
    t.sessions
        .iter()
        .chain(t.others.iter().map(|k| &k.session))
        .filter(|id| !id.is_empty())
        .cloned()
}

fn show_conversations(s: &mut State, mut list: Vec<Conversation>) {
    let folder = s.import_folder().to_owned();
    list.sort_by_key(|c| c.folder != folder);
    s.import.list = Some(list);
    match_conversations(&mut s.import)
}

fn add_conversation(s: &mut State, dir: &str, read: Result<(Thread, bool), String>, at: u64) {
    s.import.chosen = None;
    if s.skipped.folder {
        s.import.problem = t!("Could not read the conversation folder.").into();
        return;
    }
    let (mut t, shortened) = match read {
        Ok(read) => read,
        Err(problem) => {
            s.import.problem = problem;
            return;
        }
    };
    let mut id = at.min(s.now_ms).max(1);
    while s.stage.find(id).is_some()
        || s.skipped.files.contains(&format!("{id}.json"))
        || nimbeam_core::in_archive(dir, id)
    {
        id += 1
    }
    t.id = id;
    let own = s.settings.project(&t.folder).and_then(|p| p.mode);
    t.mode = own
        .unwrap_or(s.settings.prefs.mode)
        .allowed(s.stage.allow_bypass);
    s.stage.restore(t);
    s.stage.saves.push(id);
    s.update(Msg::Open(id));
    if shortened {
        s.notice = t!("The conversation is long. Only its latest part is shown.").into()
    }
}
