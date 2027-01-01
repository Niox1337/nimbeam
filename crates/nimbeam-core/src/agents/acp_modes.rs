use crate::*;
use nimbeam_locale::t;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ReportedMode {
    pub member: Member,
    pub name: String,
    pub mode: Option<Mode>,
}

pub(crate) fn acp_auto(agent: Agent) -> &'static str {
    match agent {
        Agent::Antigravity
        | Agent::WorkBuddy
        | Agent::Qwen
        | Agent::Qoder
        | Agent::TRAE
        | Agent::MiniMax => "auto",
        Agent::Copilot => "assisted",
        Agent::Kimi => "yolo",
        _ => "",
    }
}

pub(crate) fn acp_bypass(agent: Agent, select: &AcpSelect) -> &'static str {
    match agent {
        Agent::Gemini | Agent::Qwen => "yolo",
        Agent::PiRust => "bypass",
        Agent::Copilot => "allow-all",
        Agent::WorkBuddy | Agent::MiniMax => "bypassPermissions",
        Agent::Qoder if select.current == "yolo" || offers_mode(select, "yolo") => "yolo",
        Agent::Qoder | Agent::TRAE => "bypass_permissions",
        Agent::Kimi => "auto",
        _ => "",
    }
}

pub(crate) fn offers_mode(select: &AcpSelect, id: &str) -> bool {
    !id.is_empty() && select.items.iter().any(|item| item.id == id)
}

pub(crate) fn offers_auto(select: &AcpSelect, agent: Agent) -> bool {
    offers_mode(select, acp_auto(agent)) && (agent != Agent::Kimi || offers_mode(select, "auto"))
}

pub(crate) fn acp_permissions(result: &Value, agent: Agent) -> Option<AcpSelect> {
    let modes = &result["modes"];
    let mut legacy = None;
    if agent != Agent::MiniMax && modes["availableModes"].is_array() {
        legacy = Some(AcpSelect {
            current: text_at(modes, "currentModeId").into(),
            items: acp_items(&modes["availableModes"], "id"),
            ..Default::default()
        });
        if !agent.has_plan() {
            return legacy;
        }
    }
    for entry in rows(&result["configOptions"]) {
        let id = text_at(entry, "id");
        if id.is_empty() {
            continue;
        }
        let category = text_at(entry, "category");
        if agent == Agent::MiniMax {
            if category != "_permission" || id != "permissionMode" {
                continue;
            }
        } else if category != "mode" {
            continue;
        }
        if entry.get("type").is_some() && text_at(entry, "type") != "select" {
            continue;
        }
        let list = entry.get("options")?;
        if !list.is_array() {
            continue;
        }
        return Some(AcpSelect {
            id: id.into(),
            current: text_at(entry, "currentValue").into(),
            items: acp_items(list, "value"),
        });
    }
    legacy.or_else(|| {
        result.get("modes").map(|m| AcpSelect {
            current: text_at(m, "currentModeId").into(),
            ..Default::default()
        })
    })
}

fn acp_select(job: &Job, id: &str) -> Event {
    if !job.acp.mode.id.is_empty() {
        return acp_set(job, 3, &job.acp.mode, id);
    }
    acp_call(
        3,
        "session/set_mode",
        &format!(
            r#""sessionId":{},"modeId":{}"#,
            encode(&job.session),
            encode(id)
        ),
    )
}

