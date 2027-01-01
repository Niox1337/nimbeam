use super::{lanes::waits, stage::queue, workflow::round_note};
use crate::*;
use nimbeam_locale::{mark, t, tr};

pub(crate) const FENCE: &str = "```score";
/// The reply that stands for a score without a note.
pub(crate) const SCORE_READY: &str = mark!("The score is ready.");

/// A conductor reply split into its explanation and its parts.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Draft {
    pub note: String,
    pub parts: Vec<Part>,
}

/// The request to split a prompt among these agents. With `ranked` models each part names its
/// kind of work, which chooses the model, and `unranked` agents have to be named.
pub fn conductor_brief(
    prompt: &str,
    available: &[Agent],
    ranked: bool,
    unranked: &[Agent],
) -> String {
    let names: Vec<_> = available.iter().map(|a| a.name()).collect();
    let example = names.first().copied().unwrap_or_default();
    let (kinds, field) = if ranked {
        let work = Aspect::ALL.into_iter().filter(|&a| a != Aspect::Cost);
        let work: Vec<_> = work.map(|a| a.label().to_lowercase()).collect();
        let unranked: Vec<_> = unranked.iter().map(|a| a.name()).collect();
        let or = if unranked.is_empty() {
            String::new()
        } else {
            format!(", or that is meant for {}", unranked.join(" or "))
        };
        (
            format!(
                "\n\n\"kind\" is the work of a part: {}. It chooses the agent and model. Add \"agent\" only to a part for which the request names one{or}.",
                work.join(", ")
            ),
            "\"kind\": \"coding\"".into(),
        )
    } else {
        (String::new(), format!("\"agent\": \"{example}\""))
    };
    let slash = prompt.starts_with('/');
    let place = if slash { "above" } else { "below" };
    let brief = format!(
        "You are the conductor of a group of coding agents. Look at the project as needed, but do not change any file. Split the request {place} into a small number of self-contained parts, then stop.\n\nAvailable agents: {}{kinds}\n\n\
         Reply with one or two sentences that explain the split, followed by one fenced block in exactly this form:\n\n\
         {FENCE}\n[{{\"title\": \"Short name\", {field}, \"prompt\": \"Complete instructions\", \"after\": []}}]\n```\n\n\
         \"after\" holds the zero-based positions of earlier parts that must finish first. Parts that can run at the same time work in copies that are merged afterwards, so they must not touch the same files. Each agent sees only its own prompt and the results of the parts it waits for. Use one part when the request does not need more.",
        names.join(", ")
    );
    if slash {
        format!("{prompt}\n\n{brief}")
    } else {
        format!("{brief}\n\nRequest:\n{prompt}")
    }
}

/// Reads the score in a reply. A part for an unknown agent goes to `lead`.
pub fn read_score(reply: &str, lead: Agent) -> Option<Draft> {
    use serde_json::Value;
    let (note, block) = reply.split_once(FENCE)?;
    let (body, _) = block.split_once("\n```")?;
    let items: Vec<Value> = serde_json::from_str(body).ok()?;
    if items.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let named = Agent::parse(text_at(item, "agent"));
        let prompt = text_at(item, "prompt");
        if prompt.is_empty() {
            return None;
        }
        let mut cue = Vec::new();
        let mut read = |index: &Value| {
            let from = usize::try_from(index.as_u64()?).ok()?;
            (from < i).then(|| cue.push(from))
        };
        match item.get("after") {
            Some(Value::Array(after)) => {
                for index in after {
                    read(index)?
                }
            }
            Some(Value::Number(_)) => read(&item["after"])?,
            None | Some(Value::Null) => {}
            Some(Value::String(s)) if s.is_empty() => {}
            Some(_) => return None,
        }
        let title = text_at(item, "title");
        parts.push(Part {
            title: headline(if title.is_empty() { prompt } else { title }, 80),
            agent: named.unwrap_or(lead),
            named: named.is_some(),
            kind: Aspect::of_work(text_at(item, "kind")),
            prompt: prompt.into(),
            cue,
            ..Default::default()
        });
    }
    Some(Draft {
        note: note.trim().into(),
        parts,
    })
}

pub fn cued(score: &[Part]) -> Vec<usize> {
    let done = |k: &usize| score.get(*k).is_some_and(|q| q.status == PartStatus::Done);
    let parts = score.iter().zip(waits(score)).enumerate();
    parts
        .filter(|(_, (p, waits))| {
            p.status == PartStatus::Waiting && p.cue.iter().chain(waits).all(done)
        })
        .map(|(i, _)| i)
        .collect()
}

