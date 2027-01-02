use crate::*;
use nimbeam_core::{
    CheckResult, GitError, PullBranch, PullText, PullWatch, create_pull, headline, look_up_pull,
};
use nimbeam_locale::{mark, t, tr};
use std::sync::mpsc::TryRecvError;

const ASKING: &str = mark!("Asking GitHub");
const NO_ANSWER: &str = mark!("Could not ask GitHub.");
const PULL_NS: u64 = 30_000_000_000;

pub enum PullMsg {
    New,
    Checks,
    Visit(String),
    Fix,
    /// Hands what is new about the watched pull request to the agent, or puts it aside.
    Hand(bool),
    Title(String),
    Body(String),
    Base(String),
    Draft(bool),
    Create,
}

#[derive(Default)]
pub struct PullState {
    pub found: Option<(PullPlace, PullBranch)>,
    pub checks: bool,
    pub form: Option<PullForm>,
    pub creating: bool,
    /// Whether the dialog opens with the next answer.
    asked: bool,
    /// What the last question was about.
    place: Option<PullPlace>,
    /// Whether checks that are not listed yet are looked for once more.
    fresh: bool,
    due_ns: u64,
    pending: Option<(PullBranch, PullText)>,
    /// The thread from which the pull request is created.
    creator: Option<u64>,
    pub watches: PullWatches,
}

/// The state of a folder that a question to GitHub was about.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PullPlace {
    pub folder: String,
    pub branch: String,
    pub head: String,
    pub ahead: u64,
}

#[derive(Default)]
pub struct PullForm {
    pub open: bool,
    pub branch: PullBranch,
    pub text: PullText,
    pub error: String,
    pub edited: bool,
}

pub enum PullReply {
    Found(PullPlace, Result<Box<PullBranch>, GitError>),
    Created(Result<(), GitError>),
}

impl PullState {
    pub fn dialog(&self) -> Option<&PullForm> {
        self.form.as_ref().filter(|f| f.open)
    }
    pub fn dismiss(&mut self) {
        self.checks = false;
        self.asked = false;
        if let Some(form) = &mut self.form {
            form.open = false
        }
    }
}

impl State {
    /// What is known about the branch shown in Changes.
    pub fn pull_branch(&self) -> Option<&PullBranch> {
        let (place, branch) = self.pull.found.as_ref()?;
        let report = &self.review.report;
        (self.review.open
            && self.review_folder(self.at()?) == place.folder
            && (!report.tracked || report.branch == place.branch))
            .then_some(branch)
    }
}

pub fn update_pull(s: &mut State, msg: PullMsg) {
    match msg {
        PullMsg::New => return ask_pull(s),
        PullMsg::Checks => return s.pull.checks = !s.pull.checks,
        PullMsg::Visit(url) => {
            s.pull.checks = false;
            s.reading.open = Some(Destination::Link(url));
            return;
        }
        PullMsg::Fix => return ask_for_fix(s),
        PullMsg::Hand(over) => return hand(s, over),
        _ => {}
    }
    let creating = s.pull.creating;
    let busy = s.git.busy();
    let Some(form) = s.pull.form.as_mut().filter(|f| f.open && !creating) else {
        return;
    };
    form.edited = true;
    match msg {
        PullMsg::Title(text) => form.text.title = text,
        PullMsg::Body(text) => form.text.body = text,
        PullMsg::Base(text) => form.text.base = text,
        PullMsg::Draft(on) => form.text.draft = on,
        PullMsg::Create if busy => form.error = t!("Wait for Git to finish in this folder.").into(),
        PullMsg::Create if form.ready() => {
            form.error.clear();
            s.pull.creating = true;
            s.pull.creator = s.current;
            s.pull.pending = Some((form.branch.clone(), form.text.clone()))
        }
        _ => {}
    }
}

impl PullForm {
    pub fn ready(&self) -> bool {
        !self.text.title.trim().is_empty() && !self.text.base.trim().is_empty()
    }
}

