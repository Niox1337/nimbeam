//! What an app knows of the computer it controls, and what became of the actions it has sent.

use crate::{
    Action, Agent, Block, Card, Change, Changes, ClientEvent, Filled, Found, Kind, Mode, Named,
    Offer, Outcome, Query, Reply, Request, Row, Setup, Sheet, Update, VERSION, Waiting, random,
    to_hex,
};
use nimbeam_locale::{mark, t};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

/// How long the answers of a request stay locked after it has appeared or changed.
pub const LOCK: Duration = Duration::from_millis(500);
const NOTE: Duration = Duration::from_secs(5);
/// How long a connection may be away before the page says so.
pub const AWAY: Duration = Duration::from_secs(6);
/// The blocks that a thread opens with.
const ROWS: usize = 120;
/// How long the folders of the computer may take without a word about it.
const SLOW: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Line {
    #[default]
    Joining,
    Up,
    Down,
}

/// Why the phone has no computer any more.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Parted {
    Refused,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Going,
    /// The connection broke before the result came.
    Open,
    Done,
}

pub struct Sent {
    pub id: String,
    pub action: Action,
    pub way: Way,
    pub prompt: bool,
}

pub struct Note {
    pub text: String,
    pub good: bool,
    pub until: Duration,
}

/// Blocks that are drawn as one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    One(usize),
    Steps(usize, usize),
    Code(usize, usize),
    Table(usize, usize),
}

impl Piece {
    pub fn start(self) -> usize {
        match self {
            Self::One(at) | Self::Steps(at, _) | Self::Code(at, _) | Self::Table(at, _) => at,
        }
    }
}

#[derive(Default)]
pub struct Open {
    pub thread: u64,
    pub blocks: Vec<Block>,
    pub pieces: Vec<Piece>,
    /// How many blocks have come before the first one since the thread was opened.
    pub shift: usize,
    /// The pieces that the last update has put before the others.
    pub added: usize,
    pub more: bool,
    pub queue: Vec<Waiting>,
    pub ask: Option<Card>,
    pub leaving: Option<(Duration, Card)>,
    pub asked: Duration,
    pub form: Vec<Filled>,
    pub rows: usize,
    pub loaded: bool,
    pub earlier: bool,
    pub unfolded: HashSet<isize>,
    pub setup: Setup,
    pub context: Option<u8>,
    pub suggestion: String,
    pub changes: Option<Changes>,
    pub files: HashMap<String, Found>,
}

#[derive(Default)]
pub struct Draft {
    pub text: String,
    pub photos: Vec<Photo>,
}

pub struct Photo {
    pub file: String,
    pub bytes: Vec<u8>,
    pub preview: Option<cpui::Bitmap>,
}

