use super::*;
use nimbeam_core::{GitReply, GitWork, Setup, Worktree};
use nimbeam_link::Change;

const PROMPT: usize = 200 * 1024;
pub(super) const OFF: &str = mark!("This is turned off in Settings → Devices on the computer.");
/// The most folders that phones have chosen and that are kept.
const CHOSEN: usize = 8;
const WAIT: &str = mark!("Wait for Git to finish.");
const UNAVAILABLE: &str = mark!("The agent is unavailable.");
const READ: &str = mark!("Could not read the conversation.");

/// Gives the answer of a phone to a request that is still as the phone has shown it.
fn answer(s: &mut State, q: Question, reply: Reply) -> Outcome {
    let (seat, id) = (q.seat, q.ask.id.as_str());
    match reply {
        Reply::Allow if q.ask.lasting => return refused(COMPUTER),
        Reply::Allow => s.stage.answer(seat, id, Answer::Allow),
        Reply::Deny => s.stage.answer(seat, id, Answer::Deny),
        Reply::Permit { at } => match q.ask.permits.get(at) {
            Some(permit) if ONCE.contains(&permit.kind.as_str()) => s.stage.permit(seat, id, at),
            _ => return refused(COMPUTER),
        },
        Reply::Decline => {
            s.stage.respond(seat, id, FormAction::Decline);
        }
        Reply::Send { items } => {
            let here = |other: &Question| other.serial == q.serial;
            let Some(at) = s.stage.questions.iter().position(here) else {
                return Outcome::Gone;
            };
            let fields = &mut s.stage.questions[at].ask.questions;
            if items.len() != fields.len()
                || items.iter().map(|i| i.own.len()).sum::<usize>() > MESSAGE
                || fields.iter().zip(&items).any(|(f, i)| {
                    !f.custom && !i.own.is_empty()
                        || !f.multiple && i.selected.len() + usize::from(!i.own.is_empty()) > 1
                        || i.selected.iter().any(|&k| k >= f.options.len())
                        || i.selected.iter().collect::<HashSet<_>>().len() != i.selected.len()
                })
            {
                return refused(mark!("Check your answers."));
            }
            for (field, filled) in fields.iter_mut().zip(items) {
                field.selected.clear();
                field.write(filled.own);
                for k in filled.selected {
                    field.choose(k)
                }
            }
            if !s.stage.respond(seat, id, FormAction::Accept) {
                s.stage.questions[at] = q;
                return refused(mark!("Check your answers."));
            }
        }
    }
    if s.stage
        .questions
        .iter()
        .any(|other| other.serial == q.serial)
    {
        return refused(mark!("This was not accepted. Look at the request again."));
    }
    Outcome::Done
}

pub(super) type Completion = Result<Option<Submission>, Outcome>;

pub(super) struct Pending {
    phone: String,
    id: String,
    git: bool,
    live: Option<Arc<()>>,
    worker: Worker<Completion>,
}

pub(in crate::runtime) struct Submission {
    pub thread: Option<u64>,
    pub setup: Setup,
    pub prompt: Prompt,
    pub copy: Option<Worktree>,
}

fn busy(s: &State, folder: &str) -> bool {
    crate::overlaps_restore(s, folder)
        || s.git
            .thread
            .and_then(|id| s.stage.find(id))
            .is_some_and(|i| {
                let t = &s.stage.threads[i];
                crate::overlaps(folder, &t.folder) || crate::overlaps(folder, t.home())
            })
        || s.git
            .first
            .as_ref()
            .is_some_and(|first| crate::overlaps(folder, &first.setup.folder))
}

fn next(s: &mut State) -> Result<u64, Outcome> {
    s.next_thread_id()
        .ok_or_else(|| refused(mark!("Check the conversation folder on the computer.")))
}

