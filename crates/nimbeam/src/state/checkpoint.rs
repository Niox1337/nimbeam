use crate::*;
use nimbeam_core::{EntryKind, GitReply, GitRequest, GitWork, Mode, Preview, checkpoint_now};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::mpsc::{Receiver, Sender},
};
#[derive(Default)]
pub struct History {
    pub active: HashMap<u64, u64>,
    pub ending: u64,
    pub discard: VecDeque<(u64, String)>,
    pub asking: bool,
    pub changed: bool,
    pub first: usize,
    pub preview: Option<Preview>,
    pub restoring: String,
    pub comments: Vec<Comment>,
}
impl History {
    pub fn forget(&mut self, thread: u64, folder: &str) {
        self.comments.retain(|c| c.line.thread != thread);
        self.discard.push_back((thread, folder.into()))
    }
}
pub fn checkpoint_jobs(s: &mut State, requests: &Sender<GitRequest>, path: Option<&str>, now: u64) {
    if s.finding || s.stage.jobs.is_empty() {
        return;
    }
    let writing = s
        .git
        .thread
        .and_then(|id| s.stage.find(id))
        .map(|i| &s.stage.threads[i]);
    let mut sent = HashSet::new();
    for job in &mut s.stage.jobs {
        let thread = job.seat.thread;
        if job.mode == Mode::ReadOnly || job.checked || s.stage.stops.contains(&thread) {
            continue;
        }
        if let Some(owner) = writing
            && (overlaps(&owner.folder, &job.folder)
                || owner
                    .worktree
                    .as_ref()
                    .is_some_and(|c| overlaps(&c.origin, &job.folder)))
        {
            continue;
        }
        if job.seat.part.is_some() && s.history.active.contains_key(&thread) {
            job.checked = true;
            continue;
        }
        if job.checkpoint_due == 0 {
            job.checkpoint_due = now.saturating_add(10_000_000_000);
            if sent.insert(thread) {
                let work = GitWork::Capture {
                    thread,
                    number: s.now_ms,
                    until: job.checkpoint_due,
                };
                let _ = requests.send(GitRequest {
                    folder: job.folder.clone(),
                    work,
                    path: path.map(str::to_owned),
                });
            }
        } else if now >= job.checkpoint_due {
            job.checked = true;
            s.notice = "Checkpoint timed out.".into()
        }
    }
}
pub fn captured(s: &mut State, thread: u64, until: u64, number: u64, error: String) {
    let mut waiting = false;
    for job in &mut s.stage.jobs {
        if job.seat.thread == thread && job.checkpoint_due == until && !job.checked {
            job.checked = true;
            waiting = true
        }
    }
    if !waiting {
        return;
    }
    if !error.is_empty() {
        s.notice = error
    }
    let Some(i) = s.stage.find(thread) else {
        return;
    };
    if number == 0 {
        return;
    }
    s.history.active.insert(thread, number);
    let t = &mut s.stage.threads[i];
    t.last_checkpoint = number;
    if let Some(e) = t
        .entries
        .iter_mut()
        .rev()
        .find(|e| e.kind == EntryKind::Prompt)
        && e.checkpoint == 0
    {
        e.checkpoint = number;
        e.rev = e.rev.saturating_add(1)
    }
    s.stage.saves.push(thread);
    if s.current == Some(thread) && s.review.open {
        s.review.wanted = true
    }
}
pub fn checkpoint_ends(s: &mut State, requests: &Sender<GitRequest>, path: Option<&str>) {
    s.history.active.retain(|&thread, &mut number| {
        if s.stage.live.iter().any(|seat| seat.thread == thread)
            || s.stage
                .jobs
                .iter()
                .any(|j| j.seat.thread == thread && j.seat.part.is_some())
        {
            return true;
        }
        if let Some(i) = s.stage.find(thread) {
            let work = GitWork::End {
                thread,
                number,
                until: checkpoint_now().saturating_add(10_000_000_000),
            };
            if requests
                .send(GitRequest {
                    folder: s.stage.threads[i].folder.clone(),
                    work,
                    path: path.map(str::to_owned),
                })
                .is_ok()
            {
                s.history.ending += 1
            } else {
                s.notice = "Could not record the end of the run.".into()
            }
        }
        false
    })
}
pub fn overlaps(a: &str, b: &str) -> bool {
    a == b
        || a == "/"
        || b == "/"
        || a.strip_prefix(b).is_some_and(|x| x.starts_with('/'))
        || b.strip_prefix(a).is_some_and(|x| x.starts_with('/'))
}
impl State {
    pub fn can_restore(&self, folder: &str) -> bool {
        !self.git.busy()
            && self.review.pending.is_none()
            && self.review.applying.is_none()
            && !self.stage.jobs.iter().any(|j| overlaps(folder, &j.folder))
            && !self.stage.live.iter().any(|seat| {
                self.stage
                    .find(seat.thread)
                    .is_some_and(|i| overlaps(folder, &self.stage.threads[i].folder))
            })
    }
}
pub fn review_intercepts(s: &mut State, msg: &Msg) -> bool {
    if s.history.asking
        && !matches!(
            msg,
            Msg::Tick
                | Msg::Look
                | Msg::Front(_)
                | Msg::HoldTimeline(_)
                | Msg::MoveFocus(_)
                | Msg::Review(ReviewMsg::Restore)
        )
    {
        s.history.asking = false;
        s.history.preview = None
    }
    if !s.history.restoring.is_empty()
        && matches!(
            msg,
            Msg::Send
                | Msg::Play
                | Msg::Continue { .. }
                | Msg::Read(Read::Retry)
                | Msg::Meter(MeterMsg::Compact)
        )
        && overlaps(&s.setup.folder, &s.history.restoring)
    {
        s.notice = "Wait for the files to be restored.".into();
        return true;
    }
    false
}
pub fn ask_restore(s: &mut State, i: usize, e: usize) {
    let Some(t) = s.stage.threads.get(i) else {
        return;
    };
    let Some(entry) = t.entries.get(e) else {
        return;
    };
    if entry.checkpoint == 0 || !s.can_restore(&t.folder) {
        return;
    }
    s.git.pending = Some(GitWork::Preview {
        thread: t.id,
        number: entry.checkpoint,
    });
    s.git.thread = Some(t.id);
    s.history.asking = true;
    s.history.changed = false;
    s.history.first = 0;
    s.focus = Some(Focus::Menu("cancel"))
}
pub fn confirm_restore(s: &mut State, i: usize) {
    let Some(t) = s.stage.threads.get(i) else {
        return;
    };
    if !s.history.asking
        || !s.can_restore(&t.folder)
        || !s
            .history
            .preview
            .as_ref()
            .is_some_and(|p| p.thread == t.id && p.count > 0)
    {
        return;
    }
    if let Some(preview) = s.history.preview.take() {
        s.focus = Some(Focus::Menu("cancel"));
        s.history.restoring = t.folder.clone();
        s.git.pending = Some(GitWork::Restore {
            preview,
            undo: s.now_ms,
        });
        s.git.thread = Some(t.id)
    }
}
pub fn restored(s: &mut State, undo: u64, error: String) {
    s.history.asking = false;
    let Some(id) = s.git.thread else { return };
    let Some(i) = s.stage.find(id) else { return };
    let t = &mut s.stage.threads[i];
    let (kind, text) = if error.is_empty() {
        (EntryKind::Step, "Files restored".into())
    } else {
        (EntryKind::Fault, error)
    };
    t.push(kind, t.conductor, text);
    if let Some(e) = t.entries.last_mut() {
        e.checkpoint = undo
    }
    s.stage.saves.push(id);
    if s.current == Some(id) {
        s.to_end = true;
        s.review.undo = None
    }
}
pub fn finish_history(
    s: &mut State,
    requests: &Sender<GitRequest>,
    replies: &Receiver<GitReply>,
    path: Option<&str>,
) {
    for (thread, folder) in s.history.discard.drain(..) {
        let _ = requests.send(GitRequest {
            folder,
            work: GitWork::Prune(thread),
            path: path.map(str::to_owned),
        });
    }
    while s.git.running && !s.history.restoring.is_empty() {
        let Ok(reply) = replies.recv() else { return };
        if !matches!(reply, GitReply::Captured { .. } | GitReply::Ended(..)) {
            git_finished(s, reply)
        }
    }
}