/// Opens the dialog, after a question to GitHub when the last answer is out of date.
fn ask_pull(s: &mut State) {
    if s.pull.creating {
        s.notice = t!("The pull request is being created.").into();
        return;
    }
    if s.at().is_none() {
        return;
    }
    s.in_settings = false;
    if !s.review.open {
        s.review.toggle()
    }
    let report = &s.review.report;
    if let Some((place, branch)) = &s.pull.found
        && report.tracked
        && s.pull_branch().is_some()
        && s.pull.place.as_ref() == Some(place)
        && place.head == report.head
    {
        let branch = branch.clone();
        return open_form(s, branch);
    }
    s.pull.place = None;
    s.pull.asked = true;
    s.notice = tr(ASKING).into()
}

fn open_form(s: &mut State, branch: PullBranch) {
    if let Some(reason) = branch.refusal() {
        s.notice = reason;
        return;
    }
    let Some(i) = s.at() else { return };
    let kept =
        s.pull.form.take().filter(|f| {
            f.edited && f.branch.root == branch.root && f.branch.branch == branch.branch
        });
    let mut form = kept.unwrap_or_else(|| PullForm {
        text: first_text(&s.stage.threads[i].title, &branch),
        ..PullForm::default()
    });
    form.open = true;
    form.error.clear();
    form.branch = branch;
    s.pull.checks = false;
    s.pull.form = Some(form);
    s.focus(Focus::Menu("pull_title"))
}

fn first_text(thread: &str, branch: &PullBranch) -> PullText {
    let (title, body) = match branch.commits.as_slice() {
        [only] => {
            let (subject, body) = only.split_once('\n').unwrap_or((only, ""));
            (subject.trim().to_owned(), body.trim().to_owned())
        }
        commits => {
            let subjects: Vec<_> = commits
                .iter()
                .map(|c| format!("- {}", c.lines().next().unwrap_or_default()))
                .collect();
            (headline(thread, 72), subjects.join("\n"))
        }
    };
    PullText {
        title,
        body,
        base: branch.base.clone(),
        draft: false,
    }
}

fn ask_for_fix(s: &mut State) {
    s.pull.checks = false;
    let Some(pull) = s.pull_branch().and_then(|b| b.pull.as_ref()) else {
        return;
    };
    let mut text = format!("Fix the failed checks of pull request #{}:\n", pull.number);
    for check in &pull.checks {
        if check.result == CheckResult::Failed {
            text += &format!("- {} {}\n", check.name, check.link)
        }
    }
    fill_prompt(s, text.trim_end());
}

fn fill_prompt(s: &mut State, text: &str) -> bool {
    if !s.composer.text().is_empty() {
        s.notice = t!("Clear the prompt first.").into();
        return false;
    }
    s.composer.insert(text);
    s.focus(Focus::Composer);
    true
}

fn hand(s: &mut State, over: bool) {
    let Some(request) = s.pull_news().map(PullWatch::request) else {
        return;
    };
    if over && !fill_prompt(s, &request) {
        return;
    }
    if let Some(i) = s.at()
        && let Some(watch) = &mut s.stage.threads[i].pull
    {
        watch.checks.clear();
        watch.comments.clear();
        if over {
            watch.handed = 0
        }
        s.stage.saves.push(s.stage.threads[i].id)
    }
}