fn check(s: &State, setup: &Setup) -> Result<(), Outcome> {
    if !s.stage.can_run(setup.lead(), &setup.folder) {
        return Err(refused(UNAVAILABLE));
    }
    if crate::is_cut_off(&setup.folder) {
        return Err(refused(HOST));
    }
    if busy(s, &setup.folder) {
        return Err(refused(WAIT));
    }
    if s.git
        .untrusted
        .iter()
        .any(|r| crate::overlaps(&r.root, &setup.folder))
    {
        return Err(refused(TRUST));
    }
    if !setup.workflow.is_empty() && !offer::workflows(s).any(|name| name == setup.workflow) {
        return Err(refused(mark!("Choose a workflow again.")));
    }
    Ok(())
}

impl Submission {
    pub fn prepare(
        mut self,
        dir: String,
        pictures: Vec<Vec<u8>>,
        copy: bool,
        login: Option<&str>,
        live: std::sync::Weak<()>,
    ) -> Completion {
        let folder = &self.setup.folder;
        let target = nimbeam_core::host_of(folder);
        if self.thread.is_none() && target.is_none() {
            let path = std::path::Path::new(folder);
            if !path.is_dir() {
                return Err(refused(mark!("Open the folder on the computer.")));
            }
            let path = path.canonicalize().map_err(|_| refused(TRUST))?;
            if let Some(root) = path
                .ancestors()
                .find(|p| p.join(".git").is_file() || p.join(".git/HEAD").is_file())
            {
                let repo = nimbeam_core::reader(folder).map_err(|_| refused(TRUST))?;
                repo.git().require_trust(root).map_err(|_| refused(TRUST))?;
            }
        }
        for data in pictures {
            if live.strong_count() == 0 {
                return Err(Outcome::Gone);
            }
            let mut path = files::save(&dir, &data)
                .map_err(|_| refused(mark!("Could not save the picture.")))?;
            if let Some(host) = &target {
                let there = nimbeam_core::upload(folder, &path).map_err(|_| refused(HOST))?;
                path = nimbeam_core::remote_folder(host, &there)
            }
            self.prompt.files.push(path)
        }
        if copy {
            if live.strong_count() == 0 {
                return Err(Outcome::Gone);
            }
            let name = nimbeam_core::copy_name(&self.prompt.request());
            let GitReply::Created(tree) = changes::git(folder, GitWork::Create(name), login)?
            else {
                return Err(refused(mark!("Create the copy on the computer.")));
            };
            self.copy = Some(tree)
        }
        Ok(Some(self))
    }

    pub fn submit(self, s: &mut State, dir: &str) -> Result<Option<u64>, Outcome> {
        let Self {
            thread,
            mut setup,
            prompt,
            copy,
        } = self;
        check(s, &setup)?;
        if let Some(id) = thread {
            let i = s.stage.find(id).ok_or(Outcome::Gone)?;
            if s.phone_setup(i) != setup {
                return Err(Outcome::Changed);
            }
            if !ensure_entries(s, dir, i) {
                return Err(refused(READ));
            }
            if s.stage.plans.get(&id) == Some(&prompt) {
                return Err(refused(mark!("Wait for the plan.")));
            }
            let sent = if s.project.preparing(id) || s.project.failed(id) {
                s.hold_next(i, prompt, setup)
            } else {
                s.stage.submit(Some(id), prompt, setup, s.now_ms, false)
            };
            sent.ok_or_else(|| refused(UNAVAILABLE))?;
            s.phones.workflows.remove(&id);
            return Ok(None);
        }
        let id = next(s)?;
        s.brief();
        let existing = copy.as_ref().map(|_| id);
        if let Some(copy) = copy {
            setup.folder = copy.folder();
            if let Some(command) = s.setup_command(&copy.origin) {
                s.hold_first(id, prompt, setup, &copy.origin, command);
                if let Some(i) = s.stage.find(id) {
                    s.stage.threads[i].worktree = Some(copy)
                }
                return Ok(Some(id));
            }
            let mut t = Thread::new(id, headline(&prompt.request(), 60), setup.clone());
            t.worktree = Some(copy);
            s.stage.restore(t);
        }
        s.stage
            .submit(existing, prompt, setup, id, false)
            .ok_or_else(|| refused(UNAVAILABLE))?;
        Ok(Some(id))
    }
}

