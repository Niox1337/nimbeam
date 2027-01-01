use super::*;
use nimbeam_core::{Project, ProjectCommand, SetupError, SetupRun, run_setup};
use std::borrow::Cow;

pub enum ProjectMsg {
    Open(String),
    Edit(Box<Project>),
    Add,
    AddStart,
    Page(String, ProjectsMsg),
    Menu(ProjectMenu),
    Save,
    Cancel,
    Run(u64, ProjectCommand),
    /// Ends the setup of a copy.
    Stop(u64),
    /// Sends what waits for a setup that has failed.
    Send(u64),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProjectMenu {
    Agent,
    Account,
    Mode,
    Commands,
}

#[derive(Default)]
pub struct ProjectState {
    pub draft: Option<Project>,
    original: Option<Project>,
    pub page: Projects,
    pub menu: Option<ProjectMenu>,
    /// Commands to run in the terminal of a thread.
    pub runs: Vec<(u64, ProjectCommand)>,
    /// Whether the user has chosen the agent, model or mode of the new thread.
    pub chosen: bool,
    /// Whether the mode of the new thread is the one the user has chosen for this project.
    pub mode_chosen: bool,
    pub copies: Vec<CopySetup>,
}

/// The setup of a new copy, which holds back the first prompt or cue of its thread.
pub struct CopySetup {
    pub thread: u64,
    pub command: String,
    pub origin: String,
    /// The held cue and the trigger it gets back after a failure.
    pub cue: Option<(u64, Trigger)>,
    pub step: SetupStep,
}

#[derive(Debug, PartialEq)]
pub enum SetupStep {
    New,
    Running,
    Done,
    Failed(SetupError),
}

impl ProjectState {
    /// Whether the copy of a thread is being set up.
    pub fn preparing(&self, thread: u64) -> bool {
        self.copies
            .iter()
            .any(|c| c.thread == thread && matches!(c.step, SetupStep::New | SetupStep::Running))
    }

    /// Whether the user has to decide about a setup that did not succeed.
    pub fn failed(&self, thread: u64) -> bool {
        self.copies
            .iter()
            .any(|c| c.thread == thread && matches!(c.step, SetupStep::Failed(_)))
    }
}

/// The name the user gave the project of a folder, or the name of the folder.
/// The name of a folder on a host is followed by the host.
pub fn project_name<'a>(settings: &'a Settings, path: &'a str) -> Cow<'a, str> {
    let name = settings.project(path).map(|p| p.name.as_str());
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        return name.into();
    }
    let name = folder_name(path);
    match nimbeam_core::host_of(path) {
        Some(host) => t!("{name} on {host}", name, host = host.display_name()).into(),
        None => name.into(),
    }
}

/// The thread in which Pi can be set up, with the command that does it.
pub fn pi_config(s: &State) -> Option<(u64, ProjectCommand)> {
    let t = &s.stage.threads[s.at()?];
    let command = ProjectCommand {
        command: "pi config".into(),
        ..ProjectCommand::default()
    };
    (t.conductor == nimbeam_core::Agent::Pi && !t.folder.is_empty()).then_some((t.id, command))
}

pub fn command_name(c: &ProjectCommand) -> &str {
    if c.name.is_empty() {
        &c.command
    } else {
        &c.name
    }
}

impl State {
    /// The checklist stays live while the dialog edits the other fields.
    fn stored_project(&self, folder: &str) -> Project {
        let mut draft = self.settings.project(folder).cloned().unwrap_or(Project {
            folder: folder.into(),
            ..Project::default()
        });
        draft.roadmap.clear();
        draft
    }

    /// Whether the open project dialog holds something that is not saved.
    pub fn project_changed(&self) -> bool {
        self.project.draft != self.project.original
    }

    pub fn refresh_project_draft(&mut self) {
        let (Some(draft), Some(original)) =
            (self.project.draft.take(), self.project.original.take())
        else {
            return;
        };
        let mut next = self.stored_project(&draft.folder);
        self.project.original = Some(next.clone());
        apply_edits(&mut next, original, draft);
        self.project.draft = Some(next);
    }

    pub fn project_edit_conflicts(&self, next: &Settings) -> bool {
        let empty = Project::default();
        if let Some(edit) = &self.project.page.edit {
            let old = self.settings.project(&edit.folder).unwrap_or(&empty);
            let new = next.project(&edit.folder).unwrap_or(&empty);
            match &edit.row {
                None if old.description != new.description => return true,
                Some(text)
                    if old.roadmap.iter().any(|r| r.text == *text)
                        && !new.roadmap.iter().any(|r| r.text == *text) =>
                {
                    return true;
                }
                _ => {}
            }
        }
        let (Some(draft), Some(original)) = (&self.project.draft, &self.project.original) else {
            return false;
        };
        let old = self.settings.project(&draft.folder).unwrap_or(&empty);
        let new = next.project(&draft.folder).unwrap_or(&empty);
        (old.description != new.description && draft.description != original.description)
            || (old.name != new.name && draft.name != original.name)
            || (old.instructions != new.instructions && draft.instructions != original.instructions)
            || (old.commands != new.commands && draft.commands != original.commands)
            || (old.start != new.start && draft.start != original.start)
            || (old.setup != new.setup && draft.setup != original.setup)
    }