/// Ends the request of every part.
pub(crate) const PART_REPORT: &str = "Your last message is all that the other agents receive. End with a short report of what you changed, how you checked it and what is still open.";

/// The prompt of a part. The results in the session `known` are left out.
pub fn part_prompt(score: &[Part], ix: usize, known: &str) -> String {
    let Some(part) = score.get(ix) else {
        return String::new();
    };
    let mut out = part.prompt.clone();
    if !out.starts_with('/') {
        out.push_str("\n\n");
        out.push_str(PART_REPORT);
    }
    for &from in &part.cue {
        let Some(p) = score.get(from) else {
            return String::new();
        };
        if !known.is_empty() && p.session == known {
            continue;
        }
        out.push_str(&format!("\n\nResult of \"{}\":\n", p.title));
        out.push_str(&p.result);
    }
    out.push_str(&round_note(score, ix, known));
    out
}

pub fn finale_prompt(score: &[Part]) -> String {
    let mut out = String::from(
        "Every part has finished. Check the combined work against the original request and give a short summary for the user. Name anything that is missing. Do not write another score.\n",
    );
    for (i, p) in score.iter().enumerate() {
        out.push_str(&format!(
            "\n\nPart {}, \"{}\", by {}:\n",
            i + 1,
            p.title,
            p.agent.label()
        ));
        out.push_str(&p.result);
    }
    out
}

pub fn all_done(score: &[Part]) -> bool {
    !score.is_empty() && score.iter().all(|p| p.status == PartStatus::Done)
}

impl Stage {
    pub fn part_member(&self, i: usize, p: usize) -> Member {
        let Some(t) = self.threads.get(i) else {
            return Member::default();
        };
        let Some(part) = t.score.get(p) else {
            return Member::default();
        };
        let agent = part.agent;
        if let Some(account) = part.account {
            return Member { agent, account };
        }
        self.member_for(t, agent)
    }

    /// The account of an agent that works for a thread when none is chosen.
    pub fn member_for(&self, t: &Thread, agent: Agent) -> Member {
        if agent == t.conductor {
            return t.lead();
        }
        if let Some(&m) = self.pins.get(t.home()).filter(|m| m.agent == agent) {
            return m;
        }
        let own = self.available.iter().filter(|m| m.agent == agent);
        // Of accounts with the same number of prompts, the first one counts.
        own.rev()
            .max_by_key(|&&m| (self.can_run(m, t.home()), prompts_to(&self.threads, m)))
            .copied()
            .unwrap_or(Member { agent, account: 0 })
    }

    /// Whether the computer of a folder has the agent, as far as is known.
    pub fn reaches(&self, agent: Agent, folder: &str) -> bool {
        if crate::remote::is_remote(folder) {
            crate::remote::finds(folder, agent)
        } else {
            folder.is_empty() || !self.absent.contains(&agent)
        }
    }

    /// Whether an agent in use can work in a folder, or in any when none is given.
    pub fn can_run(&self, m: Member, folder: &str) -> bool {
        // Only the accounts of this computer are known to be signed out.
        let far = crate::remote::is_remote(folder) || self.absent.contains(&m.agent);
        self.available.contains(&m)
            && self.reaches(m.agent, folder)
            && (far || self.signed.get(&m.key()) != Some(&false))
    }

    /// Whether a run works on a host.
    pub(super) fn is_far(&self, seat: Seat) -> bool {
        self.find(seat.thread)
            .is_some_and(|i| crate::remote::is_remote(self.threads[i].home()))
    }

    /// The ranked models of the agents that can run, the best one for this work first.
    pub(super) fn ranks(&self, kind: Aspect, folder: &str) -> Vec<RankedModel> {
        let agents = self.agents(folder);
        let ranked = self.ranked.get(&kind).into_iter().flatten();
        ranked
            .filter(|m| agents.contains(&m.agent))
            .cloned()
            .collect()
    }

    pub(super) fn brief(&self, prompt: &str, folder: &str) -> String {
        let ranked = self.ranks(Aspect::Coding, folder);
        let agents = self.agents(folder);
        let without = |a: &&Agent| !ranked.iter().any(|m| m.agent == **a);
        let unranked: Vec<_> = agents.iter().filter(without).copied().collect();
        conductor_brief(prompt, &agents, !ranked.is_empty(), &unranked)
    }

