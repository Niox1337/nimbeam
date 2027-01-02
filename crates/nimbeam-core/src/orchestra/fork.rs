use crate::*;
use nimbeam_locale::t;
use std::io;

/// The session a fork continues from, until its agent reports one of its own.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fork {
    /// The thread that owns the session.
    pub thread: u64,
    pub agent: Agent,
    pub account: u64,
    pub session: String,
    /// How many entries the session knew when the fork was made.
    pub seen: u64,
}

impl Thread {
    /// A new thread with the entries before `end`, without anything that runs, waits or is stored for this one.
    pub fn branch(&self, id: u64, title: String, setup: Setup, end: usize) -> Thread {
        let mut next = Thread::new(id, title, setup);
        next.worktree.clone_from(&self.worktree);
        next.told.clone_from(&self.told);
        next.entries = self.entries.iter().take(end).cloned().collect();
        for e in &mut next.entries {
            e.checkpoint = 0;
            e.open = false
        }
        if next.entries.iter().any(|e| e.kind == EntryKind::Score) {
            next.score.clone_from(&self.score);
            next.workflow.clone_from(&self.workflow);
            for part in &mut next.score {
                part.placed = false;
                part.session.clear();
                if part.status == PartStatus::Playing {
                    part.status = PartStatus::Stopped
                }
            }
        }
        next
    }

    fn cut(&mut self, end: usize, keep_last: bool) {
        let last = self.entries.pop().filter(|_| keep_last);
        self.entries.truncate(end);
        self.entries.extend(last);
        self.sessions.clear();
        self.seen.clear();
        self.others.clear();
        for c in &mut self.contexts {
            c.used = 0;
            c.categories.clear()
        }
        self.plan.clear();
        self.inbox.asks = false;
        for part in &mut self.score {
            part.session.clear()
        }
        for skip in self.cues.iter_mut().filter_map(|c| c.skip.as_mut()) {
            if skip.entry.is_some_and(|entry| entry >= end) {
                *skip = Skip::default()
            }
        }
        self.fork = None;
        self.failed_at = None;
        self.run = None;
        self.phase = Phase::Idle;
        self.last_checkpoint = self
            .entries
            .iter()
            .rfind(|e| e.kind == EntryKind::Prompt && e.checkpoint != 0)
            .map_or(0, |e| e.checkpoint);
        if !self.entries.iter().any(|e| e.kind == EntryKind::Score) {
            self.score.clear();
            self.lanes = Lanes::default()
        }
    }
}

impl Stage {
    /// Copies a thread up to `end`, or all of it. A running thread is copied up to its last finished reply.
    pub fn fork(&self, i: usize, end: Option<usize>, id: u64, mode: Mode) -> Option<Thread> {
        let t = self.threads.get(i).filter(|t| t.away.is_none())?;
        let busy = self.busy(t.id);
        let all = t.entries.len();
        let mut end = end.unwrap_or_else(|| {
            if busy {
                let done = |e: &Entry| e.kind == EntryKind::Reply && !e.open;
                t.entries.iter().rposition(done).map_or(0, |e| e + 1)
            } else {
                all
            }
        });
        let rest = t.entries.get(end..)?;
        let whole = !busy
            && rest
                .iter()
                .all(|e| matches!(e.kind, EntryKind::Step | EntryKind::Fault));
        if whole {
            end = all
        }
        let mut next = t.branch(id, self.fork_title(&t.title), t.setup(), end);
        next.mode = mode.allowed(self.allow_bypass);
        for part in &mut next.score {
            if part.mode == Some(Mode::Bypass) {
                part.mode = None
            }
        }
        next.origin = Some(t.id);
        if whole {
            let session = t.session(t.conductor, t.account);
            next.fork = if session.is_empty() {
                t.fork.clone()
            } else if matches!(t.conductor, Agent::Claude | Agent::Codex) {
                Some(Fork {
                    thread: t.id,
                    agent: t.conductor,
                    account: t.account,
                    session: session.into(),
                    seen: t.known(t.conductor, t.account),
                })
            } else {
                None
            }
        }
        Some(next)
    }

    fn fork_title(&self, title: &str) -> String {
        let base = title
            .strip_prefix("Fork ")
            .and_then(|rest| rest.split_once("of "))
            .filter(|(n, _)| n.trim().chars().all(|c| c.is_ascii_digit()))
            .map_or(title, |(_, base)| base);
        let mut name = format!("Fork of {base}");
        let mut n = 2;
        while self.threads.iter().any(|t| t.title == name) {
            name = format!("Fork {n} of {base}");
            n += 1
        }
        name
    }

    /// The session to fork, as long as the thread that owns it has not gone on.
    pub(super) fn origin<'a>(&self, t: &'a Thread) -> Option<&'a Fork> {
        let f = t.fork.as_ref()?;
        let owner = &self.threads[self.find(f.thread)?];
        (f.agent == t.conductor
            && f.account == t.account
            && !self.busy(owner.id)
            && owner.session(f.agent, f.account) == f.session
            && owner.known(f.agent, f.account) == f.seen)
            .then_some(f)
    }

    /// Removes a prompt and everything after it once the whole conversation is in the archive under `copy`.
    /// `restored` keeps the last entry, which can undo the restored files.
    pub fn rewind(
        &mut self,
        dir: &str,
        i: usize,
        end: usize,
        restored: bool,
        copy: u64,
        time: &str,
    ) -> io::Result<()> {
        let t = self
            .threads
            .get(i)
            .filter(|t| {
                !self.busy(t.id)
                    && t.away.is_none()
                    && t.entries
                        .get(end)
                        .is_some_and(|e| e.kind == EntryKind::Prompt)
            })
            .ok_or(io::ErrorKind::InvalidInput)?;
        let prompt = headline(&t.entries[end].text, 48);
        let title = t!("Before rewind {time} · {prompt}", time, prompt);
        let mut full = t.branch(copy, title, t.setup(), t.entries.len());
        full.sessions.clone_from(&t.sessions);
        full.seen.clone_from(&t.seen);
        full.others.clone_from(&t.others);
        full.contexts.clone_from(&t.contexts);
        full.fork.clone_from(&t.fork);
        for (part, own) in full.score.iter_mut().zip(&t.score) {
            part.session.clone_from(&own.session)
        }
        let mut short = t.clone();
        short.cut(end, restored);
        save_rewound(dir, &full, &short)?;
        short.source.clear();
        let id = short.id;
        self.threads[i] = short;
        self.reported.remove(&id);
        if let Some(log) = self.tools.get_mut(&id) {
            log.calls.clear();
            log.details.retain(|&e, _| e < end)
        }
        Ok(())
    }
}