#[derive(Default, Clone)]
pub struct Task {
    pub setup: Setup,
    pub copy: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Panel {
    Computers,
    Forget(String),
    Usage,
    Projects,
    Search,
    Menu,
    Rename,
    Stop(String),
    Queue(u64),
    Edit(u64),
    Step(u64),
    Remark(String),
    Discard(String, String, String),
    Commit(String),
    Project,
    Folders,
    Agent,
    /// The agents of the computer that are not in use.
    Spare,
    Model,
    Access,
    Workflow,
}

#[derive(Default)]
pub struct Session {
    pub computer: String,
    pub line: Line,
    /// When the connection was lost, while it is away.
    pub lost: Option<Duration>,
    pub mismatch: Option<&'static str>,
    pub addresses: Option<Vec<String>>,
    /// The texts of the language of the computer, once they were asked for.
    pub texts: Option<std::collections::BTreeMap<String, String>>,
    pub rows: Vec<Row>,
    pub leaving: Vec<(Duration, usize, Row)>,
    pub listed: bool,
    clock: (u64, Duration),
    pub open: Option<Open>,
    pub acts: Vec<Sent>,
    pub note: Option<Note>,
    pub drafts: HashMap<Option<u64>, Draft>,
    pub parted: Option<Parted>,
    pub out: Vec<Request>,
    pub offer: Offer,
    pub meters: Vec<crate::Meter>,
    pub has_projects: bool,
    pub projects: Option<Vec<crate::ProjectInfo>>,
    pub expanded_projects: HashSet<String>,
    pub project_edit: Option<Action>,
    pub project: String,
    pub new: bool,
    pub task: Task,
    pub choices: HashMap<String, Task>,
    /// The folder that new tasks use as soon as the computer offers it.
    wished: Option<String>,
    pub panel: Option<Panel>,
    pub input: String,
    /// The text that the panel has without an edit.
    start: String,
    pub editing: Setup,
    pub excluded: HashSet<String>,
    pub found: Option<Found>,
    /// Since when the panel shows that an answer is on its way.
    waits: Option<Duration>,
    queries: HashMap<String, Query>,
    pub pending: Option<String>,
    edits: HashMap<(Option<u64>, Panel), String>,
}

/// The panel under which a text is kept. A commit message outlives the mark of its changes.
fn kept(panel: Panel) -> Panel {
    match panel {
        Panel::Commit(_) => Panel::Commit(String::new()),
        other => other,
    }
}

impl Session {
    pub fn now_ms(&self, now: Duration) -> u64 {
        self.clock
            .0
            .saturating_add(now.saturating_sub(self.clock.1).as_millis() as u64)
    }
    pub fn row(&self, thread: u64) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == thread)
    }
    pub fn thread(&self) -> Option<u64> {
        self.open.as_ref().map(|o| o.thread)
    }
    /// What to say about a connection that is away, and how long that holds.
    pub fn away(&self, now: Duration) -> (&'static str, Option<Duration>) {
        let end = self.lost.unwrap_or_default() + AWAY;
        if self.line != Line::Down {
            (t!("Connecting…"), None)
        } else if now >= end {
            (t!("No connection"), None)
        } else {
            (t!("Connecting…"), Some(end - now))
        }
    }
    pub fn up(&self) -> bool {
        self.line == Line::Up && self.mismatch.is_none()
    }
    pub fn show(&mut self, thread: Option<u64>) {
        self.close();
        self.new = false;
        self.queries.retain(|_, q| *q == Query::Texts);
        self.leaving.clear();
        self.open = thread.map(|thread| Open {
            thread,
            rows: ROWS,
            ..Default::default()
        });
        self.watch();
        self.subscribe();
    }
    pub fn subscribe(&mut self) {
        if !self.up() {
            return;
        }
        let sheet = match &self.open {
            Some(o) => o.changes.as_ref().map(|_| Sheet::Changes(o.thread)),
            None if self.has_projects && self.panel == Some(Panel::Projects) => {
                Some(Sheet::Projects)
            }
            None => Some(Sheet::Usage),
        };
        self.queries.retain(|_, q| !matches!(q, Query::File { .. }));
        self.out.push(Request::Show { sheet })
    }
    pub fn show_earlier(&mut self) {
        if let Some(o) = &mut self.open
            && !o.earlier
        {
            o.rows = o.rows.max(o.blocks.len()).saturating_mul(3);
            o.earlier = true;
            self.watch()
        }
    }
    fn watch(&mut self) {
        if self.up() {
            self.out.push(Request::Watch {
                thread: self.thread(),
                rows: self.open.as_ref().map_or(0, |o| o.rows),
            })
        }
    }
    pub fn tell(&mut self, text: impl Into<String>, good: bool, now: Duration) {
        self.note = Some(Note {
            text: text.into(),
            good,
            until: now + NOTE,
        })
    }
    pub fn close(&mut self) {
        if self.panel == Some(Panel::Projects) {
            self.panel = None;
            self.projects = None;
            self.project_edit = None;
            self.expanded_projects.clear();
            self.wished = None;
            self.subscribe()
        }
        if let Some(panel) = self.panel.take()
            && matches!(
                panel,
                Panel::Edit(_) | Panel::Remark(_) | Panel::Commit(_) | Panel::Rename
            )
            && self.input != self.start
        {
            self.edits.insert(
                (self.thread(), kept(panel)),
                std::mem::take(&mut self.input),
            );
        }
        self.input.clear();
        self.found = None;
        self.pending = None;
        self.queries.retain(|_, q| stays(q));
    }
    pub fn present(&mut self, panel: Panel) {
        self.close();
        self.start = match &panel {
            Panel::Rename => self
                .thread()
                .and_then(|t| self.row(t))
                .map(|r| r.title.clone())
                .unwrap_or_default(),
            Panel::Edit(ticket) => self
                .open
                .as_ref()
                .and_then(|o| o.queue.iter().find(|w| w.ticket == *ticket))
                .map(|w| w.text.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        self.input = self
            .edits
            .remove(&(self.thread(), kept(panel.clone())))
            .unwrap_or_else(|| self.start.clone());
        match panel {
            Panel::Agent | Panel::Model | Panel::Access => {
                self.editing = self
                    .open
                    .as_ref()
                    .map_or(&self.task.setup, |o| &o.setup)
                    .clone()
            }
            Panel::Commit(_) => self.excluded.clear(),
            Panel::Step(step) => {
                if let Some(thread) = self.thread() {
                    self.query(Query::Step { thread, step })
                }
            }
            Panel::Folders => self.query(Query::Folders(String::new())),
            _ => {}
        }
        self.panel = Some(panel);
        if self.panel == Some(Panel::Projects) {
            self.subscribe()
        }
    }
    pub fn query(&mut self, query: Query) {
        if !self.up() {
            return;
        }
        if !stays(&query) {
            self.queries.retain(|_, q| stays(q));
            self.found = None;
            self.waits = None
        }
        let Ok(id) = random::<12>().map(|v| to_hex(&v)) else {
            return;
        };
        self.queries.insert(id.clone(), query.clone());
        self.out.push(Request::Query { id, query })
    }
    /// The folders that were asked for, or what to say in their place and how long that holds.
    pub fn folders(&mut self, now: Duration) -> Result<&crate::Folders, (&str, Option<Duration>)> {
        if !self.up() {
            return Err((t!("No connection"), None));
        }
        let end = *self.waits.get_or_insert(now) + SLOW;
        match &self.found {
            Some(Found::Folders(folders)) => Ok(folders),
            Some(Found::Nothing(reason)) => Err((reason, None)),
            _ if now < end => Err((t!("Loading…"), Some(end - now))),
            _ => Err((
                t!("No answer yet. The computer may ask for permission."),
                None,
            )),
        }
    }
    pub fn toggle_file(&mut self, path: String) {
        let Some(o) = &mut self.open else { return };
        let Some(changes) = &o.changes else { return };
        let query = Query::File {
            thread: o.thread,
            seen: changes.seen.clone(),
            path: path.clone(),
        };
        if o.files.remove(&path).is_some() || self.queries.values().any(|q| q == &query) {
            self.queries.retain(|_, q| q != &query)
        } else {
            self.query(query)
        }
    }
    pub fn loading_file(&self, path: &str) -> bool {
        self.queries
            .values()
            .any(|q| matches!(q,Query::File{path:p,..} if p==path))
    }
    pub fn answering(&self, ask: &str) -> Option<Way> {
        self.acts
            .iter()
            .find_map(|a| matches!(&a.action,Action::Answer{ask:id,..} if id==ask).then_some(a.way))
    }
    pub fn may_answer(&self, now: Duration) -> bool {
        let Some(o) = &self.open else { return false };
        self.up()
            && now >= o.asked + LOCK
            && o.ask
                .as_ref()
                .is_some_and(|c| self.answering(&c.ask).is_none())
    }
    pub fn answer(&mut self, reply: Reply, now: Duration) {
        if !self.may_answer(now) {
            return;
        }
        if let Some(o) = &self.open
            && let Some(c) = &o.ask
        {
            let reply = if matches!(reply, Reply::Send { .. }) {
                if !filled(c, &o.form) {
                    return;
                }
                Reply::Send {
                    items: o.form.clone(),
                }
            } else {
                reply
            };
            self.act(Action::Answer {
                ask: c.ask.clone(),
                seen: c.seen.clone(),
                reply,
            });
        }
    }
    pub fn sending(&self, thread: Option<u64>) -> bool {
        self.acts.iter().any(|a| match &a.action {
            Action::Send { thread: t, .. } => Some(*t) == thread,
            Action::Start { .. } => thread.is_none(),
            _ => false,
        })
    }
    pub fn send(&mut self) {
        let thread = self.thread();
        if !self.up() || self.sending(thread) {
            return;
        }
        let Some(d) = self.drafts.get_mut(&thread) else {
            return;
        };
        if d.text.trim().is_empty() && d.photos.is_empty() {
            return;
        }
        for p in &mut d.photos {
            let Ok(id) = random::<12>() else { return };
            p.file = format!("{}.jpg", to_hex(&id))
        }
        let files = d.photos.iter().map(|p| p.file.clone()).collect();
        let text = d.text.clone();
        let action = if let Some(thread) = thread {
            Action::Send {
                thread,
                text,
                files,
            }
        } else {
            if !self.new || self.task.setup.mode == Mode::Bypass {
                return;
            }
            Action::Start {
                text,
                files,
                setup: self.task.setup.clone(),
                copy: self.task.copy,
            }
        };
        for photo in &d.photos {
            let mut chunks = photo.bytes.chunks(96 * 1024).peekable();
            while let Some(bytes) = chunks.next() {
                self.out.push(Request::Upload {
                    file: photo.file.clone(),
                    data: base64(bytes),
                    last: chunks.peek().is_none(),
                })
            }
        }
        self.act(action);
    }
    pub fn act(&mut self, action: Action) -> Option<String> {
        if !self.up() || self.acts.iter().any(|a| a.action == action) {
            return None;
        }
        match &action {
            Action::Answer { ask, .. } if self.answering(ask).is_some() => return None,
            Action::Choose { setup, .. } | Action::Start { setup, .. }
                if setup.mode == Mode::Bypass =>
            {
                return None;
            }
            _ => {}
        }
        let id = to_hex(&random::<12>().ok()?);
        self.acts.push(Sent {
            id: id.clone(),
            action: action.clone(),
            way: Way::Going,
            prompt: self.panel.is_none(),
        });
        self.out.push(Request::Act {
            id: id.clone(),
            action,
        });
        Some(id)
    }

    pub fn hear(&mut self, event: ClientEvent, now: Duration) {
        match event {
            ClientEvent::Connected => {
                self.line = Line::Up;
                self.lost = None;
                let checks = self
                    .acts
                    .iter()
                    .filter(|a| a.way == Way::Open)
                    .map(|a| Request::Check { id: a.id.clone() });
                self.out.extend(checks);
                if self.open.is_some() {
                    self.watch()
                }
                self.subscribe();
                if self.panel == Some(Panel::Folders) {
                    self.query(Query::Folders(String::new()))
                }
            }
            ClientEvent::Lost => {
                self.line = Line::Down;
                self.has_projects = false;
                self.lost.get_or_insert(now);
                self.listed = false;
                self.leaving.clear();
                if !matches!(self.panel, Some(Panel::Computers | Panel::Forget(_))) {
                    self.close()
                }
                self.out.clear();
                self.queries.clear();
                if let Some(o) = &mut self.open {
                    o.earlier = false;
                    o.leaving = None
                }
                self.acts.retain(|a| a.way != Way::Done);
                for a in &mut self.acts {
                    a.way = Way::Open
                }
            }
            ClientEvent::Refused => self.parted = Some(Parted::Refused),
            ClientEvent::Update(update) => self.update(*update, now),
        }
    }

    fn update(&mut self, update: Update, now: Duration) {
        match update {
            Update::Welcome {
                computer,
                addresses,
                version,
                projects,
            } => {
                self.has_projects = projects;
                self.computer = computer;
                self.addresses = Some(addresses);
                let mismatch = self.mismatch.is_some();
                self.mismatch = match version.cmp(&VERSION) {
                    std::cmp::Ordering::Less => Some(mark!("Update Nimbeam on the computer")),
                    std::cmp::Ordering::Greater => Some(mark!("Update this app")),
                    _ => None,
                };
                if mismatch && self.up() {
                    self.watch();
                    self.subscribe();
                }
            }
            Update::Threads { now_ms, rows } => {
                self.clock = (now_ms, now);
                if self.open.is_none() && !self.new {
                    for (i, row) in self.rows.iter().enumerate() {
                        if let Some(c) = row.ask.as_ref()
                            && self.answering(&c.ask).is_some()
                            && !rows.iter().any(|r| r.id == row.id && r.ask.is_some())
                        {
                            self.leaving.push((now, i, row.clone()));
                        }
                    }
                }
                self.rows = rows;
                self.listed = true;
                self.retire()
            }
            Update::Offer(o) => {
                for p in o.projects.iter().filter(|p| p.pinned) {
                    let mut before = self.offer.projects.iter();
                    let Some(old) = before.find(|old| old.folder == p.folder) else {
                        continue;
                    };
                    let known = self.choices.get_mut(&p.folder);
                    let open = [&mut self.task.setup, &mut self.editing];
                    let open = open.into_iter().filter(|s| s.folder == p.folder);
                    for setup in known.map(|t| &mut t.setup).into_iter().chain(open) {
                        if old.setup.agent != p.setup.agent && setup.agent == old.setup.agent {
                            setup.agent.clone_from(&p.setup.agent);
                            setup.model.clone_from(&p.setup.model);
                            setup.effort.clone_from(&p.setup.effort)
                        }
                    }
                }
                self.offer = o;
                self.settle()
            }
            Update::Projects { projects } => {
                if self.panel == Some(Panel::Projects) {
                    self.projects = Some(projects)
                }
            }
            Update::Usage { meters } => self.meters = meters,
            Update::Changes(changes) => {
                if let Some(o) = &mut self.open
                    && o.thread == changes.thread
                    && let Some(old) = &mut o.changes
                {
                    if old.seen != changes.seen {
                        o.files.clear();
                        self.queries.retain(|_, q| !matches!(q, Query::File { .. }));
                    }
                    *old = changes
                }
            }
            Update::Found { id, found } => match self.queries.remove(&id) {
                Some(Query::File { thread, seen, path }) => {
                    if let Some(o) = &mut self.open
                        && o.thread == thread
                        && o.changes.as_ref().is_some_and(|c| c.seen == seen)
                    {
                        o.files.insert(path, found);
                    }
                }
                Some(Query::Texts) => {
                    if let Found::Texts(texts) = found {
                        self.texts = Some(texts)
                    }
                }
                Some(_) => self.found = Some(found),
                None => {}
            },
            Update::Page {
                thread,
                keep,
                blocks,
                more,
                queue,
                ask,
                setup,
                context,
                suggestion,
            } => {
                let Some(o) = self.open.as_mut().filter(|o| o.thread == thread) else {
                    return;
                };
                let old = o.blocks.len();
                o.blocks.truncate(keep);
                o.blocks.extend(blocks);
                let pieces = pieces(&o.blocks);
                if o.earlier && keep == 0 {
                    o.earlier = false;
                    o.shift += o.blocks.len().saturating_sub(old);
                    o.added += (pieces.len() + usize::from(more))
                        .saturating_sub(o.pieces.len() + usize::from(o.more))
                }
                o.pieces = pieces;
                o.more = more;
                o.queue = queue;
                o.setup = setup;
                o.context = context;
                o.suggestion = suggestion;
                o.loaded = true;
                let ask = ask.map(|c| *c);
                if ask.is_some() {
                    o.leaving = None
                }
                if ask != o.ask {
                    o.asked = now;
                    if !matches!((&ask,&o.ask),(Some(a),Some(b)) if a.ask==b.ask && a.form==b.form)
                    {
                        let items = ask.as_ref().map_or(&[][..], |c| &c.form);
                        let filled = |item: &crate::Item| Filled {
                            own: item.own.clone(),
                            ..Filled::default()
                        };
                        o.form = items.iter().map(filled).collect()
                    }
                }
                let gone = o
                    .ask
                    .take()
                    .filter(|c| ask.as_ref().is_none_or(|a| a.ask != c.ask));
                o.ask = ask;
                if let Some(gone) = gone {
                    if self.answering(&gone.ask).is_some() {
                        self.open.as_mut().unwrap().leaving = Some((now, gone));
                    } else if self.note.as_ref().is_none_or(|n| n.until <= now) {
                        self.tell(t!("Already answered or withdrawn"), false, now)
                    }
                }
                self.retire()
            }
            Update::Missing { thread } => {
                if self.thread() == Some(thread) {
                    self.show(None);
                    self.tell(t!("This thread is no longer there"), false, now)
                }
            }
            Update::Result { id, outcome } => self.result(&id, outcome, now),
            Update::Removed => self.parted = Some(Parted::Removed),
            Update::Pong => {}
        }
    }
    /// Opens the page for a new task in the project that was used last.
    pub fn start(&mut self) {
        let projects = &self.offer.projects;
        let project = projects
            .iter()
            .find(|p| p.name == self.project)
            .or_else(|| projects.iter().find(|p| p.folder == self.task.setup.folder))
            .or(projects.first());
        if let Some(folder) = project.map(|p| p.folder.clone()) {
            self.select(folder)
        }
        self.new = true
    }
    /// Moves the new task to the wished folder, or away from an agent that is gone.
    fn settle(&mut self) {
        let projects = &self.offer.projects;
        let wished = self
            .wished
            .take_if(|f| projects.iter().any(|p| p.folder == *f));
        let setup = &self.task.setup;
        if let Some(folder) = wished {
            self.select(folder);
            if self.panel == Some(Panel::Projects) {
                self.close();
                self.new = true
            }
        } else if setup.folder.is_empty() && self.new {
            self.start()
        } else if !self
            .offer
            .agents_in(&setup.folder)
            .any(|a| a.id == setup.agent)
        {
            self.select(setup.folder.clone())
        }
    }
    pub fn select(&mut self, folder: String) {
        let Offer {
            projects, agents, ..
        } = &self.offer;
        let Some(p) = projects.iter().find(|p| p.folder == folder) else {
            return;
        };
        let known = self.choices.get(&folder);
        let mut task = known
            .filter(|t| !t.setup.agent.is_empty())
            .cloned()
            .unwrap_or_else(|| Task {
                setup: p.setup.clone(),
                copy: known.is_some_and(|t| t.copy),
            });
        let setup = &mut task.setup;
        if !self.offer.agents_in(&folder).any(|a| a.id == setup.agent)
            && let Some(agent) = agents.iter().find(|a| a.id == p.setup.agent)
        {
            setup.agent.clone_from(&p.setup.agent);
            setup.model.clone_from(&p.setup.model);
            setup.effort.clone_from(&p.setup.effort);
            if !agent.modes.contains(&setup.mode)
                && let Some(mode) = agent.modes.iter().find(|m| **m != Mode::Bypass)
            {
                setup.mode = *mode
            }
        }
        task.copy &= p.copies;
        self.task = task
    }
    fn retire(&mut self) {
        let cards = self
            .rows
            .iter()
            .filter_map(|r| r.ask.as_deref())
            .chain(self.open.iter().filter_map(|o| o.ask.as_ref()));
        self.acts.retain(|a| {
            a.way != Way::Done
                || matches!(&a.action,Action::Answer{ask,..} if cards.clone().any(|c|c.ask==*ask))
        })
    }
    fn result(&mut self, id: &str, outcome: Outcome, now: Duration) {
        let Some(at) = self.acts.iter().position(|a| a.id == id) else {
            return;
        };
        let mut sent = self.acts.remove(at);
        let pending = self.pending.as_deref() == Some(id);
        if pending {
            self.pending = None
        }
        let problem = match outcome {
            Outcome::Done | Outcome::Opened(_) => None,
            Outcome::Gone => Some(
                match sent.action {
                    Action::Stop { .. } => t!("The run was already over"),
                    Action::Answer { .. } => t!("Already answered or withdrawn"),
                    _ => t!("No longer available"),
                }
                .to_owned(),
            ),
            Outcome::Changed => Some(t!("This has changed. Check it again").into()),
            Outcome::Refused(ref why) => Some(why.clone()),
            Outcome::Unknown => Some(t!("No record of this action. Check the thread first").into()),
        };
        if let Some(text) = problem {
            return self.tell(text, false, now);
        }
        if let Action::Project { folder, change } = &sent.action {
            if let crate::ProjectChange::Tick(row) = change
                && let Some(p) = self
                    .projects
                    .iter_mut()
                    .flatten()
                    .find(|p| p.folder == *folder)
                && let Some(r) = p.roadmap.iter_mut().find(|r| r.text == row.text)
            {
                r.done = !row.done;
            }
            if pending {
                self.project_edit = None;
                if *change == crate::ProjectChange::Select {
                    self.wished = Some(folder.clone());
                    self.settle()
                }
            }
            return;
        }
        if pending {
            self.panel = None;
            self.input.clear()
        }
        let here = match &sent.action {
            Action::Start { .. } => self.new,
            Action::Fork { thread } => self.thread() == Some(*thread),
            _ => false,
        };
        match &sent.action {
            Action::Answer { .. } => {
                sent.way = Way::Done;
                self.acts.push(sent);
                self.retire();
                self.tell(t!("Received"), true, now)
            }
            Action::Stop { .. } => self.tell(t!("Stopped"), true, now),
            Action::Send { text, files, .. } | Action::Start { text, files, .. } if sent.prompt => {
                let thread = match sent.action {
                    Action::Send { thread, .. } => Some(thread),
                    _ => None,
                };
                if let Some(d) = self.drafts.get_mut(&thread) {
                    if d.text == *text {
                        d.text.clear()
                    }
                    d.photos.retain(|p| !files.contains(&p.file))
                }
            }
            Action::Commit {
                thread,
                message: text,
                ..
            }
            | Action::Rename {
                thread,
                title: text,
            }
            | Action::Queue {
                thread,
                change: Change::Text(text),
                ..
            } => {
                let panel = match &sent.action {
                    Action::Rename { .. } => Panel::Rename,
                    Action::Queue { ticket, .. } => Panel::Edit(*ticket),
                    _ => Panel::Commit(String::new()),
                };
                let key = (Some(*thread), panel);
                self.edits.retain(|k, edit| *k != key || edit != text)
            }
            Action::Archive { thread } if self.thread() == Some(*thread) => self.show(None),
            Action::Open { folder } => {
                self.wished = Some(folder.clone());
                self.settle()
            }
            _ => {}
        }
        if here && let Outcome::Opened(thread) = outcome {
            self.show(Some(thread))
        }
    }
}

/// The efforts that fit the model of a setup.
pub fn levels<'a>(agent: &'a Agent, setup: &Setup) -> &'a [Named] {
    agent
        .models
        .iter()
        .find(|m| m.id == setup.model && !m.efforts.is_empty())
        .map_or(&agent.efforts, |m| &m.efforts)
}

