use crate::*;
use serde_json::Value;

#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum PlanStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct PlanStep {
    pub text: String,
    pub status: PlanStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitChange {
    Retry {
        at_ms: u64,
        delay_ms: u64,
        error: String,
    },
    Resumed,
    Compacting(String),
    CompactionEnded {
        id: String,
        compacted: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TurnWait {
    pub retry_ms: u64,
    pub error: String,
    pub compacting: Option<String>,
    pub(crate) compacted: bool,
}

pub(crate) fn plan_events(body: &Value, field: &str, codex: bool) -> Option<Event> {
    let rows = body[field].as_array()?;
    if rows.len() > 256 {
        return None;
    }
    let mut steps = Vec::with_capacity(rows.len());
    for row in rows {
        let text = text_at(row, if codex { "step" } else { "content" }).trim();
        if text.is_empty() || text.len() > 4096 {
            return None;
        }
        let status = match text_at(row, "status") {
            "completed" => PlanStatus::Completed,
            "pending" => PlanStatus::Pending,
            "inProgress" if codex => PlanStatus::InProgress,
            "in_progress" if !codex => PlanStatus::InProgress,
            _ => return None,
        };
        steps.push(PlanStep {
            text: text.into(),
            status,
        });
    }
    Some(Event::Plan(steps))
}

pub(crate) fn turn_finished(g: &mut Stage, thread: u64) {
    g.heard_ns.remove(&thread);
    if g.waits.remove(&thread).is_some_and(|w| w.compacted) {
        g.waits.insert(
            thread,
            TurnWait {
                compacted: true,
                ..Default::default()
            },
        );
    }
}

pub(crate) fn wait_changed(g: &mut Stage, seat: Seat, change: WaitChange) {
    let mut w = g.waits.remove(&seat.thread).unwrap_or_default();
    match change {
        WaitChange::Retry {
            at_ms,
            delay_ms,
            mut error,
        } => {
            let at = if at_ms > 0 {
                at_ms
            } else {
                g.usage.now_ms.saturating_add(delay_ms)
            };
            w.retry_ms = if at <= 9223372036854 { at } else { 0 };
            if error.len() > 4096 {
                error.truncate(error.floor_char_boundary(4096));
                error.push('…')
            }
            w.error = error;
        }
        WaitChange::Resumed => {
            w.retry_ms = 0;
            w.error.clear()
        }
        WaitChange::Compacting(id) => {
            w.compacting = Some(id);
            w.compacted = false
        }
        WaitChange::CompactionEnded { id, compacted } => {
            if w.compacting.as_ref() == Some(&id) {
                w.compacting = None;
                w.compacted = compacted
            }
        }
    }
    if w.retry_ms > 0 || w.compacting.is_some() || w.compacted {
        g.waits.insert(seat.thread, w);
    }
}

pub(crate) fn acp_status(params: &Value, update: &Value, job: &Job, out: &mut Vec<Event>) {
    if text_at(params, "sessionId") != job.session
        || params.get("sessionId").is_some_and(|id| !id.is_string())
        || acp_child(update).is_some()
    {
        return;
    }
    if text_at(update, "sessionUpdate") == "plan" {
        out.extend(plan_events(update, "entries", false));
        return;
    }
    if job.seat.agent != Agent::OpenCode {
        return;
    }
    let meta = &update["_meta"];
    if let Some(r) = meta.get("opencode/retry") {
        if r.is_null() {
            out.push(Event::Waiting(WaitChange::Resumed))
        } else if let Some(ns) = parse_rfc3339(text_at(r, "nextRetryAt"))
            && ns >= 1_000_000
        {
            out.push(Event::Waiting(WaitChange::Retry {
                at_ms: ns as u64 / 1_000_000,
                delay_ms: 0,
                error: text_at(&r["error"], "message").into(),
            }))
        }
    }
    let c = &meta["opencode/compaction"];
    let id = text_at(c, "messageId").to_owned();
    if id.is_empty() {
        return;
    }
    let change = match text_at(c, "status") {
        "started" => WaitChange::Compacting(id),
        "completed" => WaitChange::CompactionEnded {
            id,
            compacted: text_at(c, "reason") == "manual",
        },
        "failed" => WaitChange::CompactionEnded {
            id,
            compacted: false,
        },
        _ => return,
    };
    out.push(Event::Waiting(change))
}

pub(crate) fn codex_compaction(item: &Value, started: bool) -> Vec<Event> {
    let id = text_at(item, "id").to_owned();
    if id.is_empty() {
        return vec![];
    }
    vec![Event::Waiting(if started {
        WaitChange::Compacting(id)
    } else {
        WaitChange::CompactionEnded {
            id,
            compacted: false,
        }
    })]
}

pub(crate) fn claude_plan(v: &Value, block: &Value, out: &mut Vec<Event>) {
    if text_at(block, "name") == "TodoWrite" && v["parent_tool_use_id"].is_null() {
        out.extend(plan_events(&block["input"], "todos", false))
    }
}

pub(crate) fn claude_compaction(v: &Value, out: &mut Vec<Event>) {
    let subtype = text_at(v, "subtype");
    if subtype == "compact_boundary" || subtype == "status" && v.get("status") == Some(&Value::Null)
    {
        out.push(Event::Waiting(WaitChange::CompactionEnded {
            id: String::new(),
            compacted: false,
        }))
    } else if subtype == "status" && text_at(v, "status") == "compacting" {
        out.push(Event::Waiting(WaitChange::Compacting(String::new())))
    }
}

pub(crate) fn pi_retry(v: &Value, out: &mut Vec<Event>) {
    if let Some(delay_ms) = count_at(v, "delayMs") {
        out.push(Event::Waiting(WaitChange::Retry {
            at_ms: 0,
            delay_ms,
            error: text_at(v, "errorMessage").into(),
        }))
    }
}
