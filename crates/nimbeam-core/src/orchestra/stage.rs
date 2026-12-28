use crate::*;
use std::collections::HashMap;

/// Every thread and running agent, without anything the interface adds.
/// `jobs`, `stops` and `deliveries` are taken by the engine, `saves` and `archives` by the store.
#[derive(Default)]
pub struct Stage {
    pub allow_bypass: bool,
    pub automatic: Vec<Agent>,
    pub reported: HashMap<u64, ReportedMode>,
    pub plans: HashMap<u64, Prompt>,
    pub plan_results: Vec<(u64, Prompt, String)>,
    pub threads: Vec<Thread>,
    pub usage: Usage,
    pub available: Vec<Member>,
    /// Whether the user is signed in, by `Member.key`, as far as it is known.
    pub signed: HashMap<u64, bool>,
    pub choices: Vec<Choice>,
    pub commands: Commands,
    pub command_lists: Vec<CommandList>,
    pub offers: Vec<Models>,
    pub prompts: QueueState,
    pub live: Vec<Seat>,
    pub heard_ns: HashMap<u64, u64>,
    pub waits: HashMap<u64, TurnWait>,
    pub jobs: Vec<Job>,
    pub stops: Vec<u64>,
    pub questions: Vec<Question>,
    pub(crate) now_ns: u64,
    pub tools: HashMap<u64, ToolLog>,
    pub deliveries: Vec<Delivery>,
    pub saves: Vec<u64>,
    pub archives: Vec<Thread>,
    /// Threads that received a new score.
    pub scored: Vec<u64>,
    /// What has happened since the interface last took the news.
    pub news: Vec<(u64, News)>,
    pub services: Option<Services>,
    /// The ids of answered service requests, and whether each may start.
    pub service_answers: Vec<(String, bool)>,
}

impl Stage {
    pub fn find(&self, id: u64) -> Option<usize> {
        self.threads.iter().position(|t| t.id == id)
    }

