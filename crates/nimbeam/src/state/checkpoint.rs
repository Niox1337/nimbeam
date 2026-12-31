use crate::*;
use nimbeam_core::{
    EntryKind, GitReply, GitRequest, GitWork, Mode, Preview, checkpoint_now, hang_up_stalled,
};
use nimbeam_locale::{mark, t};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::Duration,
};
#[derive(Default)]
pub struct History {
    pub active: HashMap<u64, u64>,
    pub ending: u64,
    /// Removed threads whose checkpoints are still in their folders.
    pub discard: VecDeque<(u64, String)>,
    /// The one whose checkpoints are being removed.
    pub pruning: Option<(u64, String)>,
    /// When to try again after a failure.
    pub prune_after: u64,
    pub asking: bool,
    pub changed: bool,
    pub first: usize,
    pub preview: Option<Preview>,
    pub restoring: String,
    pub restore_count: u64,
    pub comments: Vec<Comment>,
    pub rejected: Vec<Patch>,
    /// The prompt whose rewind menu is open.
    pub menu: Option<usize>,
    pub cut: Option<Cut>,
    /// How many conversations have lost entries, whose texts are read again.
    pub cuts: u64,
}
impl History {
    pub fn forget(&mut self, thread: u64, folder: &str) {
        self.rejected.retain(|p| p.thread != thread);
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
    let threads = &s.stage.threads;
    for job in &mut s.stage.jobs {
        let thread = job.seat.thread;
        // A step can work in a copy, while the checkpoint is one of the project.
        let folder = threads.iter().find(|t| t.id == thread);
        let folder = folder.map_or(&job.folder, |t| &t.folder);
        if job.mode == Mode::ReadOnly || job.checked || s.stage.stops.contains(&thread) {
            continue;
        }
        if let Some(owner) = writing
            && (overlaps(&owner.folder, folder)
                || owner
                    .worktree
                    .as_ref()
                    .is_some_and(|c| overlaps(&c.origin, folder)))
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
                    folder: folder.clone(),
                    work,
                    path: path.map(str::to_owned),
                });
            }
        } else if now >= job.checkpoint_due {
            job.checked = true;
            s.notice = t!("Checkpoint timed out.").into()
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
                .any(|j| j.seat.thread == thread && (j.checked || j.seat.part.is_some()))
            || s.stage.preparations.iter().any(|w| w.thread == thread)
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
                s.notice = t!("Could not record the end of the run.").into()
            }
        }
        false
    })
}
/// Whether one of the folders is the other or contains it.
pub fn overlaps(a: &str, b: &str) -> bool {
    let [a, b] = [a, b].map(|path| match cfg!(windows) {
        true => PathBuf::from(plain(path).to_lowercase()),
        false => path.into(),
    });
    a.starts_with(&b) || b.starts_with(&a)
}
impl State {
    pub fn can_restore(&self, folder: &str) -> bool {
        !self.git.busy()
            && self.review.pending.is_none()
            && self.review.applying.is_none()
            && !self
                .stage
                .threads
                .iter()
                .any(|t| self.project.preparing(t.id) && overlaps(folder, &t.folder))
            && !self
                .stage
                .threads
                .iter()
                .any(|t| overlaps(folder, &t.folder) && self.stage.busy(t.id))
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
        s.history.preview = None;
        s.history.cut = None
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
        s.notice = t!("Wait for the files to be restored.").into();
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
            .is_some_and(|p| p.thread == t.id && (p.count > 0 || s.history.cut.is_some()))
    {
        return;
    }
    if let Some(cut) = &mut s.history.cut
        && s.history.preview.take_if(|p| p.count == 0).is_some()
    {
        cut.ready = true;
        s.history.asking = false;
        return;
    }
    if let Some(preview) = s.history.preview.take() {
        s.focus = Some(Focus::Menu("cancel"));
        s.history.restoring = t.folder.clone();
        s.history.restore_count = preview.count;
        s.git.pending = Some(GitWork::Restore {
            preview,
            undo: s.now_ms,
        });
        s.git.thread = Some(t.id)
    }
}
pub fn restored(s: &mut State, undo: u64, error: String) {
    s.history.asking = false;
    s.history.cut.take_if(|_| !error.is_empty());
    if let Some(cut) = &mut s.history.cut {
        (cut.restored, cut.ready) = (true, true)
    }
    let Some(id) = s.git.thread else { return };
    let Some(i) = s.stage.find(id) else { return };
    let t = &mut s.stage.threads[i];
    let (kind, text) = if error.is_empty() {
        let label = match std::mem::take(&mut s.history.restore_count) {
            0 => mark!("Files restored").into(),
            1 => t!("Restored 1 file").to_owned(),
            n => t!("Restored {n} files", n),
        };
        (EntryKind::Step, label)
    } else {
        (EntryKind::Fault, error)
    };
    t.push(kind, t.conductor, text);
    if let Some(e) = t.entries.last_mut() {
        e.checkpoint = undo
    }
    s.stage.saves.push(id);
    s.history.rejected.retain(|p| p.thread != id);
    if s.current == Some(id) {
        s.to_end = true
    }
}
pub fn prune_next(s: &mut State, requests: &Sender<GitRequest>, path: Option<&str>, now: u64) {
    let h = &mut s.history;
    if h.pruning.is_some() || now < h.prune_after {
        return;
    }
    let next = h.discard.iter().position(|(_, f)| !is_cut_off(f));
    h.pruning = next.and_then(|k| h.discard.remove(k));
    if let Some((thread, folder)) = &h.pruning {
        let _ = requests.send(GitRequest {
            folder: folder.clone(),
            work: GitWork::Prune(*thread),
            path: path.map(str::to_owned),
        });
    }
}
pub fn pruned(s: &mut State, error: &str, now: u64) {
    let entry = s.history.pruning.take();
    if !error.is_empty() {
        s.history.discard.extend(entry);
        s.history.prune_after = now.saturating_add(60_000_000_000)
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
    // A first prompt stays in its draft. Its cue is stored with the new copy.
    s.git.first.take_if(|first| first.cue.is_none());
    while s.git.running {
        match replies.recv_timeout(Duration::from_millis(50)) {
            Ok(
                GitReply::Captured { .. }
                | GitReply::Ended(..)
                | GitReply::Pruned(_)
                | GitReply::Joined(_)
                | GitReply::Untrusted(_),
            ) => {}
            Ok(reply) => {
                s.git.running = false;
                git_finished(s, reply)
            }
            Err(RecvTimeoutError::Timeout) => hang_up_stalled(),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
