use crate::*;
use nimbeam_core::{
    Cue, GitReply, GitRequest, GitWork, Prompt, Scope, Setup, Untrusted, checkpoint_now, copy_name,
    git_worker, headline, trust_repository,
};
use std::sync::mpsc::{self, Receiver, Sender};

pub enum GitMsg {
    Own,
    Include(String),
    Message(String),
    Draft,
    Commit,
    Push,
    Merge,
    Remove,
    Trust,
}
#[derive(Default)]
pub struct GitState {
    pub folder: String,
    pub tracked: bool,
    pub own: bool,
    pub confirm: bool,
    pub pending: Option<GitWork>,
    pub running: bool,
    pub thread: Option<u64>,
    pub first: Option<FirstPrompt>,
    /// The repository the user is asked to trust.
    pub untrusted: Option<Untrusted>,
    /// Repositories whose question was closed, with the settings they had.
    pub declined: Vec<(String, u64)>,
}
pub struct FirstPrompt {
    pub cue: Option<Cue>,
    pub background: bool,
    pub setup: Setup,
    pub prompt: Prompt,
}
impl GitState {
    pub fn busy(&self) -> bool {
        self.running || self.pending.is_some()
    }
}
pub fn git_intercepts(s: &mut State, msg: &Msg) -> bool {
    let passive = matches!(
        msg,
        Msg::Tick | Msg::Front(_) | Msg::Look | Msg::HoldTimeline(_)
    );
    if s.review.menu && !passive && !matches!(msg, Msg::MoveFocus(_) | Msg::Inspect(Inspect::Menu))
    {
        s.review.menu = false
    }
    if review_intercepts(s, msg) {
        return true;
    }
    if s.git.confirm && !passive && !matches!(msg, Msg::Git(GitMsg::Remove)) {
        s.git.confirm = false
    }
    if matches!(msg, Msg::Send) {
        if s.git.first.is_some() {
            return true;
        }
        if s.current.is_none() && s.git.own && !s.composer.composing && !s.composer.paste {
            if s.git.busy() {
                s.notice = "Wait for the folder to be ready.".into()
            } else if s.ready() {
                s.notice.clear();
                let prompt = s.composer.prompt();
                s.git.pending = Some(GitWork::Create(copy_name(&prompt.request())));
                s.git.first = Some(FirstPrompt {
                    background: s.sending.background,
                    setup: s.setup.clone(),
                    prompt,
                    cue: None,
                })
            }
            return true;
        }
    }
    let Some(thread) = s.git.thread else {
        return false;
    };
    if let Msg::Archive(id) = msg {
        return thread == *id;
    }
    if matches!(
        msg,
        Msg::Send
            | Msg::Continue { .. }
            | Msg::Play
            | Msg::Read(Read::Retry)
            | Msg::Meter(MeterMsg::Compact | MeterMsg::Continue)
    ) {
        if s.current == Some(thread) {
            return true;
        }
        if let Some(i) = s.stage.find(thread) {
            let owner = &s.stage.threads[i];
            if overlaps(&owner.folder, &s.setup.folder)
                || owner
                    .worktree
                    .as_ref()
                    .is_some_and(|c| overlaps(&c.origin, &s.setup.folder))
            {
                s.notice = "Wait for Git to finish in this folder.".into();
                return true;
            }
        }
    }
    false
}
pub fn git_update(s: &mut State, action: GitMsg) {
    if matches!(action, GitMsg::Trust) {
        if let Some(repository) = s.git.untrusted.take() {
            s.notice.clear();
            if trust_repository(&s.page.data, &repository).is_err() {
                s.notice = "The choice could not be saved. It holds until Nimbeam closes.".into()
            }
            if s.review.open {
                s.review.wanted = true
            }
        }
        return;
    }
    if matches!(action, GitMsg::Own) {
        if s.current.is_none() && (s.git.own || s.git.tracked && s.git.folder == s.setup.folder) {
            s.git.own = !s.git.own
        }
        return;
    }
    let Some(i) = s.at() else { return };
    if !s.review.open || s.review.scope != Scope::Working {
        return;
    }
    if let GitMsg::Message(change) = action {
        s.review.message = change;
        return;
    }
    let report = &s.review.report;
    if !report.tracked {
        return;
    }
    let t = &s.stage.threads[i];
    match action {
        GitMsg::Own | GitMsg::Message(_) | GitMsg::Trust => return,
        GitMsg::Draft => s.review.message = headline(&t.title, 72),
        GitMsg::Include(path) => {
            if s.review.excluded.contains(&path) {
                s.review.excluded.retain(|p| *p != path)
            } else {
                s.review.excluded.push(path)
            }
        }
        GitMsg::Commit => {
            if !s.can_apply() {
                return;
            }
            let message = s.review.message.trim();
            let files: Vec<_> = report
                .changes
                .iter()
                .filter(|f| !s.review.excluded.contains(&f.path))
                .map(|f| f.selection())
                .collect();
            if files.is_empty() || message.is_empty() {
                return;
            }
            s.git.pending = Some(GitWork::Commit {
                head: report.head.clone(),
                branch: report.branch.clone(),
                files,
                message: message.into(),
            })
        }
        GitMsg::Push => {
            if s.git_ready() && report.ahead > 0 {
                s.git.pending = Some(GitWork::Push {
                    head: report.head.clone(),
                    branch: report.branch.clone(),
                })
            }
        }
        GitMsg::Merge => {
            if let Some(copy) = &t.worktree {
                if !s.git_ready() || !s.can_restore(&copy.origin) {
                    s.notice = "Wait for both folders to be free.".into();
                    return;
                }
                s.git.pending = Some(GitWork::Merge(copy.clone()))
            }
        }
        GitMsg::Remove => {
            if let Some(copy) = &t.worktree {
                if s.skipped.any() {
                    s.notice = "Could not check all conversations using this copy.".into();
                    return;
                }
                if s.stage
                    .threads
                    .iter()
                    .any(|o| o.id != t.id && overlaps(&copy.path, &o.folder))
                {
                    s.notice = "Another thread uses this copy.".into();
                    return;
                }
                if !s.git_ready() {
                    return;
                }
                if s.settings.prefs.confirm_delete && !s.git.confirm {
                    s.git.confirm = true;
                    return;
                }
                s.git.confirm = false;
                s.git.pending = Some(GitWork::Remove(copy.clone()))
            }
        }
    }
    if s.git.pending.is_some() {
        s.git.thread = s.current
    }
}
pub struct GitThread {
    pub requests: Sender<GitRequest>,
    pub replies: Receiver<GitReply>,
    threads: [std::thread::JoinHandle<()>; 2],
}
impl GitThread {
    pub fn start(notify: Notify) -> std::io::Result<Self> {
        let (requests, rx) = mpsc::channel();
        let (tx, results) = mpsc::channel();
        let (send, replies) = mpsc::channel();
        let worker = std::thread::Builder::new().spawn(move || git_worker(rx, tx))?;
        let relay = std::thread::Builder::new().spawn(move || {
            for reply in results {
                if send.send(reply).is_err() {
                    break;
                }
                notify()
            }
        })?;
        Ok(Self {
            requests,
            replies,
            threads: [worker, relay],
        })
    }
    pub fn finish(self) {
        drop((self.requests, self.replies));
        for thread in self.threads {
            let _ = thread.join();
        }
    }
}
pub fn git_tick(
    s: &mut State,
    requests: &Sender<GitRequest>,
    replies: &Receiver<GitReply>,
    path: Option<&str>,
) -> bool {
    checkpoint_jobs(s, requests, path, checkpoint_now());
    let mut changed = false;
    for reply in replies.try_iter() {
        changed = true;
        match reply {
            GitReply::Ended(thread, error) => {
                s.history.ending = s.history.ending.saturating_sub(1);
                if !error.is_empty() {
                    s.notice = error
                }
                if s.review.open && s.current == Some(thread) {
                    s.review.wanted = true
                }
            }
            GitReply::Untrusted(repository) => {
                if !s
                    .git
                    .declined
                    .iter()
                    .any(|(root, seen)| *root == repository.root && *seen == repository.fingerprint)
                {
                    s.git.untrusted = Some(repository)
                }
            }
            GitReply::Captured {
                thread,
                until,
                number,
                error,
            } => captured(s, thread, until, number, error),
            other => {
                s.git.running = false;
                git_finished(s, other);
                s.git.thread = None
            }
        }
    }
    if s.git.running {
        return changed;
    }
    if let Some(p) = s.review.pending.take() {
        if s.current == Some(p.thread) && s.can_apply() {
            s.git.thread = s.current;
            s.git.pending = Some(GitWork::Apply {
                text: p.text.clone(),
                reverse: p.reverse,
            });
            s.review.applying = Some(p)
        } else {
            s.notice = "The folder is busy. Review the changes again.".into()
        }
    }
    if s.git.pending.is_none()
        && let Some((thread, folder)) = s.history.discard.pop_front()
    {
        s.git.running = requests
            .send(GitRequest {
                folder,
                work: GitWork::Prune(thread),
                path: path.map(str::to_owned),
            })
            .is_ok();
        return true;
    }
    if s.git.pending.is_none()
        && (s.current.is_some() || s.setup.folder == s.git.folder || s.finding)
    {
        return changed;
    }
    let folder = if let Some(first) = &s.git.first {
        first.setup.folder.clone()
    } else if let Some(id) = s.git.thread {
        let Some(i) = s.stage.find(id) else {
            s.git.pending = None;
            s.git.thread = None;
            return true;
        };
        s.stage.threads[i].folder.clone()
    } else {
        s.git.folder.clone_from(&s.setup.folder);
        s.git.tracked = false;
        if !s.git.folder.is_empty() {
            s.git.pending = Some(GitWork::Probe)
        }
        s.git.folder.clone()
    };
    if let Some(work) = s.git.pending.take() {
        if matches!(work, GitWork::Create(_)) && s.skipped.folder {
            s.git.first = None;
            s.notice = UNREADABLE_FOLDER.into();
            return true;
        }
        s.git.running = requests
            .send(GitRequest {
                folder,
                work,
                path: path.map(str::to_owned),
            })
            .is_ok();
        if !s.git.running {
            git_finished(s, GitReply::Failed("Could not start the review.".into()));
            s.git.thread = None
        }
        return true;
    }
    changed
}
fn patched(s: &mut State, ok: bool) {
    let Some(p) = s.review.applying.take() else {
        return;
    };
    if !ok {
        s.notice = if p.reverse {
            "Could not reject this change."
        } else {
            "Could not undo the rejection."
        }
        .into()
    }
    if !s.review.open || s.current != Some(p.thread) {
        return;
    }
    if ok {
        s.review.undo = p.reverse.then_some(p.text)
    }
    s.review.wanted = true
}
pub fn git_finished(s: &mut State, reply: GitReply) {
    if matches!(reply, GitReply::Compared(_)) {
        s.history.changed = !s.history.restoring.is_empty()
    }
    s.history.restoring.clear();
    let sending = s.git.first.take();
    if !matches!(reply, GitReply::Folder(_)) {
        s.reading.refresh = true
    }
    let here = s.git.thread == s.current && s.review.open;
    if here {
        s.review.wanted = true
    }
    match reply {
        GitReply::Captured { .. }
        | GitReply::Untrusted(_)
        | GitReply::Ended(..)
        | GitReply::Pruned
        | GitReply::Pushed => {}
        GitReply::Applied => patched(s, true),
        GitReply::Compared(preview) => {
            if s.history.asking && s.current == Some(preview.thread) {
                s.history.preview = Some(preview)
            }
        }
        GitReply::Restored { undo, error } => restored(s, undo, error),
        GitReply::Folder(tracked) => s.git.tracked = tracked,
        GitReply::Created(copy) => {
            let Some(mut first) = sending else { return };
            if let Some(c) = first.cue.take() {
                s.cue.created = Some((c, copy));
                return;
            }
            first.setup.folder = copy.path.clone();
            let Some(stamp) = s.next_thread_id() else {
                return;
            };
            if let Some(id) = s.stage.submit(
                None,
                first.prompt.clone(),
                first.setup.clone(),
                stamp,
                false,
            ) && let Some(i) = s.stage.find(id)
            {
                let here = s.current.is_none() && s.setup.folder == copy.origin;
                if here && s.composer.prompt() == first.prompt {
                    if first.background || !s.stage.plans.contains_key(&id) {
                        s.composer.clear()
                    }
                    s.composer.drafts.dirty = true;
                    s.page.last_folder = copy.origin.clone()
                } else if !here {
                    s.composer.drafts.saved.retain(|d| {
                        d.thread.is_some() || d.folder != copy.origin || d.prompt != first.prompt
                    });
                    s.composer.drafts.dirty = true
                }
                if here && !first.background {
                    s.current = Some(id);
                    s.setup = first.setup;
                    s.reading = Reading {
                        refresh: true,
                        pending: s.reading.pending,
                        ..Reading::default()
                    };
                    s.review.close();
                    s.git.own = false;
                    s.to_end = true
                }
                s.stage.threads[i].worktree = Some(copy)
            } else {
                s.notice = format!(
                    "The copy was created at {}, but the prompt was not sent.",
                    copy.path
                )
            }
        }
        GitReply::Committed(message) => {
            if here {
                if s.review.message.trim() == message {
                    s.review.message.clear()
                }
                s.review.undo = None
            }
        }
        GitReply::Merged => s.notice = "Merged into the original branch.".into(),
        GitReply::Removed(warning) => {
            s.notice = warning;
            if let Some(id) = s.git.thread
                && let Some(i) = s.stage.find(id)
                && let Some(copy) = s.stage.threads[i].worktree.take()
            {
                s.stage.threads[i].folder = copy.origin.clone();
                if s.current == Some(id) {
                    s.setup.folder = copy.origin
                }
                s.stage.saves.push(id);
                if here {
                    s.review = Review {
                        open: true,
                        wanted: true,
                        ..Review::default()
                    }
                }
            }
        }
        GitReply::Failed(message) => {
            if s.review.applying.is_some() {
                patched(s, false)
            }
            s.history.asking = false;
            s.notice = message
        }
    }
}