    /// The model that the policy chooses for coding.
    pub fn coding_model(&self) -> Option<RankedModel> {
        self.policy.choose(&self.ranks(Aspect::Coding, "")).cloned()
    }

    /// Gives a part the model that this policy chooses. An agent the user has named stays.
    fn choose_model(&self, t: &Thread, part: &mut Part, policy: Policy) {
        let named = part.named.then_some(part.agent);
        for kind in part.kind.into_iter().chain([Aspect::Coding]) {
            let mut ranked = self.ranks(kind, t.home());
            ranked.retain(|m| {
                named.map_or_else(
                    || self.can_run(self.member_for(t, m.agent), t.home()),
                    |agent| m.agent == agent,
                )
            });
            if let Some(m) = policy.choose(&ranked) {
                (part.agent, part.kind) = (m.agent, Some(kind));
                part.model.clone_from(&m.model);
                part.effort.clone_from(&m.effort);
                return;
            }
        }
        part.kind = None
    }

    /// Whether the policy chooses models of this score.
    pub fn has_policy(&self, i: usize) -> bool {
        let t = &self.threads[i];
        t.score.iter().any(chosen_by_policy) && !self.busy(t.id)
    }

    /// Chooses the models of the parts that have not started again.
    pub fn set_policy(&mut self, i: usize, policy: Policy) {
        if !self.has_policy(i) {
            return;
        }
        for p in 0..self.threads[i].score.len() {
            let t = &self.threads[i];
            let mut part = t.score[p].clone();
            if !chosen_by_policy(&part) {
                continue;
            }
            self.choose_model(t, &mut part, policy);
            part.account = Some(self.member_for(t, part.agent).account);
            self.threads[i].score[p] = part
        }
        self.threads[i].policy = policy;
        self.saves.push(self.threads[i].id)
    }

    /// The score of the model of a part for its kind of work.
    pub fn part_rank(&self, part: &Part) -> Option<&RankedModel> {
        let ranked = self.ranked.get(&part.kind?)?;
        ranked
            .iter()
            .find(|m| (m.agent, &m.model, &m.effort) == (part.agent, &part.model, &part.effort))
    }

    /// Gives the failed part `p` of a score to another model, once. Returns whether there is one.
    /// Another agent comes first, then the model whose score is the nearest to that of the last one.
    pub(super) fn retry_part(&mut self, i: usize, p: usize) -> bool {
        let t = &self.threads[i];
        let part = &t.score[p];
        if part.retried || !t.workflow.is_empty() {
            return false;
        }
        let last = part_choice(self, i, p);
        let kind = part.kind.unwrap_or_default();
        let known = self.ranked.get(&kind).into_iter().flatten();
        let known = known.into_iter().find(|m| m.choice() == last);
        let runs = |agent| self.can_run(self.member_for(t, agent), t.home());
        let next = known.and_then(|m| m.score).and_then(|known| {
            let far = |m: &RankedModel| m.score.map_or(f64::MAX, |n| (n - known).abs());
            let own = |m: &RankedModel| m.agent == last.agent;
            let ranks = self.ranks(kind, t.home()).into_iter();
            ranks
                .filter(|m| runs(m.agent) && !(own(m) && m.model == last.model))
                .min_by(|a, b| own(a).cmp(&own(b)).then(far(a).total_cmp(&far(b))))
                .map(|m| m.choice())
        });
        let mut others = self.agents(t.home()).into_iter();
        let other = others.find(|&agent| agent != last.agent && runs(agent));
        let next = match (next, other) {
            (Some(next), None) => next,
            (Some(next), Some(_)) if next.agent != last.agent => next,
            (_, Some(other)) => self.default_choice(other),
            (None, None) => return false,
        };
        let account = self.member_for(t, next.agent).account;
        let named = |c: &Choice| {
            let words = [c.agent.label(), &c.model, &c.effort];
            words.map(str::trim).join(" ").trim_end().to_owned()
        };
        let why = headline(tr(&part.result), 120);
        let text = if why.is_empty() {
            t!(
                "{title} failed with {last}, {next} tries again",
                title = part.title,
                last = named(&last),
                next = named(&next)
            )
        } else {
            t!(
                "{title} failed with {last} ({why}), {next} tries again",
                title = part.title,
                last = named(&last),
                why,
                next = named(&next)
            )
        };
        let t = &mut self.threads[i];
        let part = &mut t.score[p];
        part.agent = next.agent;
        part.account = Some(account);
        part.model = next.model;
        part.effort = next.effort;
        part.retried = true;
        part.status = PartStatus::Waiting;
        part.activity.clear();
        part.result.clear();
        let lead = t.conductor;
        t.push(EntryKind::Step, lead, text);
        true
    }