fn queue(s: &mut State, thread: u64, ticket: u64, change: Change) -> Result<(), Outcome> {
    let i = s.stage.find(thread).ok_or(Outcome::Gone)?;
    let t = &s.stage.threads[i];
    let k = t.queued_index(ticket).ok_or(Outcome::Gone)?;
    if s.stage.prompts.locked(thread, ticket)
        || s.sending
            .drag
            .as_ref()
            .is_some_and(|d| d.thread == thread && d.ticket == ticket)
    {
        return Err(refused(mark!("The prompt is being edited or sent.")));
    }
    if busy(s, &t.folder) {
        return Err(refused(WAIT));
    }
    let changed = match change {
        Change::Now if s.stage.busy(thread) => s.stage.steer(thread, ticket),
        Change::Now => {
            check(s, &t.queue[k].setup)?;
            k == 0 && !s.project.preparing(thread) && s.stage.send_next(i)
        }
        Change::Remove => s.stage.take_prompt(i, ticket).is_some(),
        Change::Text(text) => {
            if text.len() > PROMPT || s.stage.prompts.editing.contains_key(&thread) {
                return Err(refused(mark!("Check the prompt.")));
            }
            let mut prompt = t.queue[k].prompt.clone();
            prompt.text = text.trim().into();
            if prompt.request().is_empty() {
                return Err(refused(mark!("Write a prompt.")));
            }
            s.stage.prompts.editing.insert(thread, ticket);
            let revised = s.stage.revise(thread, ticket, prompt);
            s.stage.prompts.editing.remove(&thread);
            revised
        }
    };
    changed.then_some(()).ok_or(Outcome::Gone)
}

