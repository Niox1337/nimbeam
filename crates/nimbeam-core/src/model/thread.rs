use crate::*;
use std::collections::{BTreeMap, HashMap};

#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum EntryKind {
    #[default]
    Prompt,
    Reply,
    Step,
    Fault,
    Score,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// One item of a thread's timeline. `rev` changes with every edit and keys the draw cache.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Entry<T = String> {
    pub kind: EntryKind,
    pub agent: Agent,
    pub text: T,
    /// What the command of a step does, in the words of the agent.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// The account a prompt went to.
    #[serde(default, skip_serializing_if = "is_default")]
    pub account: u64,
    /// The thread whose agent wrote a prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub rev: u64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub checkpoint: u64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub parent: Option<usize>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub child: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub failed: bool,
    /// The documents of the turn this entry ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<Output>,
}

/// Where an Orchestra thread stands. A solo thread stays `Idle`.
#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum Phase {
    #[default]
    Idle,
    Planning,
    Playing,
    Finale,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Thread<E = Vec<Entry>> {
    pub id: u64,
    pub title: String,
    pub folder: String,
    pub conductor: Agent,
    #[serde(default)]
    pub account: u64,
    pub orchestra: bool,
    #[serde(default, alias = "edits")]
    pub mode: Mode,
    /// The model and effort of the conductor. An empty one leaves the choice to the agent.
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub inbox: Inbox,
    #[serde(default)]
    pub contexts: Vec<Context>,
    /// What further accounts know of this thread.
    #[serde(default)]
    pub others: Vec<Known>,
    /// The session id of each agent, by `Agent.index`. Read it with `Thread.session`.
    pub sessions: Vec<String>,
    /// How many entries each agent already knows, by `Agent.index`.
    pub seen: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<Fork>,
    /// The thread this conversation was forked from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<u64>,
    #[serde(default)]
    pub phase: Phase,
    #[serde(default)]
    pub run: Option<RunMark>,
    /// Position of the fault that ended the last failed solo run.
    #[serde(default)]
    pub failed_at: Option<usize>,
    pub entries: E,
    /// The store clears the summary and source filename before encoding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<EntrySummary>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) source: String,
    #[serde(skip)]
    pub(crate) history_stamp: HistoryStamp,
    pub score: Vec<Part>,
    /// How the models of the score were chosen.
    #[serde(default, skip_serializing_if = "Policy::is_default")]
    pub policy: Policy,
    /// The workflow the score comes from. A score of the conductor has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub workflow: String,
    #[serde(default, skip_serializing_if = "Lanes::is_empty")]
    pub lanes: Lanes,
    #[serde(default)]
    pub plan: Vec<PlanStep>,
    #[serde(default)]
    pub queue: Vec<Queued>,
    #[serde(default)]
    pub next_ticket: u64,
    #[serde(default)]
    pub cues: Vec<Cue>,
    #[serde(default)]
    pub last_checkpoint: u64,
    #[serde(default)]
    pub accepted: Vec<String>,
    #[serde(default)]
    pub worktree: Option<Worktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<PullWatch>,
    /// A mark of the instructions each session has received, by session id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub told: BTreeMap<String, String>,
    /// How the commands of the project have ended, each with its last run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<CommandResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct EntrySummary {
    pub count: u64,
    #[serde(default)]
    pub fault: Option<Agent>,
    #[serde(default)]
    pub prompts: HashMap<String, u64>,
}

/// The session of a further account, and how many entries it already knows.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Known {
    pub account: u64,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub seen: u64,
}

/// The choices a thread is started or continued with.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Setup {
    pub conductor: Agent,
    pub account: u64,
    pub orchestra: bool,
    /// The name of the workflow that runs the next prompt.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub workflow: String,
    #[serde(alias = "edits")]
    pub mode: Mode,
    pub folder: String,
    /// The model and effort of the conductor. An empty one leaves the choice to the agent.
    pub model: String,
    pub effort: String,
}

pub(crate) const HISTORY_BYTES: usize = 60000;

impl Setup {
    pub fn lead(&self) -> Member {
        Member {
            agent: self.conductor,
            account: self.account,
        }
    }

    pub fn choose(&mut self, m: Member) {
        self.conductor = m.agent;
        self.account = m.account;
    }
}

impl Thread {
    pub fn new(id: u64, title: impl Into<String>, setup: Setup) -> Self {
        Self {
            id,
            title: title.into(),
            folder: setup.folder,
            conductor: setup.conductor,
            account: setup.account,
            orchestra: setup.orchestra,
            mode: setup.mode,
            model: setup.model,
            effort: setup.effort,
            ..Default::default()
        }
    }

