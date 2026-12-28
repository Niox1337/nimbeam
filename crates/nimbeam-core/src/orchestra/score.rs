use super::stage::queue;
use crate::*;

pub(crate) const FENCE: &str = "```score";

/// A conductor reply split into its explanation and its parts.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Draft {
    pub note: String,
    pub parts: Vec<Part>,
}

pub fn conductor_brief(prompt: &str, available: &[Agent]) -> String {
    let names: Vec<_> = available.iter().map(|a| a.program()).collect();
    let example = names.first().copied().unwrap_or_default();
    let slash = prompt.starts_with('/');
    let place = if slash { "above" } else { "below" };
    let brief = format!(
        "You are the conductor of a group of coding agents. Look at the project as needed, but do not change any file. Split the request {place} into a small number of self-contained parts, then stop.\n\nAvailable agents: {}\n\n\
         Reply with one or two sentences that explain the split, followed by one fenced block in exactly this form:\n\n\
         {FENCE}\n[{{\"title\": \"Short name\", \"agent\": \"{example}\", \"prompt\": \"Complete instructions\", \"after\": []}}]\n```\n\n\
         \"after\" holds the zero-based positions of earlier parts that must finish first. Parts that can run at the same time must not touch the same files. Each agent sees only its own prompt and the results of the parts it waits for. Use one part when the request does not need more.",
        names.join(", ")
    );
    if slash {
        format!("{prompt}\n\n{brief}")
    } else {
        format!("{brief}\n\nRequest:\n{prompt}")
    }
}

pub fn read_score(reply: &str) -> Option<Draft> {
    use serde_json::Value;
    let (note, block) = reply.split_once(FENCE)?;
    let (body, _) = block.split_once("\n```")?;
    let items: Vec<Value> = serde_json::from_str(body).ok()?;
    if items.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let agent = Agent::parse(text_at(item, "agent"))?;
        let prompt = text_at(item, "prompt");
        if prompt.is_empty() {
            return None;
        }
        let mut cue = Vec::new();
        match item.get("after") {
            Some(Value::Array(after)) => {
                for index in after {
                    let from = usize::try_from(index.as_u64()?).ok()?;
                    if from >= i {
                        return None;
                    }
                    cue.push(from);
                }
            }
            Some(Value::String(s)) if !s.is_empty() => return None,
            Some(Value::Object(o)) if !o.is_empty() => return None,
            _ => {}
        }
        let title = text_at(item, "title");
        parts.push(Part {
            title: headline(if title.is_empty() { prompt } else { title }, 80),
            agent,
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
    score
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            p.status == PartStatus::Waiting
                && p.cue
                    .iter()
                    .all(|&k| score.get(k).is_some_and(|q| q.status == PartStatus::Done))
        })
        .map(|(i, _)| i)
        .collect()
}

pub fn part_prompt(score: &[Part], ix: usize) -> String {
    let Some(part) = score.get(ix) else {
        return String::new();
    };
    let mut out = part.prompt.clone();
    if !out.starts_with('/') {
        out.push_str("\n\nYour last message is all that the other agents receive. End with a short report of what you changed, how you checked it and what is still open.");
    }
    for &from in &part.cue {
        let Some(p) = score.get(from) else {
            return String::new();
        };
        out.push_str(&format!("\n\nResult of \"{}\":\n", p.title));
        out.push_str(&p.result);
    }
    out
}

pub fn finale_prompt(score: &[Part]) -> String {
    let mut out = String::from(
        "Every part has finished. Check the combined work against the original request and give a short summary for the user. Name anything that is missing. Do not write another score.\n",
    );
    for (i, p) in score.iter().enumerate() {
        out.push_str(&format!(
            "\n\nPart {i}, \"{}\", by {}:\n",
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
        if agent == t.conductor {
            return t.lead();
        }
        self.available
            .iter()
            .copied()
            .find(|m| m.agent == agent)
            .unwrap_or(Member { agent, account: 0 })
    }

    pub fn can_run(&self, m: Member) -> bool {
        self.available.contains(&m) && self.signed.get(&m.key()) != Some(&false)
    }

    pub fn can_play(&self, i: usize) -> bool {
        self.threads.get(i).is_some_and(|t| {
            t.score.iter().enumerate().all(|(p, part)| {
                part.status == PartStatus::Done || self.can_run(self.part_member(i, p))
            })
        })
    }
}

pub(crate) fn score_fault(m: Member) -> String {
    format!(
        "{} is unavailable. Check the agent and its sign-in.",
        m.agent.label()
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
            if matches!(part.status, PartStatus::Failed | PartStatus::Stopped) {
                part.status = PartStatus::Waiting
            }
        }
        prompted(self, i, false);
        self.saves.push(thread);
        self.threads[i].phase = Phase::Playing;
        advance(self, i);
    }
}

pub(super) fn advance(g: &mut Stage, i: usize) {
    let id = g.threads[i].id;
    for p in cued(&g.threads[i].score) {
        let member = g.part_member(i, p);
        if !g.can_run(member) {
            let part = &mut g.threads[i].score[p];
            part.status = PartStatus::Failed;
            part.result = score_fault(member);
            continue;
        }
        let part = &mut g.threads[i].score[p];
        part.status = PartStatus::Playing;
        part.activity.clear();
        let agent = part.agent;
        let choice = run_choice(g, i, agent);
        let t = &g.threads[i];
        g.jobs.push(Job {
            seat: Seat {
                thread: id,
                part: Some(p),
                agent,
                account: member.account,
            },
            model: choice.model,
            effort: choice.effort,
            prompt: part_prompt(&t.score, p),
            folder: t.folder.clone(),
            mode: g.effective_mode(t.mode, agent),
            ..Default::default()
        });
    }
    if all_done(&g.threads[i].score) {
        let lead = g.threads[i].lead();
        if !g.can_run(lead) {
            g.threads[i].phase = Phase::Idle;
            g.threads[i].push(EntryKind::Fault, lead.agent, score_fault(lead));
            return;
        }
        g.threads[i].phase = Phase::Finale;
        let text = finale_prompt(&g.threads[i].score);
        queue(g, i, &text);
    } else if !g.busy(id) {
        g.threads[i].phase = Phase::Idle
    }
}

pub(super) fn take_score(g: &mut Stage, i: usize, agent: Agent) -> bool {
    let t = &mut g.threads[i];
    let n = reply_end(t);
    if n == 0 || t.entries[n - 1].kind != EntryKind::Reply {
        return false;
    }
    let text = &t.entries[n - 1].text;
    let Some(Draft { note, parts }) = read_score(text) else {
        if text.contains(FENCE) {
            t.push(
                EntryKind::Fault,
                agent,
                "The score could not be read. Ask for it again.",
            );
        }
        return false;
    };
    for entry in t.entries.iter_mut().take(n) {
        if entry.kind == EntryKind::Score {
            entry.kind = EntryKind::Step;
            entry.rev = entry.rev.wrapping_add(1);
        }
    }
    let reply = &mut t.entries[n - 1];
    reply.text = if note.is_empty() {
        "The score is ready.".into()
    } else {
        note
    };
    reply.rev = reply.rev.wrapping_add(1);
    let count = parts.len();
    t.score = parts;
    t.push(
        EntryKind::Score,
        agent,
        if count == 1 {
            "Score with 1 part".into()
        } else {
            format!("Score with {count} parts")
        },
    );
    g.scored.push(t.id);
    true
}
