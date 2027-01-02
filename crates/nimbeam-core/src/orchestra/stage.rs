use crate::*;
use nimbeam_locale::{t, tr};
use std::collections::{HashMap, HashSet};

/// Every thread and running agent, without anything the interface adds.
/// `jobs`, `stops` and `deliveries` are taken by the engine, `saves` and `archives` by the store.
#[derive(Default)]
pub struct Stage {
    /// The tools that agents may use without a question, by thread.
    pub allowed: HashMap<u64, HashSet<(Agent, String)>>,
    pub allow_bypass: bool,
    pub reported: HashMap<u64, ReportedMode>,
    pub plans: HashMap<u64, Prompt>,
    pub plan_results: Vec<(u64, Prompt, String)>,
    pub threads: Vec<Thread>,
    pub usage: Usage,
    pub available: Vec<Member>,
    /// Whether the user is signed in, by `Member.key`, as far as it is known.
    pub signed: HashMap<u64, bool>,
    pub choices: Vec<Choice>,
    /// The ranked models of all agents by the kind of work, the best one first.
    pub ranked: HashMap<Aspect, Vec<RankedModel>>,
    /// How the next score chooses its models.
    pub policy: Policy,
    /// Whether a score starts as soon as the conductor has written it.
    pub auto_play: bool,
    pub commands: Commands,
    pub command_lists: Vec<CommandList>,
    pub offers: Vec<Models>,
    pub prompts: QueueState,
    pub live: Vec<Seat>,
    /// The runs whose agent has received the prompt.
    pub(crate) handed: HashSet<Seat>,
    pub heard_ns: HashMap<u64, u64>,
    /// The busy threads with an agent on a host that is out of reach.
    pub parted: HashSet<u64>,
    /// When the run of each busy thread began.
    pub began_ns: HashMap<u64, u64>,
    /// How long work that nobody watches may start something new. Zero is no limit.
    pub time_limit_ns: u64,
    /// When the scores and the cued turns of the threads began.
    pub(crate) limited_ns: HashMap<u64, u64>,
    /// The calls that agents have repeated in this turn without a new result, by thread.
    pub repeats: HashMap<u64, String>,
    pub waits: HashMap<u64, TurnWait>,
    pub jobs: Vec<Job>,
    pub stops: Vec<u64>,
    pub questions: Vec<Question>,
    /// What the extensions of the agent show in each thread, by their keys.
    pub boards: HashMap<u64, Vec<(String, String)>>,
    /// The prompts that extensions have written for the user.
    pub drafts: Vec<(u64, String)>,
    pub(crate) asked: u64,
    pub(crate) now_ns: u64,
    pub tools: HashMap<u64, ToolLog>,
    pub deliveries: Vec<Delivery>,
    pub saves: Vec<u64>,
    pub saved: Vec<Saved>,
    pub archives: Vec<Thread>,
    /// Threads that received a new score.
    pub scored: Vec<u64>,
    /// What has happened since the interface last took the news.
    pub news: Vec<(u64, News)>,
    /// Threads with a finished turn whose title an agent may write.
    pub untitled: Vec<u64>,
    /// Threads with a finished turn whose next prompt an agent may suggest.
    pub unsuggested: HashSet<u64>,
    /// Threads whose last reply may ask the user something.
    pub unjudged: Vec<u64>,
    pub suggestions: HashMap<u64, Suggestion>,
    /// Agent processes that wait for the next turn.
    pub resting: Vec<Resting>,
    pub services: Option<Services>,
    /// The ids of the requests of Nimbeam itself that were answered, each with the answer to a
    /// question, no text for a service that may start, or nothing for one that may not.
    pub service_answers: Vec<(String, Option<String>)>,
    /// What agents are told in each project folder, and everywhere else under an empty name.
    pub instructions: HashMap<String, String>,
    /// The only account of an agent in a project folder.
    pub pins: HashMap<String, Member>,
    pub servers: Vec<Server>,
    /// The agents in use that only hosts have.
    pub absent: HashSet<Agent>,
    /// Threads whose last turns mention pull requests that are not watched yet.
    pub pulls: Vec<u64>,
    /// What was told about lost servers and changed models of the agents in each thread.
    pub troubles: HashMap<Seat, HashSet<String>>,
    pub workflows: Vec<Workflow>,
    /// The work on copies that parts wait for.
    pub preparations: Vec<Preparation>,
    /// The prompts with files that started the workflows, by thread.
    pub(crate) enclosed: HashMap<u64, Prompt>,
    pub environment: Environment,
}