    pub fn setup(&self) -> Setup {
        Setup {
            conductor: self.conductor,
            account: self.account,
            orchestra: self.orchestra,
            workflow: String::new(),
            mode: self.mode,
            folder: self.folder.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
    }

    pub fn lead(&self) -> Member {
        Member {
            agent: self.conductor,
            account: self.account,
        }
    }

    fn place(&mut self, account: u64) -> usize {
        if let Some(i) = self.others.iter().position(|k| k.account == account) {
            return i;
        }
        self.others.push(Known {
            account,
            ..Default::default()
        });
        self.others.len() - 1
    }

    pub fn session(&self, agent: Agent, account: u64) -> &str {
        let account = agent.place(account);
        if account == 0 {
            self.sessions.get(agent.index()).map(String::as_str)
        } else {
            self.others
                .iter()
                .find(|k| k.account == account)
                .map(|k| k.session.as_str())
        }
        .unwrap_or_default()
    }

    pub(crate) fn known(&self, agent: Agent, account: u64) -> u64 {
        let account = agent.place(account);
        if account == 0 {
            self.seen.get(agent.index()).copied()
        } else {
            self.others
                .iter()
                .find(|k| k.account == account)
                .map(|k| k.seen)
        }
        .unwrap_or_default()
    }

    /// Keeps the session of the agent. A new one has seen nothing yet.
    pub fn remember(&mut self, agent: Agent, session: impl Into<String>, account: u64) {
        let session = session.into();
        let account = agent.place(account);
        if account != 0 {
            let i = self.place(account);
            let known = &mut self.others[i];
            if known.session != session {
                known.session = session;
                known.seen = 0;
            }
            return;
        }
        let i = agent.index();
        if self.sessions.len() <= i {
            self.sessions.resize_with(i + 1, String::new);
        }
        if self.sessions[i] != session {
            self.sessions[i] = session;
            if let Some(seen) = self.seen.get_mut(i) {
                *seen = 0
            }
        }
    }

    pub fn mark_seen(&mut self, agent: Agent, account: u64) {
        let account = agent.place(account);
        let n = self.entries.len() as u64;
        if account != 0 {
            let i = self.place(account);
            self.others[i].seen = n;
            return;
        }
        let i = agent.index();
        if self.seen.len() <= i {
            self.seen.resize(i + 1, 0);
        }
        self.seen[i] = n;
    }

    pub fn push(&mut self, kind: EntryKind, agent: Agent, text: impl Into<String>) {
        self.entries.push(Entry {
            kind,
            agent,
            text: text.into(),
            ..Default::default()
        });
    }

    fn open_reply(&mut self) -> Option<&mut Entry> {
        let own = |e: &&mut Entry| e.parent.is_none() && !e.child && e.kind != EntryKind::Prompt;
        let entry = self.entries.iter_mut().rfind(own).filter(|e| e.open)?;
        entry.rev = entry.rev.wrapping_add(1);
        Some(entry)
    }

    pub fn stream(&mut self, agent: Agent, text: &str) {
        if let Some(e) = self.open_reply() {
            e.text.push_str(text);
        } else {
            self.entries.push(Entry {
                kind: EntryKind::Reply,
                agent,
                text: text.into(),
                open: true,
                ..Default::default()
            });
        }
    }

    pub fn settle(&mut self, agent: Agent, text: impl Into<String>) {
        if let Some(e) = self.open_reply() {
            e.text = text.into();
            e.open = false;
        } else {
            self.push(EntryKind::Reply, agent, text);
        }
    }

    pub fn close_reply(&mut self) {
        if let Some(e) = self.open_reply() {
            e.open = false;
        }
    }

    /// The conversation missing from the agent's session, in timeline order.
    pub fn catch_up(&self, agent: Agent, fresh: bool, account: u64, current: &str) -> String {
        let seen = if fresh || self.session(agent, account).is_empty() {
            0
        } else {
            self.known(agent, account)
        };
        self.recap(seen, current)
    }

    /// The conversation after the first `seen` entries, followed by the current request.
    pub(crate) fn recap(&self, seen: u64, current: &str) -> String {
        history(&self.entries, seen, current)
    }

    /// The prompt the last score answers, after the conversation before it from entry `seen` on.
    pub(crate) fn score_request(&self, seen: u64) -> String {
        let score = self
            .entries
            .iter()
            .rposition(|e| e.kind == EntryKind::Score);
        let before = &self.entries[..score.unwrap_or_default()];
        match before.split_last() {
            Some((prompt, before)) => history(before, seen, &prompt.text),
            None => String::new(),
        }
    }

    /// The latest prompts, replies and faults as text of at most about `room` bytes.
    pub fn excerpt(&self, room: usize) -> String {
        let mut parts = vec![];
        let mut left = room;
        for e in self.entries.iter().rev() {
            if !matches!(
                e.kind,
                EntryKind::Prompt | EntryKind::Reply | EntryKind::Fault
            ) {
                continue;
            }
            let end = e.text.floor_char_boundary(left);
            parts.push(format!("{}{}", e.heading(), &e.text[..end]));
            left -= end;
            if end < e.text.len() || left == 0 {
                parts.push("Earlier text is left out.".into());
                break;
            }
        }
        parts.reverse();
        parts.concat().trim().into()
    }

    pub fn entry_count(&self) -> u64 {
        self.away
            .as_ref()
            .map_or(self.entries.len() as u64, |s| s.count)
    }

    pub fn last_fault(&self) -> Option<Agent> {
        if let Some(summary) = &self.away {
            return summary.fault;
        }
        self.entries
            .last()
            .filter(|e| e.kind == EntryKind::Fault)
            .map(|e| e.agent)
    }

    pub fn drop_entries(&mut self) {
        if self.away.is_some() {
            return;
        }
        let mut summary = EntrySummary::default();
        for e in std::mem::take(&mut self.entries) {
            summary.record(&e);
        }
        self.away = Some(summary);
        self.history_stamp = HistoryStamp::default();
    }
}

impl<E> Thread<E> {
    pub fn home(&self) -> &str {
        self.worktree.as_ref().map_or(&self.folder, |w| &w.origin)
    }
}

impl Entry {
    /// The text of a reply as the user reads it.
    pub fn reply(&self) -> &str {
        if self.text == SCORE_READY {
            nimbeam_locale::tr(SCORE_READY)
        } else {
            &self.text
        }
    }

