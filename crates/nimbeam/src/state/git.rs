use crate::*;
use nimbeam_core::{
    Cue, GitReply, GitRequest, GitWork, Prompt, Scope, Setup, Thread, Untrusted, Worktree,
    checkpoint_now, copy_name, git_worker, hang_up_stalled, headline, trust_repository,
};
use nimbeam_locale::{t, tr};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

pub enum GitMsg {
    Own,
    Include(String),
    Message(String),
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
    /// The repository below the folder of the thread that a commit, a push or a patch is for.
    pub repo: String,
    pub running: bool,
    pub thread: Option<u64>,
    pub first: Option<FirstPrompt>,
    /// The fork that waits for its copy of the folder, and the thread that was open.
    pub fork: Option<(Box<Thread>, Option<u64>)>,
    /// The repositories the user is asked to trust, one after the other.
    pub untrusted: Vec<Untrusted>,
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
    /// Asks about a repository after those that already wait.
    pub fn ask_trust(&mut self, repository: Untrusted) {
        if !self.untrusted.contains(&repository) {
            self.untrusted.push(repository)
        }
    }
}
impl State {
    /// Takes the repository in question and hands the focus back after the last one.
    pub fn next_untrusted(&mut self) -> Option<Untrusted> {
        if self.git.untrusted.is_empty() {
            return None;
        }
        let repository = self.git.untrusted.remove(0);
        if self.git.untrusted.is_empty() {
            self.focus(if self.file.open() {
                Focus::Menu("file")
            } else {
                Focus::Composer
            })
        }
        Some(repository)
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
    if s.history.menu.is_some()
        && !passive
        && !matches!(msg, Msg::MoveFocus(_) | Msg::Rewind(RewindMsg::Open(_)))
    {
        s.history.menu = None;
        if matches!(msg, Msg::Dismiss) {
            s.focus(Focus::Composer)
        }
    }
    if review_intercepts(s, msg) {
        return true;
    }
    if s.git.confirm && !passive && !matches!(msg, Msg::Git(GitMsg::Remove)) {
        s.git.confirm = false
    }
    let prompting = matches!(
        msg,
        Msg::Send
            | Msg::Continue { .. }
            | Msg::Play
            | Msg::Read(Read::Retry)
            | Msg::Meter(MeterMsg::Compact | MeterMsg::Continue)
            | Msg::Project(ProjectMsg::Send(_))
            | Msg::Cue(CueMsg::Choose(_))
    );
    if prompting
        && s.sending.revision.is_none()
        && !s.composer.composing
        && !s.composer.paste
        && host_intercepts(s, msg)
    {
        return true;
    }
    if matches!(msg, Msg::Send) {
        if s.git.first.is_some() {
            return true;
        }
        if s.current.is_none() && s.git.own && !s.composer.composing && !s.composer.paste {
            if s.git.busy() {
                s.notice = t!("Wait for the folder to be ready.").into()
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
    if prompting
        && s.sending.revision.is_none()
        && s.current.is_some_and(|id| s.project.preparing(id))
    {
        s.notice = t!("Wait for the setup to finish.").into();
        return true;
    }
    let Some(thread) = s.git.thread else {
        return false;
    };
    if let Msg::Archive(id) = msg {
        return thread == *id;
    }
    if prompting {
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
                s.notice = t!("Wait for Git to finish in this folder.").into();
                return true;
            }
        }
    }
    false
}
pub fn git_update(s: &mut State, action: GitMsg) {
    if matches!(action, GitMsg::Trust) {
        if let Some(repository) = s.next_untrusted() {
            s.notice.clear();
            if trust_repository(&s.page.data, &repository).is_err() {
                s.notice =
                    t!("The choice could not be saved. It holds until Nimbeam closes.").into()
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
        s.composer.drafts.dirty = true;
        return;
    }
    let report = &s.review.report;
    if !report.tracked {
        return;
    }
    let t = &s.stage.threads[i];
    match action {
        GitMsg::Own | GitMsg::Message(_) | GitMsg::Trust => return,
        GitMsg::Include(path) => {
            s.composer.drafts.dirty = true;
            let path = s.listed_path(&path);
            if s.review.excluded.contains(&path) {
                s.review.excluded.retain(|p| *p != path)
            } else {
                s.review.excluded.push(path)
            }
            return;
        }
        GitMsg::Commit => {
            if !s.can_apply() {
                return;
            }
            let message = s.review.message.trim();
            let files: Vec<_> = report
                .changes
                .iter()
                .filter(|f| s.included(&f.path))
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
            if s.git_ready()
                && report.ahead > 0
                && let Some(to) = &report.push
            {
                s.git.pending = Some(GitWork::Push {
                    head: report.head.clone(),
                    branch: report.branch.clone(),
                    to: to.clone(),
                })
            }
        }
        GitMsg::Merge => {
            if let Some(copy) = &t.worktree {
                if !s.git_ready() || !s.can_restore(&copy.origin) {
                    s.notice = t!("Wait for both folders to be free.").into();
                    return;
                }
                s.git.pending = Some(GitWork::Merge(copy.clone()))
            }
        }
        GitMsg::Remove => {
            if let Some(copy) = &t.worktree {
                if s.skipped.any() {
                    s.notice = t!("Could not check all conversations using this copy.").into();
                    return;
                }
                if s.stage
                    .threads
                    .iter()
                    .any(|o| o.id != t.id && overlaps(&copy.path, &o.folder))
                {
                    s.notice = t!("Another thread uses this copy.").into();
                    return;
                }
                if !s.git_ready() {
                    return;
                }
                if s.review
                    .edits
                    .iter()
                    .any(|e| e.thread == t.id && e.is_changed())
                {
                    s.notice = t!("Save or discard your edits before removing this copy.").into();
                    return;
                }
                if s.settings.prefs.confirm_delete && !s.git.confirm {
                    s.git.confirm = true;
                    return;
                }
                s.git.confirm = false;
                s.review.edits.retain(|e| e.thread != t.id);
                s.git.pending = Some(GitWork::Remove(copy.clone()))
            }
        }
    }
    if s.git.pending.is_some() {
        s.git.thread = s.current;
        s.git.repo.clone_from(&s.review.repo)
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
            while !thread.is_finished() {
                hang_up_stalled();
                std::thread::sleep(Duration::from_millis(10))
            }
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
    if !s.finding {
        for (folder, work) in s.stage.next_merges() {
            let request = GitRequest {
                folder,
                work: GitWork::Join(work),
                path: path.map(str::to_owned),
            };
            let _ = requests.send(request);
        }
    }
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
                    s.git.ask_trust(repository)
                }
            }
            GitReply::Pruned(error) => pruned(s, &error, checkpoint_now()),
            GitReply::Joined(merged) => {
                if s.current == Some(merged.thread) {
                    s.reading.refresh = true;
                    s.review.wanted |= s.review.open
                }
                s.stage.merged(merged)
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
    prune_next(s, requests, path, checkpoint_now());
    if s.git.running {
        return changed;
    }
    if let Some(p) = s.review.pending.take() {
        if s.current == Some(p.thread) && s.git_ready() && (p.edit.is_some() || !s.review.ignore) {
            if let Some((id, _)) = &p.edit
                && let Some(e) = s
                    .review
                    .edits
                    .iter_mut()
                    .find(|e| e.thread == p.thread && e.repo == p.repo && e.id == *id)
            {
                e.saving = true;
            }
            s.git.thread = s.current;
            s.git.repo.clone_from(&p.repo);
            s.git.pending = Some(GitWork::Apply {
                text: p.text.clone(),
                reverse: p.reverse,
            });
            s.review.applying = Some(p)
        } else {
            s.notice = t!("The folder is busy. Review the changes again.").into()
        }
    }
    if s.git.pending.is_none()
        && (s.current.is_some() || s.setup.folder == s.git.folder || s.finding)
    {
        return changed;
    }
    let folder = if let Some(first) = &s.git.first {
        first.setup.folder.clone()
    } else if let Some((fork, _)) = &s.git.fork {
        fork.folder.clone()
    } else if let Some(id) = s.git.thread {
        let Some(i) = s.stage.find(id) else {
            s.git.pending = None;
            s.git.thread = None;
            return true;
        };
        let folder = &s.stage.threads[i].folder;
        match s.git.pending {
            Some(GitWork::Commit { .. } | GitWork::Push { .. } | GitWork::Apply { .. }) => {
                nimbeam_core::below(folder, &s.git.repo)
            }
            _ => folder.clone(),
        }
    } else {
        s.git.folder.clone_from(&s.setup.folder);
        s.git.tracked = false;
        if !s.git.folder.is_empty() && !is_cut_off(&s.git.folder) {
            s.git.pending = Some(GitWork::Probe)
        }
        s.git.folder.clone()
    };
    if let Some(work) = s.git.pending.take() {
        if matches!(work, GitWork::Create(_) | GitWork::Fork(_)) && s.skipped.folder {
            s.git.first = None;
            s.git.fork = None;
            s.notice = tr(UNREADABLE_FOLDER).into();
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
            git_finished(
                s,
                GitReply::Failed(t!("Could not start the review.").into()),
            );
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
    if let Some((id, text)) = &p.edit {
        let r = &mut s.review;
        let at = r
            .edits
            .iter()
            .position(|e| e.thread == p.thread && e.repo == p.repo && e.id == *id);
        if let Some(k) = at {
            r.edits[k].saving = false;
            s.composer.drafts.dirty = true;
        }
        if ok {
            if let Some(k) = at
                && r.edits[k].edit.patch(text) == p.text
            {
                if r.edits[k].field != *text {
                    r.edits[k].edit.saved(text);
                    return;
                }
                let saved = s.remove_saved_edit(k);
                s.review.edits.retain(|e| {
                    e.thread != p.thread
                        || e.repo != p.repo
                        || e.path != saved.path
                        || e.field != saved.field
                        || !e.edit.same_place(&saved.edit)
                });
            }
            let r = &mut s.review;
            let open = r.selected.and_then(|k| r.report.changes.get(k));
            r.saved = open.and_then(|c| c.hunks.iter().position(|h| h.id == *id));
            s.layout_review()
        } else {
            s.notice = t!("Not saved because the file has changed. Your edit is kept.").into()
        }
    } else if !ok {
        s.notice = if p.reverse {
            t!("Could not reject this change because the file has changed.")
        } else {
            t!("Could not undo the rejection because the file has changed.")
        }
        .into()
    } else {
        s.history
            .rejected
            .retain(|old| old.thread != p.thread || old.repo != p.repo);
        if p.reverse {
            s.history.rejected.push(p)
        }
    }
}
/// Adds a fork in the copy that was created for it. It opens if the user has stayed.
fn place_fork(s: &mut State, mut t: Thread, open: Option<u64>, mut copy: Worktree) {
    if let Some(from) = t.worktree.take() {
        for part in &mut copy.repos {
            if let Some(from) = from.repos.iter().find(|r| r.path == part.origin) {
                part.origin.clone_from(&from.origin);
                part.base.clone_from(&from.base)
            }
        }
        copy.origin = from.origin;
        copy.base = from.base
    }
    let id = t.id;
    t.folder = copy.folder();
    if let Some(command) = s.setup_command(&copy.origin) {
        s.project.copies.push(CopySetup {
            thread: id,
            command,
            origin: copy.origin.clone(),
            cue: None,
            step: SetupStep::New,
        })
    }
    t.worktree = Some(copy);
    s.stage.restore(t);
    s.stage.saves.push(id);
    if s.current == open && !s.in_settings {
        s.update(Msg::Open(id))
    }
}
pub fn git_finished(s: &mut State, reply: GitReply) {
    if matches!(reply, GitReply::Compared(_)) {
        s.history.changed = !s.history.restoring.is_empty()
    }
    s.history.restoring.clear();
    let sending = s.git.first.take();
    let fork = s.git.fork.take();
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
        | GitReply::Pruned(_)
        | GitReply::Joined(_)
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
            if let Some((t, open)) = fork {
                return place_fork(s, *t, open, copy);
            }
            let Some(mut first) = sending else { return };
            if let Some(c) = first.cue.take() {
                s.cue.created = Some((c, copy));
                return;
            }
            first.setup.folder = copy.folder();
            let Some(stamp) = s.next_thread_id() else {
                return;
            };
            let sent = if let Some(command) = s.setup_command(&copy.origin) {
                let (prompt, setup) = (first.prompt.clone(), first.setup.clone());
                s.hold_first(stamp, prompt, setup, &copy.origin, command);
                Some(stamp)
            } else {
                let (prompt, setup) = (first.prompt.clone(), first.setup.clone());
                let title = headline(&prompt.request(), 60);
                let mut t = Thread::new(stamp, title, setup.clone());
                t.worktree = Some(copy.clone());
                s.stage.restore(t);
                let sent = s.stage.submit(Some(stamp), prompt, setup, stamp, false);
                if sent.is_none() {
                    s.stage.threads.retain(|t| t.id != stamp)
                }
                sent
            };
            if let Some(id) = sent
                && let Some(i) = s.stage.find(id)
            {
                let here = s.current.is_none() && s.setup.folder == copy.origin;
                let workflow = std::mem::take(&mut first.setup.workflow);
                if here && s.setup.workflow == workflow {
                    s.setup.workflow.clear()
                }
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
                s.notice = t!(
                    "The copy was created at {folder}, but the prompt was not sent.",
                    folder = nimbeam_core::shown_folder(&copy.path)
                )
            }
        }
        GitReply::Committed(message) => {
            let Some(id) = s.git.thread else { return };
            let repo = &s.git.repo;
            s.history
                .rejected
                .retain(|p| p.thread != id || p.repo != *repo);
            let drafts = &mut s.composer.drafts;
            drafts.dirty = true;
            if s.current == Some(id) && s.review.repo == *repo {
                if s.review.message.trim() == message {
                    s.review.message.clear()
                }
                s.review.excluded.clear()
            } else {
                let keep = |name: &String, draft: &mut nimbeam_core::CommitDraft| {
                    if name != repo {
                        return true;
                    }
                    draft.excluded.clear();
                    !draft.message.is_empty() && draft.message.trim() != message
                };
                if s.current == Some(id) {
                    s.review.commits.retain(keep)
                } else {
                    drafts.edit(id, |d| d.commits.retain(keep))
                }
            }
        }
        GitReply::Merged => s.notice = t!("Merged into the original branch.").into(),
        GitReply::Unchanged => s.notice = t!("Nothing new to merge.").into(),
        GitReply::MergedParts(results) => {
            s.notice = results
                .into_iter()
                .map(|(name, merged)| {
                    if merged {
                        t!("{name} merged", name)
                    } else {
                        t!("{name} has nothing new", name)
                    }
                })
                .collect::<Vec<_>>()
                .join(" · ")
        }
        GitReply::Removed(warning) => {
            s.notice = warning;
            if let Some(id) = s.git.thread
                && let Some(i) = s.stage.find(id)
                && let Some(copy) = s.stage.threads[i].worktree.take()
            {
                s.stage.threads[i].folder = copy.origin.clone();
                s.history.rejected.retain(|p| p.thread != id);
                s.composer.drafts.dirty = true;
                if s.current == Some(id) {
                    keep_comment(s);
                    s.setup.folder = copy.origin;
                    s.review = Review {
                        edits: std::mem::take(&mut s.review.edits),
                        open: here,
                        wanted: here,
                        scanning: s.review.scanning,
                        ..Review::default()
                    }
                } else {
                    s.composer.drafts.edit(id, |d| d.commits.clear())
                }
                s.stage.saves.push(id);
            }
        }
        GitReply::Failed(message) => {
            s.history.asking = false;
            s.history.cut = None;
            let outdated = [
                "patch failed",
                "does not apply",
                "does not exist",
                "No such file",
            ];
            let outdated = message == t!("The file changed. Refresh Changes.")
                || outdated.iter().any(|part| message.contains(part));
            if s.review.applying.is_some() {
                patched(s, false);
                if outdated {
                    return;
                }
            }
            s.notice = message
        }
    }
}