impl Stage {
    pub fn find(&self, id: u64) -> Option<usize> {
        self.threads.iter().position(|t| t.id == id)
    }

    /// When the work of a thread reaches the time limit.
    pub(crate) fn limit_ns(&self, thread: u64) -> Option<u64> {
        let began = self.limited_ns.get(&thread)?;
        (self.time_limit_ns > 0).then(|| began.saturating_add(self.time_limit_ns))
    }

    /// Notes that a thread has stopped at the time limit.
    pub(crate) fn pause(&mut self, i: usize) {
        let t = &mut self.threads[i];
        t.push(EntryKind::Step, t.conductor, TIME_LIMIT);
        let id = t.id;
        self.news.push((id, News::Limit));
        self.saves.push(id)
    }

    pub fn busy(&self, thread: u64) -> bool {
        self.live.iter().any(|s| s.thread == thread)
            || self.jobs.iter().any(|j| j.seat.thread == thread)
            || self.preparations.iter().any(|w| w.thread == thread)
    }
}

impl Stage {
    pub fn request(
        &mut self,
        thread: Option<u64>,
        prompt: &str,
        setup: &Setup,
        now_ms: u64,
        automatic: bool,
    ) -> Option<u64> {
        let lead = setup.lead();
        if prompt.is_empty() || setup.folder.is_empty() || !self.available.contains(&lead) {
            return None;
        }
        let i = match thread.and_then(|id| self.find(id)) {
            Some(i) => i,
            None => {
                if self.find(now_ms).is_some() {
                    return None;
                }
                self.restore(Thread::new(now_ms, headline(prompt, 60), setup.clone()));
                self.find(now_ms)?
            }
        };
        let id = self.threads[i].id;
        if self.threads[i].away.is_some() || self.busy(id) {
            return None;
        }
        prompted(self, i, automatic);
        let t = &mut self.threads[i];
        t.run = None;
        t.conductor = lead.agent;
        t.account = lead.account;
        t.orchestra = setup.orchestra;
        t.mode = setup.mode.allowed(self.allow_bypass);
        t.model.clone_from(&setup.model);
        t.effort.clone_from(&setup.effort);
        t.phase = if setup.orchestra && setup.workflow.is_empty() {
            Phase::Planning
        } else {
            Phase::Idle
        };
        if !setup.workflow.is_empty() {
            self.threads[i].entries.push(Entry {
                kind: EntryKind::Prompt,
                agent: lead.agent,
                account: lead.account,
                text: prompt.into(),
                ..Default::default()
            });
            self.begin_workflow(i, &setup.workflow, automatic);
            return Some(id);
        }
        if setup.orchestra {
            let brief = self.brief(prompt, &setup.folder);
            queue(self, i, &brief);
        } else {
            queue(self, i, prompt);
        }
        if self.jobs.last().is_some_and(needs_plan) {
            self.plans.insert(
                id,
                Prompt {
                    text: prompt.into(),
                    ..Default::default()
                },
            );
        } else {
            self.threads[i].entries.push(Entry {
                kind: EntryKind::Prompt,
                agent: lead.agent,
                account: lead.account,
                text: prompt.into(),
                ..Default::default()
            });
        }
        Some(id)
    }

    /// Adds the instructions and MCP servers of the user to a run.
    pub(crate) fn equip(&self, i: usize, job: &mut Job) {
        let t = &self.threads[i];
        let text = self.instructions.get(t.home());
        let text = text.or_else(|| self.instructions.get(""));
        job.instructions = text.cloned().unwrap_or_default();
        let told = t.told.get(&job.session).map_or("", String::as_str);
        job.told = told == told_mark(&job.instructions);
        if job.mode == Mode::ReadOnly || job.compact || job.seat.agent == Agent::Pi {
            return;
        }
        let remote = crate::remote::is_remote(&t.folder);
        let home = crate::runtime::locate::home_dir().filter(|home| {
            remote && home.len() > 1 && crate::remote::host_home(&t.folder).as_ref() != Some(home)
        });
        // A program in the home folder of this computer does not exist on a host.
        let near = |s: &Server| home.as_ref().is_some_and(|home| s.command.contains(home));
        let all = self.servers.iter();
        for server in all.filter(|s| !s.off && s.usable() && !near(s)) {
            let same = |other: &Server| other.name.eq_ignore_ascii_case(&server.name);
            if job.servers.iter().any(same) {
                continue;
            }
            for name in server.variables() {
                if job.value(name).is_none()
                    && let Some(value) = if remote {
                        crate::remote::variable(&t.folder, name)
                    } else {
                        self.environment.get(name)
                    }
                {
                    job.values.push((name.into(), value))
                }
            }
            job.servers.push(server.clone())
        }
    }