    pub fn busy(&self, thread: u64) -> bool {
        self.live.iter().any(|s| s.thread == thread)
            || self.jobs.iter().any(|j| j.seat.thread == thread)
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
        t.conductor = lead.agent;
        t.account = lead.account;
        t.orchestra = setup.orchestra;
        t.mode = setup.mode.allowed(self.allow_bypass);
        t.model.clone_from(&setup.model);
        t.effort.clone_from(&setup.effort);
        t.phase = if setup.orchestra {
            Phase::Planning
        } else {
            Phase::Idle
        };
        if setup.orchestra {
            let brief = conductor_brief(prompt, &self.agents());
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

    pub fn agents(&self) -> Vec<Agent> {
        ENSEMBLE
            .into_iter()
            .filter(|&agent| {
                self.available
                    .iter()
                    .any(|&m| m.agent == agent && self.can_run(m))
            })
            .collect()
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
            .filter(|&m| m != t.lead())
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
        self.threads[i].push(EntryKind::Step, m.agent, format!("Continued with {name}"));
        true
    }

    pub fn hear(&mut self, seat: Seat, event: Event) {
        let Some(i) = self.find(seat.thread) else {
            return;
        };
        let compact = self.usage.compacting.contains(&seat);
        match event {
            Event::Models(list) => {
                self.note_modes(&list);
                self.offers.push(list);
                return;
            }
            Event::Fault(ref text) if text.starts_with(&signed_out(seat.agent)) => {
                self.signed.insert(seat.member().key(), false);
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
                self.questions.push(Question {
                    seat,
                    ask,
                    ..Default::default()
                });
                self.news.push((seat.thread, News::Asks));
                return;
            }
            Event::Message(_) | Event::Step(_) | Event::Tool(_) | Event::Delta(_) if compact => {
                return;
            }
            _ => {}
        }
        let t = &mut self.threads[i];
        if let Some(p) = seat.part {
            let Some(part) = t.score.get_mut(p) else {
                return;
            };
            match event {
                Event::Tool(call) if !call.label.is_empty() => {
                    part.activity = call.label.replace(&format!("{}/", t.folder), "")
                }
                Event::Step(text) => part.activity = text.replace(&format!("{}/", t.folder), ""),
                Event::Message(text) => {
                    part.activity = headline(&text, 120);
                    part.result = text;
                }
                Event::Fault(text) => part.result = text,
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
                t.remember(seat.agent, &id, seat.account);
                if seat.agent == Agent::Claude {
                    super::steering::steering(self, i, seat, Steering::Ready(id))
                }
            }
            Event::Delta(text) if t.phase != Phase::Planning => t.stream(seat.agent, &text),
            Event::Message(text) if !text.trim().is_empty() => t.settle(seat.agent, text),
            Event::Step(text) => t.push(
                EntryKind::Step,
                seat.agent,
                text.replace(&format!("{}/", t.folder), ""),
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

    pub fn answer(&mut self, seat: Seat, id: &str, answer: Answer) {
        let Some(k) = self
            .questions
            .iter()
            .position(|q| q.seat == seat && q.ask.id == id)
        else {
            return;
        };
        let q = &self.questions[k];
        if q.ask.form || !q.ask.questions.is_empty() {
            return;
        }
        if answer == Answer::Always && (!q.confirming || q.ask.rules.is_empty()) {
            return;
        }
        if answer != Answer::Deny
            && q.changed_ns
                .is_some_and(|at| self.now_ns.saturating_sub(at) < 500_000_000)
        {
            return;
        }
        let ask = self.questions.remove(k).ask;
        if ask.service {
            self.service_answers.push((ask.id, answer != Answer::Deny));
            return;
        }
        self.deliveries.push(Delivery {
            seat,
            line: (seat.agent.profile().reply)(ask, answer),
        });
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
        } else if seat.part.is_none() || self.can_run(seat.member()) {
            self.usage.request(seat.member());
        }
        self.live.retain(|&s| s != seat);
        if !self.busy(id) {
            self.heard_ns.remove(&id);
        }
        let wait = self.waits.remove(&id);
        if seat.part.is_none() {
            self.reported.remove(&id);
        }
        self.questions.retain(|q| q.seat != seat);
        if let Some(services) = &mut self.services {
            services.dismiss(seat)
        }
        if done {
            self.signed.insert(seat.member().key(), true);
        }
        let Some(i) = self.find(id) else {
            return outcome;
        };
        self.saves.push(id);
        if !self.live.iter().any(|s| s.thread == id) {
            self.threads[i].run = None
        }
        if let Some(p) = seat.part {
            let Some(part) = self.threads[i].score.get_mut(p) else {
                return Outcome::Failed;
            };
            part.status = match outcome {
                Outcome::Done => PartStatus::Done,
                Outcome::Failed => PartStatus::Failed,
                Outcome::Stopped => PartStatus::Stopped,
            };
            if done {
                super::score::advance(self, i)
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
                self.threads[i].push(EntryKind::Step, seat.agent, "Context compacted");
            }
        } else {
            finish_tools(self, i, outcome == Outcome::Failed);
            let t = &mut self.threads[i];
            t.close_reply();
            let phase = std::mem::take(&mut t.phase);
            if outcome != Outcome::Failed {
                t.failed_at = None
            }
            if phase == Phase::Planning && done && super::score::take_score(self, i, seat.agent) {
                news = News::Ready
            }
            if self.plans.contains_key(&id) {
                return_plan(self, i, seat)
            } else {
                self.threads[i].mark_seen(seat.agent, seat.account)
            }
        }
        match outcome {
            Outcome::Done if !self.send_next(i) => self.news.push((id, news)),
            Outcome::Failed => self.news.push((id, News::Failed)),
            _ => {}
        }
        outcome
    }

    pub fn archive(&mut self, thread: u64) -> bool {
        if self.busy(thread) {
            return false;
        }
        if let Some(i) = self.find(thread) {
            self.tools.remove(&thread);
            self.archives.push(self.threads.remove(i));
        }
        true
    }

    pub fn restore(&mut self, t: Thread) {
        self.threads.push(t);
        newest_first(&mut self.threads);
    }

    pub fn cut(&mut self) {
        for seat in std::mem::take(&mut self.live) {
            self.ended(seat, Outcome::Stopped)
        }
    }
}

pub(super) fn queue(g: &mut Stage, i: usize, request: &str) {
    g.threads[i].plan.clear();
    let t = &g.threads[i];
    let agent = t.conductor;
    let session = t.session(agent, t.account);
    let finale = t.phase == Phase::Finale;
    let prompt = if finale && !session.is_empty() {
        request.into()
    } else {
        t.catch_up(agent, false, t.account, request)
    };
    let fresh_prompt = if !session.is_empty()
        && !matches!(
            agent,
            Agent::Claude | Agent::Codex | Agent::Antigravity | Agent::Pi
        ) {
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
        folder: t.folder.clone(),
        mode: if finale || t.orchestra {
            Mode::ReadOnly
        } else {
            g.effective_mode(t.mode, agent)
        },
        ..Default::default()
    });
    g.saves.push(t.id);
}