    pub fn can_play(&self, i: usize) -> bool {
        self.threads.get(i).is_some_and(|t| {
            t.score.iter().enumerate().all(|(p, part)| {
                part.status == PartStatus::Done || self.can_run(self.part_member(i, p), t.home())
            })
        })
    }
}

/// Whether the part waits for its start with a model the user has not named.
fn chosen_by_policy(part: &Part) -> bool {
    let waits = part.status == PartStatus::Waiting && part.session.is_empty();
    waits && part.kind.is_some() && !part.named && !part.retried
}

pub(crate) fn score_fault(m: Member) -> String {
    t!(
        "{agent} is unavailable. Check the agent and its sign-in.",
        agent = m.agent.label()
    )
}

impl Stage {
    pub fn play(&mut self, thread: u64) {
        let Some(i) = self.find(thread) else { return };
        let t = &self.threads[i];
        if t.away.is_some() || self.busy(thread) || t.score.is_empty() || !self.can_play(i) {
            return;
        }
        for p in 0..t.score.len() {
            if self.threads[i].score[p].status == PartStatus::Done {
                continue;
            }
            let member = self.part_member(i, p);
            let part = &mut self.threads[i].score[p];
            part.account = Some(member.account);
            let ended = matches!(part.status, PartStatus::Failed | PartStatus::Stopped);
            if ended && !self.retry_conflict(i, p) {
                let part = &mut self.threads[i].score[p];
                part.status = PartStatus::Waiting;
                part.retried = false;
                part.result.clear();
                self.renew(i, p)
            }
        }
        prompted(self, i, false);
        self.saves.push(thread);
        self.threads[i].phase = Phase::Playing;
        self.limited_ns.remove(&thread);
        advance(self, i);
    }
}

/// Starts the parts that are due. Returns whether the time limit has ended the run instead.
pub(super) fn advance(g: &mut Stage, i: usize) -> bool {
    let id = g.threads[i].id;
    let over = g.limit_ns(id).is_some_and(|at| g.now_ns >= at);
    let mut held = false;
    for p in cued(&g.threads[i].score) {
        if over {
            held = true;
            break;
        }
        let t = &g.threads[i];
        let playing = |part: &Part| part.status == PartStatus::Playing;
        if t.lanes.single && t.score.iter().any(playing) {
            break;
        }
        let member = g.part_member(i, p);
        if !g.can_run(member, g.threads[i].home()) {
            let others = g.available.iter().any(|m| m.agent == member.agent);
            let part = &mut g.threads[i].score[p];
            part.status = PartStatus::Failed;
            part.result = if others && !g.available.contains(&member) {
                let name = member.agent.label();
                t!(
                    "The {name} account of this step no longer exists. Choose another one.",
                    name
                )
            } else {
                score_fault(member)
            };
            continue;
        }
        if !g.prepare(i, p) {
            start_part(g, i, p)
        }
    }
    g.merge_ends(i);
    let done = all_done(&g.threads[i].score) && !g.busy(id);
    if done && g.threads[i].workflow.is_empty() {
        let lead = g.threads[i].lead();
        if !g.can_run(lead, g.threads[i].home()) {
            g.threads[i].phase = Phase::Idle;
            g.threads[i].push(EntryKind::Fault, lead.agent, score_fault(lead));
            return false;
        }
        g.threads[i].phase = Phase::Finale;
        let text = finale_prompt(&g.threads[i].score);
        queue(g, i, &text);
    } else if !g.busy(id) {
        g.threads[i].phase = Phase::Idle;
        if held {
            g.pause(i);
            crate::cue::finish_cues(g, id, Outcome::Stopped);
            return true;
        }
    }
    false
}

/// Starts a part whose folder is ready.
pub(super) fn start_part(g: &mut Stage, i: usize, p: usize) {
    let t = &g.threads[i];
    let (prompt, fresh_prompt) = if t.workflow.is_empty() {
        let mut prompt = part_prompt(&t.score, p, "") + &t.place_note(p);
        if t.score[p].retried {
            prompt.push_str("\n\nAnother agent has started this work and failed. Look at the state of the folder first, some of it may be done.")
        }
        (prompt, String::new())
    } else {
        g.step_prompts(i, p)
    };
    let part = &mut g.threads[i].score[p];
    let first = part.cue.is_empty() && part.result.is_empty();
    part.status = PartStatus::Playing;
    part.activity.clear();
    part.result.clear();
    let mut job = part_job(g, i, p, prompt, fresh_prompt);
    if first {
        job.attachment = g.enclosed.get(&job.seat.thread).cloned()
    }
    g.jobs.push(job)
}