    /// The agents that can work in a folder, or in any when none is given.
    pub fn agents(&self, folder: &str) -> Vec<Agent> {
        let mut agents = Vec::new();
        for m in self.available.iter().filter(|&&m| self.can_run(m, folder)) {
            if !agents.contains(&m.agent) {
                agents.push(m.agent)
            }
        }
        agents
    }

    pub fn account_of(&self, agent: Agent, wanted: u64) -> Option<u64> {
        if self.available.contains(&Member {
            agent,
            account: wanted,
        }) {
            return Some(wanted);
        }
        self.available
            .iter()
            .find(|m| m.agent == agent)
            .map(|m| m.account)
    }

    pub fn alternatives(&self, i: usize) -> Vec<Member> {
        let Some(t) = self.threads.get(i) else {
            return Vec::new();
        };
        let n = t.entry_count();
        if n == 0
            || t.failed_at.map(|k| k as u64) != Some(n - 1)
            || t.orchestra
            || t.phase != Phase::Idle
            || self.busy(t.id)
        {
            return Vec::new();
        }
        self.available
            .iter()
            .copied()
            .filter(|&m| m != t.lead() && self.reaches(m.agent, t.home()))
            .collect()
    }

    pub fn continue_with(&mut self, thread: u64, m: Member, name: &str) -> bool {
        let Some(i) = self.find(thread) else {
            return false;
        };
        if self.threads[i].away.is_some() || !self.alternatives(i).contains(&m) {
            return false;
        }
        prompted(self, i, false);
        let choice = run_choice(self, i, m.agent);
        let t = &mut self.threads[i];
        t.model = choice.model;
        t.effort = choice.effort;
        t.conductor = m.agent;
        t.account = m.account;
        queue(
            self,
            i,
            "Check the state of the folder first. Some work may already be done. Then finish the user's last request.",
        );
        self.threads[i].push(EntryKind::Step, m.agent, t!("Continued with {name}", name));
        true
    }