fn choose(
    s: &mut State,
    offer: &Offer,
    thread: u64,
    input: nimbeam_link::Setup,
) -> Result<(), Outcome> {
    let i = s.stage.find(thread).ok_or(Outcome::Gone)?;
    let t = &s.stage.threads[i];
    let setup = offer::validate(s, offer, &input, Some(t), false)?;
    check(s, &setup)?;
    let same = t.lead() == setup.lead()
        && t.orchestra == setup.orchestra
        && s.phone_setup(i).workflow == setup.workflow;
    if !same && (s.stage.busy(thread) || s.project.preparing(thread)) {
        return Err(refused(mark!("Wait for the run to finish.")));
    }
    let t = &mut s.stage.threads[i];
    t.conductor = setup.conductor;
    t.account = setup.account;
    t.model = setup.model;
    t.effort = setup.effort;
    if t.mode != setup.mode {
        s.stage.allowed.remove(&thread);
    }
    t.mode = setup.mode;
    t.orchestra = setup.orchestra;
    s.stage.reported.remove(&thread);
    if setup.workflow.is_empty() {
        s.phones.workflows.remove(&thread);
    } else {
        s.phones.workflows.insert(thread, setup.workflow);
    }
    s.stage.saves.push(thread);
    if s.current == Some(thread) {
        s.setup = Setup {
            workflow: take(&mut s.setup.workflow),
            ..s.stage.threads[i].setup()
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(in crate::runtime) struct Call<'a> {
    pub phone: &'a str,
    pub id: &'a str,
    pub offer: &'a Offer,
    pub dir: &'a str,
    pub notify: &'a Notify,
}

impl PhoneWork {
    fn remember(&mut self, phone: &str, id: &str, outcome: Outcome) {
        self.results.push_back((phone.into(), id.into(), outcome));
        if self.results.len() > RESULTS {
            self.results.pop_front();
        }
    }

    pub(in crate::runtime) fn action(
        &mut self,
        s: &mut State,
        call: Call<'_>,
        action: Option<Action>,
    ) -> Option<Outcome> {
        let Call { phone, id, .. } = call;
        if !s.phones.list.iter().any(|p| p.key == phone) {
            return None;
        }
        if id.is_empty() || id.len() > MESSAGE {
            return Some(refused(mark!("Invalid action id.")));
        }
        if let Some(r) = self.results.iter().find(|r| r.0 == phone && r.1 == id) {
            return Some(r.2.clone());
        }
        if self.pending.iter().any(|p| p.phone == phone && p.id == id) {
            return None;
        }
        let result = match action {
            None => Outcome::Unknown,
            Some(a) => self.dispatch(s, call, a).unwrap_or_else(Some)?,
        };
        self.remember(phone, id, result.clone());
        Some(result)
    }

    fn dispatch(
        &mut self,
        s: &mut State,
        call: Call<'_>,
        action: Action,
    ) -> Result<Option<Outcome>, Outcome> {
        let Call {
            phone,
            id,
            dir,
            offer,
            notify,
        } = call;
        let uploads = matches!(action, Action::Start { .. } | Action::Send { .. })
            .then(|| self.uploads.remove(phone))
            .flatten()
            .unwrap_or_default();
        match action {
            Action::Answer { ask, seen, reply } => {
                let q = s
                    .stage
                    .questions
                    .iter()
                    .find(|q| self.ask_id(q) == ask)
                    .ok_or(Outcome::Gone)?;
                let card = self.card(s, q);
                if card.seen != seen {
                    return Err(Outcome::Changed);
                }
                if !card.choices.iter().any(|c| {
                    c.reply == reply
                        || matches!((&c.reply, &reply), (Reply::Send { .. }, Reply::Send { .. }))
                }) {
                    return Err(refused(COMPUTER));
                }
                return Ok(Some(answer(s, q.clone(), reply)));
            }
            Action::Stop { thread, run } => {
                if run.is_empty() || !s.stage.busy(thread) || self.run(s, thread) != run {
                    return Err(Outcome::Gone);
                }
                s.stage.stops.push(thread);
            }
            Action::Open { .. } | Action::Use { .. } if !s.settings.prefs.phones_choose => {
                return Err(refused(OFF));
            }
            Action::Project {
                ref folder,
                change: nimbeam_link::ProjectChange::Select,
            } if !projects::visible(s, folder) => return Err(Outcome::Changed),
            Action::Open { ref folder } if !folders::is_here(folder) => {
                return Err(refused(mark!("Choose a folder of the computer.")));
            }
            Action::Project {
                folder,
                change: nimbeam_link::ProjectChange::Select,
            }
            | Action::Open { folder } => {
                s.restore_project(&folder);
                let chosen = &mut s.phones.folders;
                let new = (phone.into(), folder);
                chosen.retain(|c| *c != new);
                chosen.insert(0, new);
                chosen.truncate(CHOSEN);
                self.catalogue.hurry()
            }
            Action::Project { folder, change } => projects::edit(s, &folder, change)?,
            Action::Use { agent } => {
                let agent = offer::spare(s)
                    .find(|&a| offer::spare_id(a) == agent)
                    .ok_or(Outcome::Gone)?;
                s.settings.turn(agent, true);
                s.save_settings = true;
                s.offer();
                self.catalogue.hurry()
            }
            Action::Choose { thread, setup } => choose(s, offer, thread, setup)?,
            Action::Queue {
                thread,
                ticket,
                change,
            } => queue(s, thread, ticket, change)?,
            Action::Rename { thread, title } => {
                let i = s.stage.find(thread).ok_or(Outcome::Gone)?;
                let title = title.trim();
                if title.is_empty()
                    || title.chars().count() > 200
                    || title.chars().any(char::is_control)
                    || s.timeline.renaming == Some(thread)
                {
                    return Err(refused(mark!("Check the title.")));
                }
                s.stage.threads[i].title = title.into();
                s.stage.saves.push(thread)
            }
            Action::Pin { thread, on } => {
                let i = s.stage.find(thread).ok_or(Outcome::Gone)?;
                if s.stage.threads[i].pinned != on {
                    s.stage.threads[i].pinned = on;
                    if !on {
                        s.inbox.offer(crate::Undo {
                            id: thread,
                            action: crate::PutAway::Unpinned,
                            before: Default::default(),
                        })
                    } else if s
                        .inbox
                        .undo
                        .is_some_and(|u| u.action == crate::PutAway::Unpinned)
                    {
                        s.inbox.forget(thread)
                    }
                    s.stage.saves.push(thread);
                }
            }
            Action::Archive { thread } => {
                let i = s.stage.find(thread).ok_or(Outcome::Gone)?;
                let writing = s.current == Some(thread) && s.composer.has_prompt();
                if writing
                    || s.has_thread_edits(thread)
                    || s.timeline.renaming == Some(thread)
                    || s.running_programs(Some(thread)) > 0
                    || s.stage.prompts.editing.contains_key(&thread)
                {
                    return Err(refused(mark!("Archive this thread on the computer.")));
                }
                if busy(s, &s.stage.threads[i].folder) || s.stage.busy(thread) {
                    return Err(refused(mark!("Wait for the folder to be free.")));
                }
                crate::archive_thread(s, thread);
                s.phones.workflows.remove(&thread);
            }
            Action::Fork { thread } => {
                let i = s.stage.find(thread).ok_or(Outcome::Gone)?;
                if busy(s, &s.stage.threads[i].folder) {
                    return Err(refused(WAIT));
                }
                if !ensure_entries(s, dir, i) {
                    return Err(refused(READ));
                }
                let id = next(s)?;
                let mode = s.stage.threads[i].mode.allowed(false);
                let fork = s
                    .stage
                    .fork(i, None, id, mode)
                    .filter(|t| !t.entries.is_empty())
                    .ok_or_else(|| refused(mark!("Wait for a finished reply.")))?;
                s.stage.restore(fork);
                s.stage.saves.push(id);
                return Ok(Some(Outcome::Opened(id)));
            }
            Action::Commit {
                thread, ref seen, ..
            }
            | Action::Discard {
                thread, ref seen, ..
            } => {
                let snap = self.guests.iter().filter(|g| g.key == phone);
                let mut snap = snap.filter_map(|g| g.review.as_ref()?.seen(thread, seen));
                let snap = snap.next_back().ok_or(Outcome::Changed)?;
                let live = Arc::new(());
                let login = self.login.clone();
                let worker = changes::write(s, snap, action, login, notify, Arc::downgrade(&live))?;
                s.git.thread = Some(thread);
                s.git.running = true;
                self.pending.push(Pending {
                    phone: phone.into(),
                    id: id.into(),
                    git: true,
                    worker,
                    live: Some(live),
                });
                return Ok(None);
            }
            Action::Start {
                setup,
                text,
                files,
                copy,
            } => {
                let setup = offer::validate(s, offer, &setup, None, copy)?;
                return self.prompt(s, call, None, setup, (text, files, uploads), copy);
            }
            Action::Send {
                thread,
                text,
                files,
            } => {
                let i = s.stage.find(thread).ok_or(Outcome::Gone)?;
                return self.prompt(
                    s,
                    call,
                    Some(thread),
                    s.phone_setup(i),
                    (text, files, uploads),
                    false,
                );
            }
        }
        Ok(Some(Outcome::Done))
    }

    fn prompt(
        &mut self,
        s: &mut State,
        call: Call<'_>,
        thread: Option<u64>,
        setup: Setup,
        (text, files, mut uploads): (String, Vec<String>, files::Uploads),
        copy: bool,
    ) -> Result<Option<Outcome>, Outcome> {
        let Call {
            phone,
            id,
            dir,
            notify,
            ..
        } = call;
        if text.len() > PROMPT || text.trim().is_empty() && files.is_empty() {
            return Err(refused(mark!("Check the prompt.")));
        }
        check(s, &setup)?;
        if thread.is_none() && s.skipped.folder {
            return Err(refused(crate::UNREADABLE_FOLDER));
        }
        if copy && (s.git.busy() || s.git.first.is_some()) {
            return Err(refused(WAIT));
        }
        let prompt = Prompt {
            text: text.trim().into(),
            files: vec![],
            from: None,
        };
        let task = Submission {
            thread,
            setup,
            prompt,
            copy: None,
        };
        if self.pending.iter().any(|p| p.phone == phone) {
            return Err(refused(mark!("Wait for the previous action.")));
        }
        if thread.is_some() && files.is_empty() {
            task.submit(s, dir)?;
            return Ok(Some(Outcome::Done));
        }
        let pictures = uploads.take(&files)?;
        let dir = dir.to_owned();
        let live = Arc::new(());
        let weak = Arc::downgrade(&live);
        let login = self.login.clone();
        let prepare = move || task.prepare(dir, pictures, copy, login.as_deref(), weak);
        let worker = Worker::start(notify, prepare)
            .map_err(|_| refused(mark!("Could not prepare the prompt.")))?;
        if copy {
            s.git.running = true
        }
        self.pending.push(Pending {
            phone: phone.into(),
            id: id.into(),
            git: copy,
            worker,
            live: Some(live),
        });
        Ok(None)
    }

    pub(super) fn revoke(&mut self, phone: &str) {
        for job in &mut self.pending {
            if job.phone == phone {
                job.live = None
            }
        }
    }

    /// Removes the copy of a task that did not start.
    fn remove_copy(&self, copy: Worktree) {
        let login = self.login.clone();
        let _ = std::thread::Builder::new().spawn(move || {
            let origin = copy.origin.clone();
            let _ = changes::git(&origin, GitWork::Remove(copy), login.as_deref());
        });
    }

    /// Waits for the Git work of phones before Nimbeam quits.
    pub fn finish(&mut self, s: &mut State, dir: &str) {
        self.complete(s, dir);
        while self.pending.iter().any(|p| p.git) {
            nimbeam_core::hang_up_stalled();
            std::thread::sleep(std::time::Duration::from_millis(50));
            self.complete(s, dir)
        }
    }

    pub(super) fn complete(&mut self, s: &mut State, dir: &str) {
        for pending in take(&mut self.pending) {
            let Some(done) = finished(&pending.worker) else {
                self.pending.push(pending);
                continue;
            };
            let Pending {
                phone,
                id,
                git,
                live,
                ..
            } = pending;
            if git {
                s.git.running = false;
                s.git.thread = None;
                for guest in &mut self.guests {
                    if let Some(review) = &mut guest.review {
                        review.refresh()
                    }
                }
            }
            let gone = live.is_none() || !s.phones.list.iter().any(|p| p.key == phone);
            let outcome = match done {
                Ok(Ok(Some(task))) => {
                    let copy = task.copy.clone();
                    let sent = if gone {
                        Err(Outcome::Gone)
                    } else {
                        task.submit(s, dir)
                    };
                    match sent {
                        Ok(Some(id)) => Outcome::Opened(id),
                        Ok(None) => Outcome::Done,
                        Err(e) => {
                            let used = |copy: &Worktree| {
                                let copies = s.stage.threads.iter().flat_map(|t| &t.worktree);
                                copies.into_iter().any(|own| own.path == copy.path)
                            };
                            if let Some(copy) = copy.filter(|copy| !used(copy)) {
                                self.remove_copy(copy)
                            }
                            e
                        }
                    }
                }
                Ok(Ok(None)) => Outcome::Done,
                Ok(Err(e)) => e,
                Err(_) => refused(mark!("The work stopped.")),
            };
            if gone {
                continue;
            }
            self.remember(&phone, &id, outcome.clone());
            for guest in self.guests.iter().filter(|g| g.key == phone) {
                guest.link.send(&Update::Result {
                    id: id.clone(),
                    outcome: outcome.clone(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_a_plan_leaves_the_open_thread_and_its_draft_alone() {
        let mut s = crate::state::test_helper::sample();
        s.now_ms = 42;
        s.composer.show("Still writing");
        s.review.open = true;
        s.review.message = "In progress".into();
        s.focus = Some(crate::Focus::Composer);
        let desktop = s.setup.clone();
        let setup = Setup {
            conductor: nimbeam_core::Agent::OpenCode,
            mode: nimbeam_core::Mode::ReadOnly,
            folder: "/project".into(),
            ..Setup::default()
        };
        s.stage.available.push(setup.lead());
        s.settings.projects.push(nimbeam_core::Project {
            folder: setup.folder.clone(),
            instructions: "Read first".into(),
            ..Default::default()
        });
        let prompt = crate::state::test_helper::prompt("Check the project");
        let task = Submission {
            thread: None,
            setup,
            prompt: prompt.clone(),
            copy: None,
        };
        assert_eq!(task.submit(&mut s, ""), Ok(Some(42)));
        assert_eq!(s.stage.plans.get(&42), Some(&prompt));
        assert_eq!(s.stage.instructions["/project"], "Read first");
        assert_eq!(s.current, Some(7));
        assert_eq!(s.setup, desktop);
        assert_eq!(s.composer.field, "Still writing");
        assert!(s.review.open && s.review.message == "In progress");
        assert_eq!(s.focus, Some(crate::Focus::Composer));
    }

    #[test]
    fn a_pending_action_keeps_its_id_until_the_worker_finishes() {
        let mut s = crate::state::test_helper::sample();
        let phone = "phone";
        s.phones.list.push(PairedPhone {
            key: phone.into(),
            ..Default::default()
        });
        let mut work = PhoneWork::default();
        let notify: Notify = Arc::new(|| {});
        let call = Call {
            phone,
            id: "1",
            offer: &Offer::default(),
            dir: "",
            notify: &notify,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        s.git.running = true;
        s.git.thread = Some(7);
        work.pending.push(Pending {
            phone: phone.into(),
            id: call.id.into(),
            git: true,
            worker: Worker(rx),
            live: Some(Arc::new(())),
        });
        work.complete(&mut s, "");
        assert!(s.git.busy());
        assert_eq!(work.action(&mut s, call, None), None);
        let pin = Action::Pin {
            thread: 7,
            on: true,
        };
        assert_eq!(work.action(&mut s, call, Some(pin.clone())), None);
        assert!(tx.send(Err(Outcome::Changed)).is_ok());
        work.complete(&mut s, "");
        assert!(!s.git.busy() && s.git.thread.is_none());
        assert_eq!(work.action(&mut s, call, None), Some(Outcome::Changed));
        assert_eq!(work.action(&mut s, call, Some(pin)), Some(Outcome::Changed));
        assert!(!s.stage.threads[0].pinned);
    }

    #[test]
    fn a_prompt_cannot_take_another_phones_picture() {
        let mut s = crate::state::test_helper::sample();
        s.phones.list.push(PairedPhone {
            key: "other".into(),
            ..Default::default()
        });
        let mut work = PhoneWork::default();
        let files = vec!["image".to_string()];
        work.uploads
            .entry("owner".into())
            .or_default()
            .add(files[0].clone(), "/9j/", true);
        let notify: Notify = Arc::new(|| {});
        let call = Call {
            phone: "other",
            id: "1",
            offer: &Offer::default(),
            dir: "",
            notify: &notify,
        };
        let send = Action::Send {
            thread: 7,
            text: String::new(),
            files: files.clone(),
        };
        assert!(matches!(
            work.action(&mut s, call, Some(send)),
            Some(Outcome::Refused(_))
        ));
        assert_eq!(
            work.uploads.get_mut("owner").unwrap().take(&files).unwrap(),
            [vec![255, 216, 255]]
        );
        assert!(s.stage.jobs.is_empty());
    }
}