pub(crate) fn acp_mode(job: &mut Job) -> Option<Event> {
    let agent = job.seat.agent;
    let select = &job.acp.mode;
    let special = if job.mode == Mode::Bypass {
        acp_bypass(agent, select)
    } else {
        acp_auto(agent)
    };
    job.acp.judged = job.mode == Mode::Auto && !offers_auto(select, agent);
    if matches!(job.mode, Mode::Bypass | Mode::Auto)
        && !job.acp.judged
        && offers_mode(select, special)
    {
        return (select.current != special).then(|| acp_select(job, special));
    }
    let profile = agent.profile();
    let wanted = if job.mode == Mode::ReadOnly {
        profile.read_modes
    } else {
        profile.edit_modes
    };
    if needs_plan(job) {
        for id in wanted {
            if !offers_mode(select, id) {
                continue;
            }
            if select.current == *id {
                return None;
            }
            let request = acp_select(job, id);
            job.acp.waiting = "3".into();
            job.acp.mode.current.clear();
            return Some(request);
        }
        return Some(Event::Fault(t!(
            "{agent} did not offer Plan.",
            agent = profile.label
        )));
    }
    if wanted.contains(&select.current.as_str()) {
        return None;
    }
    if agent == Agent::Antigravity && select.items.is_empty() {
        let id = wanted.first().copied().unwrap_or("default");
        if select.current != id {
            return Some(acp_select(job, id));
        }
    }
    for id in wanted {
        if offers_mode(select, id) {
            return Some(acp_select(job, id));
        }
    }
    if select.current != "default" && offers_mode(select, "default") {
        return Some(acp_select(job, "default"));
    }
    if job.mode != Mode::Bypass
        && !select.current.is_empty()
        && (select.current == acp_bypass(agent, select) || select.current == acp_auto(agent))
    {
        return Some(Event::Fault(t!(
            "{agent} did not offer a safe permission mode.",
            agent = agent.label()
        )));
    }
    None
}

impl Agent {
    pub fn auto_edit(self) -> bool {
        matches!(
            self,
            Self::Claude
                | Self::Codex
                | Self::Antigravity
                | Self::WorkBuddy
                | Self::Gemini
                | Self::Qoder
                | Self::Qwen
        )
    }

    pub fn has_plan(self) -> bool {
        matches!(
            self,
            Self::OpenCode | Self::Gemini | Self::Copilot | Self::Qoder | Self::TRAE
        )
    }
}

pub(crate) fn needs_plan(job: &Job) -> bool {
    job.mode == Mode::ReadOnly && !job.compact && job.seat.agent.has_plan()
}

pub(crate) fn refuse_plan(job: &mut Job, out: &mut Vec<Event>) {
    job.acp.waiting.clear();
    out.push(Event::Fault(t!(
        "{agent} did not accept Plan.",
        agent = job.seat.agent.label()
    )));
    out.push(Event::Finished);
}

pub(crate) fn plan_reply(id: &str, result: &Value, job: &mut Job) -> bool {
    let Some(fields) = result.as_object() else {
        return false;
    };
    let plan = job.seat.agent.profile().read_modes;
    if !job.acp.mode.id.is_empty() {
        return acp_permissions(result, job.seat.agent).is_some_and(|mode| {
            mode.id == job.acp.mode.id
                && plan.contains(&mode.current.as_str())
                && offers_mode(&mode, &mode.current)
        });
    }
    if id == "3" {
        if fields.keys().any(|k| k != "_meta") {
            return false;
        }
        if job.acp.mode.current.is_empty() {
            let Some(&wanted) = plan.first() else {
                return false;
            };
            job.acp.mode.current = wanted.into();
        }
    }
    plan.contains(&job.acp.mode.current.as_str())
}

pub(crate) fn acp_current(update: &Value, job: &mut Job, out: &mut Vec<Event>) {
    let id = text_at(update, "currentModeId");
    if id.len() > 256 || id.trim().is_empty() || job.acp.reported == id {
        return;
    }
    let agent = job.seat.agent;
    let select = &job.acp.mode;
    let profile = agent.profile();
    let edit = profile.edit_modes.contains(&id);
    let mode = if profile.read_modes.contains(&id) && (!edit || job.mode == Mode::ReadOnly) {
        Some(Mode::ReadOnly)
    } else if edit {
        Some(if job.acp.judged {
            Mode::Auto
        } else {
            Mode::Ask
        })
    } else if id == acp_auto(agent) {
        Some(Mode::Auto)
    } else if id == acp_bypass(agent, select) {
        Some(Mode::Bypass)
    } else {
        None
    };
    let name = headline(
        select
            .items
            .iter()
            .find(|item| item.id == id)
            .map_or(id, |item| &item.name),
        80,
    );
    if agent != Agent::MiniMax {
        job.acp.mode.current = id.into()
    }
    job.acp.reported = id.into();
    out.push(Event::CurrentMode(ReportedMode {
        member: job.seat.member(),
        name,
        mode,
    }));
}