    pub fn hear(&mut self, seat: Seat, mut event: Event) {
        let Some(i) = self.find(seat.thread) else {
            return;
        };
        if let Event::Fault(text) = &mut event
            && text.starts_with(&signed_out(seat.agent))
            && let Some(host) = crate::host_of(&self.threads[i].folder)
        {
            let agent = seat.agent.label();
            *text = t!(
                "Sign in to {agent} on {host} first.",
                agent,
                host = host.display_name()
            );
        }
        if let Event::Fault(text) = &event {
            crate::log(&format!("{}: {text}", seat.agent.label()))
        }
        let compact = self.usage.compacting.contains(&seat);
        match event {
            Event::Models(list) => {
                self.offers.push(list);
                return;
            }
            Event::Fault(ref text) if text.starts_with(&signed_out(seat.agent)) => {
                if !self.is_far(seat) {
                    self.signed.insert(seat.member().key(), false);
                }
            }
            Event::Meter(r) => return measure_usage(self, seat, r),
            Event::Withdrawn(id) => {
                if self
                    .questions
                    .iter()
                    .any(|q| q.seat == seat && q.ask.id == id && q.ask.form)
                {
                    self.deliveries.push(Delivery {
                        seat,
                        line: form_reply(&id, "cancel", ""),
                    });
                }
                self.questions.retain(|q| q.seat != seat || q.ask.id != id);
                if self.question(seat.thread).is_none() {
                    self.news.retain(|&item| item != (seat.thread, News::Asks))
                }
                return;
            }
            Event::Patch(edit) => return revise_patch(self, seat, &edit),
            Event::Ask(ask) => {
                if ask.form
                    && self
                        .questions
                        .iter()
                        .any(|q| q.seat == seat && q.ask.id == ask.id)
                {
                    return;
                }
                let allowed = self.allowed.get(&seat.thread);
                if ask.by_tool
                    && allowed.is_some_and(|all| all.contains(&(seat.agent, ask.tool.clone())))
                {
                    self.deliver(seat, ask, Answer::Allow);
                    return;
                }
                self.asked += 1;
                self.questions.push(Question {
                    seat,
                    ask,
                    serial: self.asked,
                    ..Default::default()
                });
                self.news.push((seat.thread, News::Asks));
                return;
            }
            Event::Board { key, text } => {
                if seat.part.is_none() && !compact {
                    let board = self.boards.entry(seat.thread).or_default();
                    let at = board.iter().position(|(own, _)| *own == key);
                    match (at, text.filter(|text| !text.trim().is_empty())) {
                        (Some(at), Some(text)) => board[at].1 = text,
                        (Some(at), None) => drop(board.remove(at)),
                        (None, Some(text)) => board.push((key, text)),
                        (None, None) => {}
                    }
                }
                return;
            }
            Event::Draft(text) => {
                if seat.part.is_none() && !compact {
                    self.drafts.push((seat.thread, text))
                }
                return;
            }
            Event::Message(_)
            | Event::Step(_)
            | Event::Servers(_)
            | Event::Rerouted { .. }
            | Event::Tool(_)
            | Event::Delta(_)
                if compact =>
            {
                return;
            }
            Event::Servers(servers) => {
                let seat = Seat { part: None, ..seat };
                let told = self.troubles.entry(seat).or_default();
                let mut lost = Vec::new();
                for (name, connected) in servers {
                    if connected {
                        told.remove(&name);
                    } else if told.insert(name.clone()) {
                        lost.push(name)
                    }
                }
                if told.is_empty() {
                    self.troubles.remove(&seat);
                }
                if !lost.is_empty() {
                    let names = lost.join(", ");
                    let text = t!("MCP servers not connected: {names}", names);
                    self.threads[i].push(EntryKind::Step, seat.agent, text)
                }
                return;
            }
            Event::Rerouted { from, to } => {
                let seat = Seat { part: None, ..seat };
                let told = self.troubles.entry(seat).or_default();
                if told.insert(format!("{from} {to}")) {
                    let text = t!("{to} answers instead of {from}", to, from);
                    self.threads[i].push(EntryKind::Step, seat.agent, text)
                }
                return;
            }
            _ => {}
        }
        let t = &mut self.threads[i];
        if let Some(p) = seat.part {
            let flow = !t.workflow.is_empty();
            let solving = t.resolves(p);
            let folder = t.part_folder(p).to_owned();
            // A report outlives the copy it was written in.
            let merged = |text: String| {
                let copy = crate::remote::own_path(&folder);
                text.replace(&*copy, &crate::remote::own_path(&t.folder))
            };
            let Some(part) = t.score.get_mut(p) else {
                return;
            };
            match event {
                Event::Session(id) if flow => part.session = id,
                Event::Told(text) if flow => {
                    t.told.insert(part.session.clone(), told_mark(&text));
                }
                Event::Tool(call) if !call.label.is_empty() => {
                    part.activity = crate::remote::inside(&folder, &call.label)
                }
                Event::Step(text) => part.activity = crate::remote::inside(&folder, &text),
                Event::Fault(text) if solving => part.activity = tr(&text).into(),
                Event::Message(text) if solving => part.activity = headline(&text, 120),
                Event::Message(text) => {
                    part.activity = headline(&text, 120);
                    part.result = merged(text);
                }
                Event::Fault(text) => part.result = merged(text),
                _ => {}
            }
            return;
        }
        match event {
            Event::Plan(steps) if !compact => t.plan = steps,
            Event::Waiting(change) => wait_changed(self, seat, change),
            Event::CurrentMode(mode) if !compact && seat.member() == t.lead() => {
                self.reported.insert(seat.thread, mode);
            }
            Event::PlanReady => accept_plan(self, i, seat),
            Event::Steering(action) => super::steering::steering(self, i, seat, action),
            Event::Session(id) => {
                // The extensions of a new process show nothing yet.
                self.boards.remove(&seat.thread);
                t.remember(seat.agent, &id, seat.account);
                t.fork
                    .take_if(|f| f.agent == seat.agent && f.account == seat.account);
                if seat.agent == Agent::Claude {
                    super::steering::steering(self, i, seat, Steering::Ready(id))
                }
            }
            Event::Told(text) => {
                let session = t.session(seat.agent, seat.account).to_owned();
                t.told.insert(session, told_mark(&text));
            }
            Event::Delta(text) if t.phase != Phase::Planning => t.stream(seat.agent, &text),
            Event::Message(text) if !text.trim().is_empty() => t.settle(seat.agent, text),
            Event::Step(text) => t.push(
                EntryKind::Step,
                seat.agent,
                crate::remote::inside(&t.folder, &text),
            ),
            Event::Fault(text) => {
                t.close_reply();
                if !self.plans.contains_key(&seat.thread)
                    && t.phase == Phase::Idle
                    && !t.orchestra
                    && !compact
                {
                    t.failed_at = Some(t.entries.len());
                }
                t.push(EntryKind::Fault, seat.agent, text);
            }
            Event::Commands(mut list) if seat.agent == Agent::OpenCode || !compact => {
                list.folder.clone_from(&t.folder);
                self.command_lists.push(list);
            }
            Event::Tool(call) => record_tool(self, i, seat, call),
            _ => {}
        }
    }

