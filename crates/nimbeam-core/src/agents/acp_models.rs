use crate::*;
use nimbeam_locale::t;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcpOptions {
    pub(crate) waiting: String,
    pub(crate) reported: String,
    pub(crate) mode: AcpSelect,
    /// The agent has no Auto mode of its own, so Nimbeam answers harmless requests.
    pub(crate) judged: bool,
    pub(crate) model: AcpSelect,
    pub(crate) effort: AcpSelect,
    /// What the program says about itself when a session starts, as a message of its own.
    pub(crate) notice: String,
}

impl Default for AcpOptions {
    fn default() -> Self {
        Self {
            waiting: "2".into(),
            reported: Default::default(),
            mode: Default::default(),
            judged: false,
            model: Default::default(),
            effort: Default::default(),
            notice: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct AcpSelect {
    pub(crate) id: String,
    pub(crate) current: String,
    pub(crate) items: Vec<ModelItem>,
}

pub(crate) fn acp_items(list: &Value, field: &str) -> Vec<ModelItem> {
    let mut items = Vec::new();
    for option in rows(list) {
        if option["options"].is_array() {
            items.extend(acp_items(&option["options"], field));
            continue;
        }
        let id = text_at(option, field);
        if !id.is_empty() {
            let mut item = named(id, text_at(option, "name"));
            let meta = &option["_meta"];
            if flag_at(meta, "supportsReasoningEffort") {
                let levels = rows(&meta["reasoningEfforts"]).iter();
                item.levels = levels.map(|level| text_at(level, "id").into()).collect()
            }
            items.push(item)
        }
    }
    items
}

pub(crate) fn acp_options(result: &Value, job: &mut Job) -> Models {
    let agent = job.seat.agent;
    if let Some(mode) = acp_permissions(result, agent) {
        job.acp.mode = mode
    }
    let mut model = AcpSelect::default();
    let mut effort = AcpSelect::default();
    for entry in rows(&result["configOptions"]) {
        if !matches!(text_at(entry, "type"), "" | "select") {
            continue;
        }
        let select = match text_at(entry, "category") {
            "model" if model.id.is_empty() => &mut model,
            "thought_level" if effort.id.is_empty() => &mut effort,
            _ => continue,
        };
        let id = text_at(entry, "id");
        if id.is_empty() {
            continue;
        }
        let Some(list) = entry.get("options") else {
            continue;
        };
        *select = AcpSelect {
            id: id.into(),
            current: text_at(entry, "currentValue").into(),
            items: acp_items(list, "value"),
        };
    }
    let models = &result["models"];
    if model.id.is_empty()
        && let Some(list) = models.get("availableModels")
    {
        model.current = text_at(models, "currentModelId").into();
        model.items = acp_items(list, "modelId");
    }
    if !model.id.is_empty() || !model.items.is_empty() || !job.acp.model.id.is_empty() {
        job.acp.model = model
    }
    job.acp.effort = effort;
    Models {
        agent,
        names: job.acp.model.items.clone(),
        efforts: job.acp.effort.items.clone(),
        ..Models::default()
    }
}

pub(crate) fn acp_set(job: &Job, request: u64, select: &AcpSelect, value: &str) -> Event {
    let session = encode(&job.session);
    let value = encode(value);
    if select.id.is_empty() {
        return acp_call(
            request,
            "session/set_model",
            &format!(r#""sessionId":{session},"modelId":{value}"#),
        );
    }
    acp_call(
        request,
        "session/set_config_option",
        &format!(
            r#""sessionId":{session},"configId":{},"value":{value}"#,
            encode(&select.id)
        ),
    )
}

pub(crate) fn acp_configure(id: &str, job: &mut Job, out: &mut Vec<Event>) {
    if needs_plan(job)
        && !job
            .seat
            .agent
            .profile()
            .read_modes
            .contains(&job.acp.mode.current.as_str())
    {
        return refuse_plan(job, out);
    }
    let model = &job.acp.model;
    if !job.model.is_empty() && !model.items.is_empty() {
        let mut value = &job.model;
        if !offers_mode(model, value)
            && let Some(item) = model.items.iter().rev().find(|item| item.name == job.model)
        {
            value = &item.id;
        }
        if *value != model.current {
            if id == "3" && offers_mode(model, value) {
                job.acp_request = 6;
                out.push(acp_set(job, 6, model, value));
                job.acp.waiting = "6".into();
                job.acp.model.current = value.clone();
                return;
            }
            out.push(Event::Fault(t!(
                "{agent} did not accept model {model}.",
                agent = job.seat.agent.label(),
                model = job.model
            )));
            out.push(Event::Finished);
            return;
        }
    }
    let effort = &job.acp.effort;
    if id != "7" && job.effort != effort.current && offers_mode(effort, &job.effort) {
        job.acp_request = 7;
        out.push(acp_set(job, 7, effort, &job.effort));
        job.acp.waiting = "7".into();
        return;
    }
    if needs_plan(job) {
        out.push(Event::PlanReady)
    }
    job.acp_request = 4;
    let told = job.told || job.instructions.is_empty() || is_command(&job.prompt);
    if !told {
        job.prompt = format!(
            "<instructions>\n{}\n</instructions>\n\n{}",
            job.instructions, job.prompt
        );
    }
    if job.image
        && let Some(prompt) = job.attachment.take()
    {
        job.preparing = Some(ImagePrompt {
            session: job.session.clone(),
            text: job.prompt.clone(),
            prompt,
            ..Default::default()
        });
    } else {
        job.handed = true;
        out.push(acp_prompt(job));
        if job.steering {
            out.push(Event::Steering(Steering::Ready(job.session.clone())))
        }
    }
}