    /// Gives a new thread the mode of the settings or its project.
    pub fn usual_mode(&mut self) {
        self.project.mode_chosen = false;
        self.project_defaults()
    }

    /// Gives a new thread the agent and mode of its project where the user has not chosen.
    pub fn project_defaults(&mut self) {
        if !self.project.mode_chosen {
            self.setup.mode = self.settings.mode_for(&self.setup.folder)
        }
        let Some(p) = self.settings.project(&self.setup.folder) else {
            return;
        };
        if let Some(agent) = p.agent
            && !self.project.chosen
            && self.stage.reaches(agent, &self.setup.folder)
            && let Some(account) = p
                .account
                .or_else(|| self.stage.account_of(agent, self.setup.account))
        {
            self.setup.choose(Member { agent, account });
            default_model(self)
        }
    }

    /// Changes from the defaults of one project to those of another where the user has not chosen.
    pub fn switch_defaults(&mut self, before: Option<Project>) {
        if self.current.is_some() {
            return;
        }
        if before.is_some_and(|p| p.agent.is_some() || p.mode.is_some()) && !self.project.chosen {
            self.lead_with_most_used()
        }
        // An agent the user has chosen may be missing on the computer of this project.
        let lead = self.setup.conductor;
        if !self.stage.reaches(lead, &self.setup.folder) {
            self.project.chosen = false;
            self.lead_with_most_used()
        }
        self.project_defaults();
        self.keep_own_account()
    }

    /// Gives the agent of the new thread the account its project has set for it.
    pub fn keep_own_account(&mut self) {
        let project = self.settings.project(&self.setup.folder);
        let own = project.and_then(Project::member);
        if let Some(m) = own.filter(|m| m.agent == self.setup.conductor) {
            self.setup.account = m.account
        }
    }

    /// Takes a project for the new thread. Its mode replaces a chosen one that allows more.
    pub fn enter_project(&mut self, folder: &str) {
        let before = self.settings.project(&self.setup.folder).cloned();
        self.setup.folder = folder.into();
        let own = self.settings.project(folder).and_then(|p| p.mode);
        if own.is_some_and(|mode| {
            (mode.allowed(self.stage.allow_bypass) as u8) < self.setup.mode as u8
        }) {
            self.project.mode_chosen = false
        }
        self.switch_defaults(before)
    }

    /// The setup command for a new copy of a folder.
    pub fn setup_command(&self, folder: &str) -> Option<String> {
        self.settings
            .project(folder)
            .map(|p| p.setup.clone())
            .filter(|command| !command.is_empty())
    }

    /// Creates the thread of a new copy with its first prompt queued until the setup has ended.
    pub fn hold_first(
        &mut self,
        id: u64,
        prompt: Prompt,
        setup: Setup,
        origin: &str,
        command: String,
    ) {
        let mut t = Thread::new(id, headline(&prompt.request(), 60), setup.clone());
        t.queue.push(Queued {
            id,
            prompt,
            setup,
            cue: false,
        });
        self.stage.restore(t);
        self.stage.saves.push(id);
        self.project.copies.push(CopySetup {
            thread: id,
            command,
            origin: origin.into(),
            cue: None,
            step: SetupStep::New,
        })
    }

    /// Queues a prompt behind what already waits for the setup of a copy.
    pub fn hold_next(&mut self, i: usize, prompt: Prompt, setup: Setup) -> Option<u64> {
        if prompt.request().is_empty() || !self.stage.available.contains(&setup.lead()) {
            return None;
        }
        let t = &mut self.stage.threads[i];
        let after = t.queue.iter().map(|item| item.id + 1).max().unwrap_or(0);
        let id = self.now_ms.max(t.next_ticket).max(after);
        t.next_ticket = id + 1;
        t.queue.push(Queued {
            id,
            prompt,
            setup,
            cue: false,
        });
        self.stage.saves.push(t.id);
        Some(t.id)
    }
}