    pub fn question(&self, thread: u64) -> Option<usize> {
        self.questions.iter().position(|q| q.seat.thread == thread)
    }

    /// The permission request with this id, if this answer may be given to it now.
    fn permission(&self, seat: Seat, id: &str, allows: bool) -> Option<usize> {
        let found = |q: &Question| q.seat == seat && q.ask.id == id;
        let k = self.questions.iter().position(found)?;
        let q = &self.questions[k];
        let fresh = q
            .changed_ns
            .is_some_and(|at| self.now_ns.saturating_sub(at) < 500_000_000);
        let asks = q.ask.form || !q.ask.questions.is_empty();
        (!asks && !(allows && fresh)).then_some(k)
    }

    /// Answers a permission request with one of the agent's own options.
    pub fn permit(&mut self, seat: Seat, id: &str, at: usize) {
        let question = self
            .questions
            .iter()
            .find(|q| q.seat == seat && q.ask.id == id);
        let Some(permit) = question.and_then(|q| q.ask.permits.get(at)).cloned() else {
            return;
        };
        if let Some(k) = self.permission(seat, id, !permit.kind.starts_with("reject")) {
            self.questions.remove(k);
            self.deliveries.push(Delivery {
                seat,
                line: acp_chosen(id, Some(&permit.id)),
            })
        }
    }

    pub fn answer(&mut self, seat: Seat, id: &str, answer: Answer) {
        let Some(k) = self.permission(seat, id, answer != Answer::Deny) else {
            return;
        };
        let q = &self.questions[k];
        if answer == Answer::Always && (!q.confirming || q.ask.rules.is_empty()) {
            return;
        }
        // Several options of the agent may allow once.
        let once = q.ask.permits.iter().filter(|p| p.kind == "allow_once");
        if answer == Answer::Allow && !q.ask.permits.is_empty() && once.count() != 1 {
            return;
        }
        let ask = self.questions.remove(k).ask;
        if ask.service {
            let allowed = answer != Answer::Deny;
            let answer = allowed.then(String::new);
            self.service_answers.push((ask.id, answer));
            return;
        }
        if ask.by_tool && answer == Answer::Always {
            let key = (seat.agent, ask.tool.clone());
            self.allowed.entry(seat.thread).or_default().insert(key);
            let same = |q: &mut Question| {
                let member = (q.seat.thread, q.seat.agent) == (seat.thread, seat.agent);
                member && q.ask.by_tool && q.ask.tool == ask.tool
            };
            let waiting: Vec<_> = self.questions.extract_if(.., same).collect();
            for q in waiting {
                self.deliver(q.seat, q.ask, Answer::Allow)
            }
            return self.deliver(seat, ask, Answer::Allow);
        }
        self.deliver(seat, ask, answer)
    }

    fn deliver(&mut self, seat: Seat, ask: Ask, answer: Answer) {
        let line = (seat.agent.profile().reply)(ask, answer);
        self.deliveries.push(Delivery { seat, line })
    }

    pub fn ended(&mut self, seat: Seat, outcome: Outcome) {
        let result = self.end_run(seat, outcome);
        finish_cues(self, seat.thread, result);
        self.prompts.turns.retain(|run| run.seat != seat);
    }