/// Whether a question goes on when the page changes.
fn stays(query: &Query) -> bool {
    matches!(query, Query::File { .. } | Query::Texts)
}

/// The logo and the name of what a setup runs with.
pub fn model<'a>(offer: &'a Offer, setup: &Setup, effort: bool) -> (&'a str, String) {
    let Some(a) = offer.agents.iter().find(|a| a.id == setup.agent) else {
        return ("", setup.agent.clone());
    };
    let mut label = a
        .models
        .iter()
        .find(|m| m.id == setup.model)
        .map_or(&a.name, |m| &m.name)
        .clone();
    if effort && let Some(e) = levels(a, setup).iter().find(|e| e.id == setup.effort) {
        label.push_str(" · ");
        label.push_str(&e.name)
    }
    (&a.logo, label)
}

pub fn plain(spans: &[crate::Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

pub fn plain_block(block: &Block) -> String {
    let cells: Vec<_> = block.cells.iter().map(|c| plain(c)).collect();
    cells.join(" ")
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let byte = |i: usize| u32::from(three.get(i).copied().unwrap_or_default());
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            if i <= three.len() {
                text.push(DIGITS[(bits >> (18 - 6 * i) & 63) as usize].into())
            } else {
                text.push('=')
            }
        }
    }
    text
}
/// Whether every question of a form has an answer that fits.
pub fn filled(card: &Card, form: &[Filled]) -> bool {
    let fits = |(item, filled): (&crate::Item, &Filled)| {
        let own = filled.own.trim();
        let number = match item.kind.as_str() {
            "integer" => own.is_empty() || own.parse::<i64>().is_ok(),
            "number" => own.is_empty() || own.parse::<f64>().is_ok_and(f64::is_finite),
            _ => true,
        };
        number && (item.optional || !own.is_empty() || !filled.selected.is_empty())
    };
    card.form.len() == form.len() && card.form.iter().zip(form).all(fits)
}