fn apply_edits(project: &mut Project, old: Project, draft: Project) {
    fn apply<T: PartialEq>(field: &mut T, old: T, new: T) {
        if old != new {
            *field = new
        }
    }
    apply(&mut project.name, old.name, draft.name);
    apply(&mut project.icon, old.icon, draft.icon);
    apply(&mut project.description, old.description, draft.description);
    apply(
        &mut project.instructions,
        old.instructions,
        draft.instructions,
    );
    apply(&mut project.commands, old.commands, draft.commands);
    apply(&mut project.start, old.start, draft.start);
    apply(&mut project.setup, old.setup, draft.setup);
    apply(&mut project.mode, old.mode, draft.mode);
    if (old.agent, old.account) != (draft.agent, draft.account) {
        (project.agent, project.account) = (draft.agent, draft.account)
    }
}

pub fn update_project(s: &mut State, msg: ProjectMsg) {
    let p = &mut s.project;
    if !matches!(msg, ProjectMsg::Menu(_)) {
        p.menu = None
    }
    match msg {
        ProjectMsg::Page(folder, msg) => update_projects(s, folder, msg),
        ProjectMsg::AddStart => {
            if let Some(draft) = &mut p.draft {
                draft.start.push(String::new());
                let at = draft.start.len() - 1;
                s.focus(Focus::Row("start", at))
            }
        }
        ProjectMsg::Open(folder) => {
            keep_project_edit(s, 0, true);
            s.reading.menu = false;
            if !folder.is_empty() {
                s.project.draft = Some(s.stored_project(&folder));
                s.project.original.clone_from(&s.project.draft);
                s.focus(Focus::Menu("project"))
            }
        }
        ProjectMsg::Edit(changed) => {
            if p.draft.is_some() {
                p.draft = Some(*changed)
            }
        }
        ProjectMsg::Add => {
            if let Some(draft) = &mut p.draft {
                draft.commands.push(ProjectCommand::default());
                let at = draft.commands.len() - 1;
                s.focus(Focus::Row("command", at))
            }
        }
        ProjectMsg::Menu(menu) => {
            p.menu = Some(menu);
            if menu == ProjectMenu::Commands {
                s.results.wanted = true
            } else {
                s.focus(Focus::Menu("project_choice"))
            }
        }
        ProjectMsg::Save => {
            let (Some(mut draft), Some(old)) = (p.draft.take(), p.original.take()) else {
                return;
            };
            for text in [&mut draft.name, &mut draft.instructions, &mut draft.setup] {
                *text = text.trim().into()
            }
            for c in &mut draft.commands {
                c.name = c.name.trim().into();
                c.command = c.command.trim().into()
            }
            draft.commands.retain(|c| !c.command.is_empty());
            let before = s.settings.project(&draft.folder).cloned();
            let here = s.setup.folder == draft.folder;
            draft.start.retain_mut(|line| {
                *line = line.trim().into();
                !line.is_empty()
            });
            let project = project_mut(&mut s.settings, &draft.folder);
            draft.mode = draft.mode.map(|mode| mode.allowed(s.stage.allow_bypass));
            apply_edits(project, old, draft);
            s.save_settings = true;
            if here {
                s.switch_defaults(before)
            }
            s.focus(Focus::Composer)
        }
        ProjectMsg::Cancel => {
            p.draft = None;
            p.original = None;
            s.focus(Focus::Composer)
        }
        ProjectMsg::Run(thread, command) => {
            if s.stage.find(thread).is_some() {
                p.runs.push((thread, command));
                s.choosing = false;
                if s.terminals.insert(thread) {
                    s.focus(Focus::Menu("terminal"))
                }
            }
        }
        ProjectMsg::Stop(thread) => {
            let reason = t!("Stopped").into();
            let output = String::new();
            setup_ended(s, thread, Err(SetupError { reason, output }))
        }
        ProjectMsg::Send(thread) => send_held(s, thread),
    }
}

/// Notes the end of a setup. A failed one keeps the prompt or cue until the user decides.
fn setup_ended(s: &mut State, thread: u64, result: Result<(), SetupError>) {
    let Some(c) = s.project.copies.iter_mut().find(|c| c.thread == thread) else {
        return;
    };
    c.step = match result {
        Ok(()) => SetupStep::Done,
        Err(error) => {
            if !matches!(c.step, SetupStep::Failed(_))
                && let Some((id, trigger)) = &mut c.cue
                && let Some(i) = s.stage.find(thread)
                && let Some(cue) = s.stage.threads[i].cues.iter_mut().find(|c| c.id == *id)
            {
                std::mem::swap(trigger, &mut cue.trigger);
                s.stage.saves.push(thread)
            }
            s.stage.news.push((thread, News::Failed));
            let empty = |i: usize| s.stage.threads[i].queue.is_empty();
            if c.cue.is_none() && s.stage.find(thread).is_some_and(empty) {
                s.notice = format!("{}: {}", t!("Setup did not finish"), error.reason)
            }
            SetupStep::Failed(error)
        }
    }
}