    fn end_run(&mut self, seat: Seat, outcome: Outcome) -> Outcome {
        let id = seat.thread;
        let done = outcome == Outcome::Done;
        if seat.agent == Agent::DeepSeek && seat.part.is_none() {
            self.usage.logs.push(seat)
        }
        self.usage.checking.retain(|&s| s != seat);
        if self.usage.refreshed.contains(&seat) {
            self.usage.refreshed.retain(|&s| s != seat);
        } else if seat.part.is_none() || self.can_run(seat.member(), "") {
            self.usage.request(seat.member());
        }
        self.live.retain(|&s| s != seat);
        self.prompts.held.remove(&id);
        let handed = self.handed.remove(&seat) || done;
        self.usage.note(seat.agent, u64::from(handed), 0);
        if seat.part.is_none() {
            self.repeats.remove(&id);
        }
        if !self.busy(id) {
            self.began_ns.remove(&id);
            self.heard_ns.remove(&id);
            self.parted.remove(&id);
        }
        let wait = self.waits.remove(&id);
        if seat.part.is_none() {
            self.reported.remove(&id);
        }
        self.questions.retain(|q| q.seat != seat);
        if let Some(services) = &mut self.services {
            services.dismiss(seat)
        }
        if done && !self.is_far(seat) {
            self.signed.insert(seat.member().key(), true);
        }
        let Some(i) = self.find(id) else {
            return outcome;
        };
        self.saves.push(id);
        if done {
            self.untitled.push(id)
        }
        let marked = |j: &Job| j.seat.thread == id && j.mark != Mark::None;
        if !self.live.iter().any(|s| s.thread == id) && !self.jobs.iter().any(marked) {
            let t = &mut self.threads[i];
            let stopped = outcome == Outcome::Stopped
                && seat.part.is_none()
                && t.phase == Phase::Idle
                && !t.orchestra
                && t.queue.is_empty()
                && self.prompts.sending(id).is_none()
                && !self.usage.compacting.contains(&seat)
                && !self.plans.contains_key(&id);
            t.run = stopped.then_some(RunMark::Turn(Phase::Idle))
        }
        if let Some(p) = seat.part {
            let solving = self.threads[i].resolves(p);
            let Some(part) = self.threads[i].score.get_mut(p) else {
                return Outcome::Failed;
            };
            part.status = match outcome {
                Outcome::Done => PartStatus::Done,
                Outcome::Failed => PartStatus::Failed,
                Outcome::Stopped => PartStatus::Stopped,
            };
            if done && solving {
                self.resolved(i, p);
                return outcome;
            }
            if outcome == Outcome::Failed && !solving && self.retry_part(i, p) {
                if super::score::advance(self, i) {
                    return Outcome::Stopped;
                }
                if self.busy(id) {
                    return Outcome::Done;
                }
            }
            if done {
                super::workflow::hand_over(&mut self.threads[i].score, p);
                super::workflow::end_round(&mut self.threads[i].score, p);
                if super::score::advance(self, i) {
                    return Outcome::Stopped;
                }
                if self.threads[i].workflow_done() && !self.busy(id) {
                    self.end_workflow(i);
                    if !self.send_next(i) {
                        self.news.push((id, News::Finished))
                    }
                    return outcome;
                }
            } else if !self.busy(id) {
                self.threads[i].phase = Phase::Idle
            }
            if outcome != Outcome::Stopped && !self.busy(id) {
                self.news.push((id, News::Failed));
                return Outcome::Failed;
            }
            return outcome;
        }
        let mut news = News::Finished;
        if self.usage.compacting.contains(&seat) {
            self.usage.compacting.retain(|&s| s != seat);
            if done && (seat.agent != Agent::OpenCode || wait.is_some_and(|w| w.compacted)) {
                let t = &mut self.threads[i];
                t.push(EntryKind::Step, seat.agent, COMPACTED);
                // The summary of an ACP agent may have lost the instructions of the first request.
                if !matches!(seat.agent, Agent::Claude | Agent::Codex) {
                    let session = t.session(seat.agent, seat.account).to_owned();
                    t.told.remove(&session);
                }
            }
        } else {
            if done {
                self.unsuggested.insert(id);
            }
            finish_tools(self, i, outcome == Outcome::Failed);
            let t = &mut self.threads[i];
            t.close_reply();
            self.unjudged.retain(|other| *other != id);
            if done && t.may_ask() {
                self.unjudged.push(id)
            }
            let phase = std::mem::take(&mut t.phase);
            if outcome != Outcome::Failed {
                t.failed_at = None
            }
            if phase == Phase::Planning && done && super::score::take_score(self, i, seat.agent) {
                news = News::Ready
            }
            if self.plans.contains_key(&id) {
                return_plan(self, i, seat)
            } else if handed {
                self.threads[i].mark_seen(seat.agent, seat.account)
            }
        }
        if news == News::Ready && self.auto_play {
            self.play(id);
            if self.busy(id) {
                return outcome;
            }
        }
        match outcome {
            Outcome::Done if !self.send_next(i) => self.news.push((id, news)),
            Outcome::Failed => self.news.push((id, News::Failed)),
            _ => {}
        }
        outcome
    }