/// The model a part runs with: its own one or that of the settings.
fn part_choice(g: &Stage, i: usize, p: usize) -> Choice {
    let t = &g.threads[i];
    let part = &t.score[p];
    let agent = part.agent;
    let own = Choice {
        agent,
        model: part.model.clone(),
        effort: part.effort.clone(),
    };
    if !own.model.is_empty() || !own.effort.is_empty() {
        own
    } else if t.workflow.is_empty() {
        run_choice(g, i, agent)
    } else {
        g.default_choice(agent)
    }
}

pub(super) fn part_job(g: &Stage, i: usize, p: usize, prompt: String, fresh_prompt: String) -> Job {
    let t = &g.threads[i];
    let part = &t.score[p];
    let agent = part.agent;
    let choice = part_choice(g, i, p);
    Job {
        seat: Seat {
            thread: t.id,
            part: Some(p),
            agent,
            account: g.part_member(i, p).account,
        },
        model: choice.model,
        effort: choice.effort,
        prompt,
        fresh_prompt,
        session: part.session.clone(),
        folder: t.part_folder(p).into(),
        subagents: part.allowance(&t.score),
        mode: t.run_mode().allowed(g.allow_bypass),
        ..Default::default()
    }
}

/// The title of a score as the user reads it, or nothing for another text.
pub fn score_title(text: &str) -> Option<String> {
    match text.strip_prefix("Score with ")? {
        "1 part" => Some(t!("Score with 1 part").into()),
        rest => {
            let n: usize = rest.strip_suffix(" parts")?.parse().ok()?;
            Some(t!("Score with {n} parts", n))
        }
    }
}

/// Puts a new score at the end of the thread. An earlier one becomes a step.
pub(super) fn show_score(t: &mut Thread, agent: Agent, parts: Vec<Part>, title: &str) {
    for entry in &mut t.entries {
        if entry.kind == EntryKind::Score {
            entry.kind = EntryKind::Step;
            entry.rev = entry.rev.wrapping_add(1);
        }
    }
    t.score = parts;
    t.push(EntryKind::Score, agent, title)
}

impl Thread {
    /// The mode of the steps of a workflow.
    pub(super) fn run_mode(&self) -> Mode {
        let own = self.score.first().and_then(|part| part.mode);
        own.unwrap_or(self.mode)
    }

    /// Whether every step of a workflow has ended.
    pub(super) fn workflow_done(&self) -> bool {
        !self.workflow.is_empty() && all_done(&self.score)
    }
}

pub(super) fn take_score(g: &mut Stage, i: usize, agent: Agent) -> bool {
    let agents = g.agents(g.threads[i].home());
    let t = &mut g.threads[i];
    let n = reply_end(t);
    if n == 0 || t.entries[n - 1].kind != EntryKind::Reply {
        return false;
    }
    let text = &t.entries[n - 1].text;
    let Some(Draft { note, mut parts }) = read_score(text, agent) else {
        if text.contains(FENCE) {
            t.push(
                EntryKind::Fault,
                agent,
                mark!("The score could not be read. Ask for it again."),
            );
        }
        return false;
    };
    let reply = &mut t.entries[n - 1];
    reply.text = if note.is_empty() {
        SCORE_READY.into()
    } else {
        note
    };
    reply.rev = reply.rev.wrapping_add(1);
    let title = if parts.len() == 1 {
        mark!("Score with 1 part").into()
    } else {
        format!("Score with {} parts", parts.len())
    };
    let policy = g.policy;
    for part in &mut parts {
        if !agents.contains(&part.agent) {
            (part.agent, part.named) = (agent, false)
        }
        g.choose_model(&g.threads[i], part, policy)
    }
    let t = &mut g.threads[i];
    t.policy = policy;
    show_score(t, agent, parts, &title);
    t.workflow.clear();
    t.leave_copies();
    g.scored.push(t.id);
    for p in 0..g.threads[i].score.len() {
        let account = g.part_member(i, p).account;
        g.threads[i].score[p].account = Some(account)
    }
    true
}