/// Sends the first prompt of a copy or gives its cue the trigger back.
fn send_held(s: &mut State, thread: u64) {
    let Some(k) = s.project.copies.iter().position(|c| c.thread == thread) else {
        return;
    };
    let Some(i) = s.stage.find(thread) else {
        return;
    };
    let t = &mut s.stage.threads[i];
    if let Some((id, trigger)) = s.project.copies[k].cue {
        if s.project.copies[k].step != SetupStep::Done
            && let Some(c) = t.cues.iter_mut().find(|c| c.id == id)
        {
            c.trigger = trigger;
            s.stage.saves.push(thread)
        }
        let own = t.cues.iter().find(|c| c.id == id).map(|c| c.trigger);
        let late = match own {
            Some(Trigger::Instant(at)) => s.now_ms.checked_sub(at),
            Some(Trigger::Local(at)) => cue_local(s.now_ms).checked_sub(at),
            _ => None,
        };
        // A cue that is about to run goes before the prompts that came during the setup.
        if late.is_none_or(|ms| ms >= 600_000) {
            s.stage.send_next(i);
        }
    } else if let Some(first) = t.queue.first() {
        if s.stage.prompts.editing.get(&thread) == Some(&first.id) {
            return;
        }
        if !s.stage.send_next(i) {
            s.notice = t!("The queued agent is unavailable.").into()
        } else if s.current == Some(thread) {
            s.to_end = true
        }
    }
    s.project.copies.remove(k);
}

/// Whether a setup still has a prompt or cue to hold back.
fn holds(stage: &Stage, c: &CopySetup) -> bool {
    let Some(i) = stage.find(c.thread) else {
        return false;
    };
    let t = &stage.threads[i];
    match (&c.step, c.cue) {
        (SetupStep::Failed(_), Some((id, _))) => t.cues.iter().any(|c| c.id == id),
        (SetupStep::Failed(_), None) => !t.queue.is_empty() && !stage.busy(t.id),
        _ => true,
    }
}

/// Runs the setup commands of new copies and sends what waited for them.
pub fn setup_work(s: &mut State, runs: &mut Vec<(u64, SetupRun)>, wake: &Wake) {
    let State { project, stage, .. } = s;
    project.copies.retain(|c| holds(stage, c));
    runs.retain(|(id, _)| project.preparing(*id));
    let mut ended = vec![];
    for c in &mut project.copies {
        if c.step == SetupStep::New
            && let Some(i) = stage.find(c.thread)
        {
            c.step = SetupStep::Running;
            match run_setup(&c.command, &stage.threads[i].folder, &c.origin, wake) {
                Ok(run) => runs.push((c.thread, run)),
                Err(e) => ended.push((
                    c.thread,
                    Err(SetupError {
                        reason: t!("The shell could not be started").into(),
                        output: e.to_string(),
                    }),
                )),
            }
        }
    }
    runs.retain_mut(|(id, run)| match run.poll() {
        Some(result) => {
            ended.push((*id, result));
            false
        }
        None => true,
    });
    for (thread, result) in ended {
        setup_ended(s, thread, result)
    }
    let done = |c: &CopySetup| (c.step == SetupStep::Done).then_some(c.thread);
    for thread in s.project.copies.iter().filter_map(done).collect::<Vec<_>>() {
        send_held(s, thread)
    }
}

/// Runs the setup command of the project in the copies of a workflow.
pub fn step_setups(s: &mut State, runs: &mut Vec<((u64, usize), SetupRun)>, wake: &Wake) {
    let waits = |&(thread, part): &(u64, usize)| {
        let mut all = s.stage.preparations.iter();
        all.any(|w| w.thread == thread && w.part == Some(part))
    };
    runs.retain(|(at, _)| waits(at));
    let mut ended = vec![];
    for (thread, part, folder) in s.stage.next_setups() {
        let Some(i) = s.stage.find(thread) else {
            continue;
        };
        let origin = s.stage.threads[i].home().to_owned();
        let Some(command) = s.setup_command(&origin) else {
            ended.push(((thread, part), Ok(())));
            continue;
        };
        match run_setup(&command, &folder, &origin, wake) {
            Ok(run) => runs.push(((thread, part), run)),
            Err(e) => ended.push((
                (thread, part),
                Err(format!("{}\n{e}", t!("The shell could not be started"))),
            )),
        }
    }
    runs.retain_mut(|(at, run)| match run.poll() {
        Some(result) => {
            let failed = |e: SetupError| {
                let text = t!("The setup of the copy failed. {reason}", reason = e.reason);
                format!("{text}\n\n{}", e.output)
            };
            ended.push((*at, result.map_err(failed)));
            false
        }
        None => true,
    });
    for ((thread, part), result) in ended {
        s.stage.copy_ready(thread, part, result)
    }
}