    /// Takes in how the saves of `save_later` ended.
    pub fn hear_saves(&mut self, dir: &str) {
        for mut saved in take_saved(dir) {
            let waits = |j: &&mut Job| j.seat.thread == saved.id && j.mark == Mark::Waiting;
            for job in self.jobs.iter_mut().filter(waits) {
                job.mark = if saved.ok { Mark::Saved } else { Mark::Failed };
                // The end of the job saves again and reports a failure.
                saved.report = false
            }
            self.saved.push(saved)
        }
    }

    /// Drops what is only known while the thread is open.
    pub fn forget(&mut self, thread: u64) {
        self.tools.remove(&thread);
        self.troubles.retain(|seat, _| seat.thread != thread)
    }

    pub fn archive(&mut self, thread: u64) -> bool {
        if self.busy(thread) {
            return false;
        }
        if let Some(i) = self.find(thread) {
            self.forget(thread);
            self.archives.push(self.threads.remove(i));
        }
        true
    }

    pub fn restore(&mut self, mut t: Thread) {
        // One thread watches a pull request.
        if let Some(own) = &t.pull
            && let Some(other) = self.threads.iter_mut().find(|o| {
                let watch = o.pull.as_ref();
                watch.is_some_and(|w| w.is_same(&own.repo, own.number))
            })
            && let (Some(own), Some(watch)) = (t.pull.take(), &mut other.pull)
        {
            watch.join(own);
            self.saves.extend([t.id, other.id])
        }
        self.threads.push(t);
        newest_first(&mut self.threads);
    }

    pub fn cut(&mut self) {
        let marked = self.jobs.extract_if(.., |job| job.mark != Mark::None);
        let marked: Vec<_> = marked.map(|job| job.seat).collect();
        for seat in std::mem::take(&mut self.live).into_iter().chain(marked) {
            self.ended(seat, Outcome::Stopped)
        }
    }
}

pub(super) fn queue(g: &mut Stage, i: usize, request: &str) {
    g.threads[i].plan.clear();
    let t = &g.threads[i];
    let agent = t.conductor;
    let own = t.session(agent, t.account);
    let origin = own.is_empty().then(|| g.origin(t)).flatten();
    let session = origin.map_or(own, |f| &f.session);
    let finale = t.phase == Phase::Finale;
    let prompt = if finale && !own.is_empty() {
        request.into()
    } else if let Some(f) = origin {
        t.recap(f.seen, request)
    } else {
        t.catch_up(agent, false, t.account, request)
    };
    let fresh_prompt = if !session.is_empty() {
        t.catch_up(agent, true, t.account, request)
    } else {
        String::new()
    };
    g.jobs.push(Job {
        seat: Seat {
            thread: t.id,
            part: None,
            agent,
            account: t.account,
        },
        prompt,
        model: t.model.clone(),
        effort: t.effort.clone(),
        fresh_prompt,
        session: session.into(),
        fork: origin.is_some(),
        folder: t.folder.clone(),
        mode: if finale || t.orchestra {
            Mode::ReadOnly
        } else {
            t.mode.allowed(g.allow_bypass)
        },
        ..Default::default()
    });
    g.saves.push(t.id);
}

/// Tells one text from another without storing it. No text has an empty mark.
fn told_mark(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    blake3::hash(text.as_bytes()).to_hex()[..16].into()
}