fn answered(s: &mut State, reply: PullReply, now: u64) {
    match reply {
        PullReply::Created(Ok(())) => {
            s.pull.creating = false;
            if let Some(id) = s.pull.creator.take() {
                if let Some(i) = s.stage.find(id) {
                    s.stage.threads[i].pull = None
                }
                if let Some(form) = &s.pull.form {
                    let root = form.branch.root.clone();
                    s.pull.watches.created.insert(id, root);
                }
                s.pull.watches.new.push((id, 0))
            }
            s.pull.form = None;
            s.pull.found = None;
            s.pull.place = None;
            s.review.wanted |= s.review.open
        }
        PullReply::Created(Err(e)) => {
            s.pull.creating = false;
            s.pull.place = None;
            s.review.wanted |= s.review.open;
            if let Some(repository) = e.untrusted() {
                s.git.ask_trust(repository.clone())
            }
            if let Some(form) = &mut s.pull.form {
                form.error = e.to_string();
                if !form.open {
                    s.notice = form.error.clone()
                }
            }
        }
        PullReply::Found(place, result) => {
            if s.pull.place.as_ref() != Some(&place) {
                return;
            }
            let asked = std::mem::take(&mut s.pull.asked);
            if asked && s.notice == tr(ASKING) {
                s.notice.clear()
            }
            let here = s.at().is_some_and(|i| s.review_folder(i) == place.folder);
            let asked = asked && here;
            s.pull.due_ns = 0;
            match result {
                Ok(branch) => {
                    if let Some(i) = s.at()
                        && s.review_folder(i) == place.folder
                    {
                        s.watch_pull(s.stage.threads[i].id, &branch, false)
                    }
                    // The dialog goes on with the branch as it is after an error.
                    if let Some(form) = &mut s.pull.form
                        && !form.error.is_empty()
                        && !s.pull.creating
                        && form.branch.root == branch.root
                        && form.branch.branch == branch.branch
                    {
                        form.branch = (*branch).clone()
                    }
                    s.pull.found = Some((place, (*branch).clone()));
                    if asked {
                        open_form(s, *branch)
                    }
                }
                Err(e) => {
                    if asked {
                        s.notice = e.to_string()
                    }
                    s.pull.found.take_if(|f| f.0 != place);
                }
            }
            let fresh = std::mem::take(&mut s.pull.fresh);
            if let Some(pull) = s.pull.found.as_ref().and_then(|f| f.1.pull.as_ref()) {
                let running = pull.checks.iter().any(|c| c.result == CheckResult::Running);
                if running || pull.checks.is_empty() && fresh {
                    s.pull.due_ns = now + PULL_NS
                }
            }
        }
    }
}

/// Takes in the answers about pull requests and asks the next question. Returns when to ask again.
pub fn pull_work(
    s: &mut State,
    job: &mut Option<Worker<PullReply>>,
    notify: &Notify,
    path: Option<&str>,
    now: u64,
) -> Option<u64> {
    if let Some(worker) = job {
        match worker.result() {
            Err(TryRecvError::Empty) => return None,
            Ok(reply) => answered(s, reply, now),
            Err(TryRecvError::Disconnected) => {
                s.pull.creating = false;
                s.pull.asked = false;
                s.notice = tr(NO_ANSWER).into()
            }
        }
        *job = None
    }
    if s.finding {
        return None;
    }
    let path = path.map(str::to_owned);
    if let Some((branch, text)) = s.pull.pending.take() {
        *job = Worker::start(notify, move || {
            PullReply::Created(create_pull(&branch, &text, path.as_deref()))
        })
        .ok();
        if job.is_none() {
            s.pull.creating = false;
            s.notice = tr(NO_ANSWER).into()
        }
        return None;
    }
    if !s.review.open {
        s.pull.place = None;
        s.pull.asked = false;
        s.pull.checks = false;
        return None;
    }
    let i = s.at()?;
    let report = &s.review.report;
    if !report.tracked {
        if s.pull.asked && !s.review.loading && !s.review.wanted {
            s.pull.asked = false;
            if !s.review.failed {
                s.notice = t!("This folder is not a Git repository.").into()
            }
        }
        return None;
    }
    let place = PullPlace {
        folder: s.review_folder(i),
        branch: report.branch.clone(),
        head: report.head.clone(),
        ahead: report.ahead,
    };
    if s.pull.place.as_ref() == Some(&place) {
        let seen = s.front && !s.in_settings && window_visible();
        let due = Some(s.pull.due_ns).filter(|&at| at > 0 && seen)?;
        if now < due {
            return Some(due);
        }
    } else {
        s.pull.fresh = true
    }
    s.pull.due_ns = 0;
    s.pull.place = Some(place.clone());
    *job = Worker::start(notify, move || {
        let found = look_up_pull(&place.folder, path.as_deref());
        PullReply::Found(place, found.map(Box::new))
    })
    .ok();
    if job.is_none() && std::mem::take(&mut s.pull.asked) {
        s.notice = tr(NO_ANSWER).into()
    }
    None
}