pub fn pieces(blocks: &[Block]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        let next = match (&block.kind, out.last_mut()) {
            (Kind::Step { .. }, Some(Piece::Steps(_, end))) => {
                *end = i + 1;
                continue;
            }
            (Kind::Code { first: false } | Kind::Diff { .. }, Some(Piece::Code(_, end)))
            | (Kind::Table { head: false }, Some(Piece::Table(_, end))) => {
                *end = i + 1;
                continue;
            }
            (Kind::Step { .. }, _) => Piece::Steps(i, i + 1),
            (Kind::Code { .. } | Kind::Diff { .. }, _) => Piece::Code(i, i + 1),
            (Kind::Table { .. }, _) => Piece::Table(i, i + 1),
            _ => Piece::One(i),
        };
        out.push(next)
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Choice;

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn page(card: Option<(&str, &str)>) -> ClientEvent {
        let ask = card.map(|(ask, seen)| {
            Box::new(Card {
                ask: ask.into(),
                seen: seen.into(),
                choices: vec![Choice {
                    name: "Allow".into(),
                    reply: Reply::Allow,
                    main: true,
                }],
                ..Card::default()
            })
        });
        ClientEvent::Update(Box::new(Update::Page {
            thread: 7,
            keep: 0,
            blocks: vec![],
            more: false,
            queue: vec![],
            ask,
            setup: Setup::default(),
            context: None,
            suggestion: String::new(),
        }))
    }

    fn result(id: &str, outcome: Outcome) -> ClientEvent {
        let id = id.into();
        ClientEvent::Update(Box::new(Update::Result { id, outcome }))
    }

    #[test]
    fn an_answer_is_sent_once_and_only_for_what_was_read() {
        let mut s = Session::default();
        s.hear(ClientEvent::Connected, at(0));
        s.show(Some(7));
        s.hear(page(Some(("a", "1"))), at(1000));
        s.out.clear();
        s.answer(Reply::Allow, at(1400));
        assert!(s.out.is_empty(), "the buttons are locked at first");
        s.hear(page(Some(("a", "2"))), at(1450));
        s.answer(Reply::Allow, at(1600));
        assert!(s.out.is_empty(), "a change locks them again");
        s.answer(Reply::Allow, at(2000));
        s.answer(Reply::Allow, at(2001));
        let [Request::Act { id, action }] = &s.out[..] else {
            panic!("one action")
        };
        assert!(matches!(action, Action::Answer { ask, seen, .. } if ask == "a" && seen == "2"));
        let id = id.clone();

        // The connection breaks before the result. The phone asks and does not send again.
        s.out.clear();
        s.hear(ClientEvent::Lost, at(3000));
        s.hear(ClientEvent::Connected, at(4000));
        let acts = |s: &Session| s.out.iter().any(|r| matches!(r, Request::Act { .. }));
        assert!(!acts(&s) && s.out.contains(&Request::Check { id: id.clone() }));
        assert!(!s.may_answer(at(5000)));
        s.hear(page(Some(("a", "2"))), at(4100));
        s.hear(result(&id, Outcome::Unknown), at(5000));
        assert!(s.may_answer(at(5000)) && !acts(&s));
        assert!(s.note.as_ref().is_some_and(|note| !note.good));

        // The result can come before or after the page without the request.
        s.out.clear();
        s.answer(Reply::Allow, at(5001));
        let id = s.acts[0].id.clone();
        s.hear(result(&id, Outcome::Done), at(5100));
        assert!(!s.may_answer(at(9000)));
        s.hear(page(None), at(5200));
        assert!(s.acts.is_empty() && s.note.as_ref().is_some_and(|note| note.good));
    }

    #[test]
    fn a_task_keeps_its_access_and_copy_when_its_agent_goes() {
        let agent = |id: &str| Agent {
            id: id.into(),
            modes: vec![Mode::ReadOnly, Mode::Ask, Mode::Auto],
            ..Agent::default()
        };
        let offer = |id: &str| {
            let setup = Setup {
                folder: "/app".into(),
                agent: id.into(),
                mode: Mode::Auto,
                ..Setup::default()
            };
            Offer {
                projects: vec![crate::Project {
                    folder: "/app".into(),
                    copies: true,
                    setup,
                    ..Default::default()
                }],
                agents: vec![agent(id)],
                ..Offer::default()
            }
        };
        let mut s = Session::default();
        let hear = |s: &mut Session, id: &str| {
            s.hear(
                ClientEvent::Update(Box::new(Update::Offer(offer(id)))),
                at(0),
            )
        };
        hear(&mut s, "a");
        s.start();
        s.task.setup.mode = Mode::ReadOnly;
        s.task.copy = true;
        s.choices.insert("/app".into(), s.task.clone());
        hear(&mut s, "b");
        assert_eq!(
            (&*s.task.setup.agent, s.task.setup.mode),
            ("b", Mode::ReadOnly)
        );
        assert!(s.task.copy);
    }

    #[test]
    fn a_title_left_alone_does_not_come_back_over_a_newer_one() {
        let mut s = Session::default();
        s.show(Some(7));
        let title = |s: &mut Session, title: &str| {
            s.rows = vec![Row {
                id: 7,
                title: title.into(),
                ..Row::default()
            }]
        };
        title(&mut s, "Old");
        s.present(Panel::Rename);
        s.close();
        title(&mut s, "New");
        s.present(Panel::Rename);
        assert_eq!(s.input, "New");
        s.input = "Typed".into();
        s.present(Panel::Rename);
        s.close();
        s.present(Panel::Rename);
        assert_eq!(s.input, "Typed");

        // The panel closes with the connection, before the result of the new title.
        s.hear(ClientEvent::Connected, at(0));
        s.act(Action::Rename {
            thread: 7,
            title: "Typed".into(),
        });
        let id = s.acts[0].id.clone();
        s.hear(ClientEvent::Lost, at(1));
        s.hear(result(&id, Outcome::Done), at(2));
        s.present(Panel::Rename);
        assert_eq!(s.input, "New");
    }

    #[test]
    fn uploads_precede_start_and_a_lost_result_does_not_repeat_it() {
        let mut s = Session {
            new: true,
            ..Default::default()
        };
        s.hear(ClientEvent::Connected, at(0));
        let draft = s.drafts.entry(None).or_default();
        draft.text = "Read this".into();
        draft.photos.push(Photo {
            file: String::new(),
            bytes: vec![0xff; 96 * 1024 + 1],
            preview: None,
        });
        s.out.clear();
        s.send();
        let [
            Request::Upload {
                file: one,
                data: first,
                last: false,
            },
            Request::Upload {
                file: two,
                data: last,
                last: true,
            },
            Request::Act {
                id,
                action: Action::Start { files, .. },
            },
        ] = &s.out[..]
        else {
            panic!("Upload order")
        };
        assert_eq!(first.len(), 128 * 1024);
        assert_eq!(last, "/w==");
        assert!(one == two && files == std::slice::from_ref(one));
        let id = id.clone();
        s.hear(ClientEvent::Lost, at(1));
        s.hear(ClientEvent::Connected, at(2));
        assert!(s.out.contains(&Request::Check { id: id.clone() }));
        assert!(
            !s.out
                .iter()
                .any(|q| matches!(q, Request::Upload { .. } | Request::Act { .. }))
        );
        s.hear(result(&id, Outcome::Unknown), at(3));
        assert_eq!(s.drafts[&None].text, "Read this");
        assert_eq!(s.drafts[&None].photos.len(), 1);
        s.new = true;
        s.send();
        let id = s.acts[0].id.clone();
        s.drafts.get_mut(&None).unwrap().text = "Next task".into();
        s.hear(result(&id, Outcome::Opened(5)), at(4));
        assert_eq!(s.thread(), Some(5));
        assert_eq!(s.drafts[&None].text, "Next task");
        assert!(s.drafts[&None].photos.is_empty())
    }
}