    fn heading(&self) -> String {
        match self.kind {
            EntryKind::Prompt => "\n\nUser:\n".into(),
            EntryKind::Reply => format!("\n\n{}:\n", self.agent.label()),
            EntryKind::Step => format!("\n{} step: ", self.agent.label()),
            EntryKind::Fault => format!("\n\n{} fault:\n", self.agent.label()),
            EntryKind::Score => String::new(),
        }
    }

    fn size(&self) -> usize {
        self.heading().len() + self.text.len()
    }
}

impl EntrySummary {
    pub(crate) fn record<T>(&mut self, e: &Entry<T>) {
        self.count += 1;
        self.fault = (e.kind == EntryKind::Fault).then_some(e.agent);
        if e.kind == EntryKind::Prompt {
            let member = format!("{}:{}", e.agent.index(), e.agent.place(e.account));
            *self.prompts.entry(member).or_default() += 1;
        }
    }
}

pub fn prompts_to(threads: &[Thread], m: Member) -> u64 {
    let member = format!("{}:{}", m.agent.index(), m.agent.place(m.account));
    threads
        .iter()
        .map(|t| {
            if let Some(summary) = &t.away {
                summary.prompts.get(&member).copied().unwrap_or_default()
            } else {
                t.entries
                    .iter()
                    .filter(|e| {
                        e.kind == EntryKind::Prompt && e.agent == m.agent && e.account == m.account
                    })
                    .count() as u64
            }
        })
        .fold(0, u64::saturating_add)
}

/// Entries after the first `seen` ones as text, followed by the current request.
fn history(entries: &[Entry], seen: u64, current: &str) -> String {
    let n = entries.len();
    if seen >= n as u64 {
        return current.into();
    }
    let seen = seen as usize;
    const HEAD: &str = "Earlier in this conversation:";
    const TAIL: &str = "\n\nCurrent request:\n";
    let mut room =
        HISTORY_BYTES - HEAD.len() - TAIL.len() - format!("\nEarlier entries left out: {n}.").len();
    let mut first_prompt = n;
    let mut latest = n;
    for (i, e) in entries.iter().enumerate().skip(seen) {
        if e.kind == EntryKind::Prompt {
            first_prompt = first_prompt.min(i);
            latest = i;
        }
    }
    let first_size = entries.get(first_prompt).map_or(0, Entry::size);
    let last_size = if latest == first_prompt {
        0
    } else {
        entries[latest].size()
    };
    let clip = first_size + last_size > room;
    let reserved = if clip {
        room / 2
    } else {
        first_size + last_size
    };
    let mut first = n;
    for i in (seen..n).rev() {
        if clip && i == latest {
            break;
        }
        let e = &entries[i];
        if i != first_prompt && i != latest && e.kind != EntryKind::Score {
            let size = e.size();
            if size + reserved > room {
                break;
            }
            room -= size;
        }
        first = i;
    }
    let first_room = first_size.min(room - last_size.min(room / 2));
    let mut omitted = first - seen;
    if first_prompt < first {
        omitted -= 1;
    }
    if latest != first_prompt && latest < first {
        omitted -= 1;
    }
    let mut out = HEAD.to_owned();
    if omitted > 0 {
        out.push_str(&format!("\nEarlier entries left out: {omitted}."));
    }
    for (i, e) in entries.iter().enumerate().skip(seen) {
        if (i < first && i != first_prompt && i != latest) || e.kind == EntryKind::Score {
            continue;
        }
        let heading = e.heading();
        out.push_str(&heading);
        if i == first_prompt || i == latest {
            let space = if i == first_prompt {
                first_room
            } else {
                room - first_room
            }
            .saturating_sub(heading.len());
            let len = e.text.len();
            if len > space {
                let end = e.text.floor_char_boundary(
                    space.saturating_sub(format!("… [{len} bytes left out]").len()),
                );
                out.push_str(&e.text[..end]);
                out.push_str(&format!("… [{} bytes left out]", len - end));
                continue;
            }
        }
        if e.kind == EntryKind::Step {
            out.push_str(&e.text.replace(['\n', '\r'], " "));
        } else {
            out.push_str(&e.text);
        }
    }
    if out == HEAD {
        return current.into();
    }
    if current.starts_with('/') {
        return format!("{current}\n\n{out}");
    }
    out.push_str(TAIL);
    out.push_str(current);
    out
}
