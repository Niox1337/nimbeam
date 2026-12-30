use crate::*;
use nimbeam_locale::mark;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct QueueState {
    pub editing: HashMap<u64, u64>,
    /// The threads whose queue goes on when the edit of its first prompt ends.
    pub held: HashSet<u64>,
    pub(crate) turns: Vec<RunningTurn>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct RunningTurn {
    pub(crate) seat: Seat,
    pub(crate) turn: String,
    pub(crate) pending: Option<u64>,
    pub(crate) request: String,
    pub(crate) serial: u64,
    pub(crate) closed: bool,
    pub(crate) refused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Steering {
    Ready(String),
    Reply {
        request: String,
        accepted: bool,
        turn: String,
    },
}

impl QueueState {
    pub fn active(&self, thread: u64) -> Option<usize> {
        self.turns.iter().position(|r| r.seat.thread == thread)
    }
    pub fn sending(&self, thread: u64) -> Option<u64> {
        self.turns[self.active(thread)?].pending
    }
    /// Whether Claude has a steering prompt that it did not take up before the result of a turn.
    /// It answers that prompt in another turn.
    pub(crate) fn answers_later(&self, seat: Seat) -> bool {
        seat.agent == Agent::Claude
            && self
                .turns
                .iter()
                .any(|run| run.seat == seat && !run.closed && !run.request.is_empty())
    }
    /// Whether the agent refused a queued prompt or may already have it.
    pub fn paused(&self, thread: u64) -> bool {
        self.active(thread)
            .is_some_and(|i| !self.turns[i].request.is_empty() || self.turns[i].refused)
    }
}

impl Stage {
    pub fn can_steer(&self, thread: u64, item: &Queued) -> bool {
        let Some(k) = self.prompts.active(thread) else {
            return false;
        };
        let run = &self.prompts.turns[k];
        !run.closed
            && run.pending.is_none()
            && run.seat.member() == item.setup.lead()
            && !self.stops.contains(&thread)
            && self.prompts.editing.get(&thread) != Some(&item.id)
            && !item.prompt.text.trim().starts_with('/')
    }

    pub fn steer(&mut self, thread: u64, ticket: u64) -> bool {
        let Some(i) = self.find(thread) else {
            return false;
        };
        let Some(k) = self.prompts.active(thread) else {
            return false;
        };
        if !self.threads[i]
            .queue
            .iter()
            .any(|item| item.id == ticket && self.can_steer(thread, item))
        {
            return false;
        }
        self.prompts.turns[k].pending = Some(ticket);
        true
    }
}

pub(super) fn steering(g: &mut Stage, i: usize, seat: Seat, event: Steering) {
    match event {
        Steering::Ready(turn) => {
            if !turn.is_empty()
                && seat.part.is_none()
                && g.live.contains(&seat)
                && !g.usage.compacting.contains(&seat)
                && g.prompts.active(seat.thread).is_none()
            {
                g.prompts.turns.push(RunningTurn {
                    seat,
                    turn,
                    ..Default::default()
                });
            }
        }
        Steering::Reply {
            request,
            accepted,
            turn,
        } => {
            let Some(k) = g.prompts.active(seat.thread) else {
                return;
            };
            let run = &mut g.prompts.turns[k];
            if run.seat != seat || request.is_empty() || request != run.request {
                return;
            }
            let Some(ticket) = run.pending.take() else {
                return;
            };
            run.request.clear();
            if !accepted || (seat.agent == Agent::Codex && turn != run.turn) {
                run.refused = true;
                g.threads[i].push(
                    EntryKind::Step,
                    seat.agent,
                    mark!("The prompt stayed in the queue."),
                );
                g.saves.push(seat.thread);
                return;
            }
            let Some(prompt) = g.take_prompt(i, ticket) else {
                return;
            };
            let t = &mut g.threads[i];
            t.plan.clear();
            // Codex and Pi finish the message they write before they read the prompt.
            if !matches!(seat.agent, Agent::Codex | Agent::Pi) {
                t.close_reply()
            }
            t.entries.push(Entry {
                kind: EntryKind::Prompt,
                agent: seat.agent,
                account: seat.account,
                text: prompt.request(),
                from: prompt.from,
                ..Default::default()
            });
        }
    }
}

pub(crate) fn steering_line(g: &mut Stage, job: &mut Job) -> String {
    use serde_json::json;
    let seat = job.seat;
    let Some(k) = g.prompts.active(seat.thread) else {
        return String::new();
    };
    let Some(i) = g.find(seat.thread) else {
        return String::new();
    };
    let run = &mut g.prompts.turns[k];
    let Some(ticket) = run.pending else {
        return String::new();
    };
    if run.closed || !run.request.is_empty() || run.seat != seat {
        return String::new();
    }
    let Some(item) = g.threads[i]
        .queue
        .iter()
        .find(|item| item.id == ticket && item.setup.lead() == seat.member())
    else {
        return String::new();
    };
    let hi = (ticket << 16) | 0x7000 | (run.serial & 0xfff);
    let lo = (seat.thread & 0x3fff_ffff_ffff_ffff) | 0x8000_0000_0000_0000;
    let id = format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        hi >> 32,
        hi >> 16 & 0xffff,
        hi & 0xffff,
        lo >> 48,
        lo & 0xffff_ffff_ffff
    );
    let text = item.prompt.request();
    let line = match seat.agent {
        Agent::Claude => format!(
            "{}\n",
            json!({"type":"user","uuid":id,"parent_tool_use_id":null,"message":{"role":"user","content":text}})
        ),
        Agent::Codex => format!(
            "{}\n",
            json!({"id":id,"method":"turn/steer","params":{"threadId":job.session,"expectedTurnId":run.turn,"input":[{"type":"text","text":text}]}})
        ),
        Agent::Pi => format!("{}\n", json!({"id":id,"type":"steer","message":text})),
        Agent::OpenCode if job.steering && job.session == run.turn => {
            let input = ImagePrompt {
                session: job.session.clone(),
                text,
                prompt: item.prompt.clone(),
                steer: id.clone(),
            };
            if job.image && !item.prompt.files.is_empty() {
                job.preparing = Some(input);
                String::new()
            } else {
                job.steer_id = id.clone();
                input.line("")
            }
        }
        _ => return String::new(),
    };
    run.serial = run.serial.wrapping_add(1);
    run.request = id;
    line
}
