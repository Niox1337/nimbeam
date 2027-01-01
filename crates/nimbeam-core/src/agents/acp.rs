use crate::*;
use nimbeam_locale::{mark, t};
use serde_json::Value;

pub(crate) fn acp_opening(_: Job) -> String {
    "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":1,\"clientCapabilities\":{\"fs\":{\"readTextFile\":false,\"writeTextFile\":false},\"terminal\":false,\"elicitation\":{\"form\":{}}}}}\n".into()
}

/// The first line of a run whose agent process has already said `hello`.
pub(crate) fn acp_again(hello: &Value, job: &mut Job) -> Option<String> {
    let mut out = Vec::new();
    acp_answered(&serde_json::json!({"result": hello}), "1", job, &mut out);
    match out.pop() {
        Some(Event::Send(line)) if out.is_empty() => Some(line),
        _ => None,
    }
}

pub(crate) fn acp_call(id: u64, method: &str, params: &str) -> Event {
    Event::Send(format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"{method}\",\"params\":{{{params}}}}}\n"
    ))
}

pub(crate) fn acp_reply(ask: Ask, answer: Answer) -> String {
    let options = serde_json::from_str(&ask.input).unwrap_or_default();
    acp_outcome(&ask.id, &options, answer)
}

pub(crate) fn acp_outcome(id: &str, options: &Value, answer: Answer) -> String {
    let wanted = match answer {
        Answer::Allow => "allow_once",
        Answer::Always => "allow_always",
        Answer::Deny => "reject_once",
    };
    acp_chosen(id, acp_option(options, wanted))
}

/// Answers a permission request with the option of this id, or cancels it.
pub(crate) fn acp_chosen(id: &str, option: Option<&str>) -> String {
    let outcome = if let Some(choice) = option {
        format!(r#"{{"outcome":"selected","optionId":{}}}"#, encode(choice))
    } else {
        r#"{"outcome":"cancelled"}"#.into()
    };
    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"outcome\":{outcome}}}}}\n")
}

pub(crate) fn acp_option<'a>(options: &'a Value, kind: &str) -> Option<&'a str> {
    rows(options).iter().find_map(|option| {
        let id = text_at(option, "optionId");
        (text_at(option, "kind") == kind && !id.is_empty()).then_some(id)
    })
}

pub(crate) fn decode_acp(v: Value, job: &mut Job, out: &mut Vec<Event>) {
    decode_acp_request(v, job, out, Default::default())
}
pub(super) fn decode_acp_request(
    mut v: Value,
    job: &mut Job,
    out: &mut Vec<Event>,
    raw: super::wire::Request,
) {
    let method = text_at(&v, "method");
    let id = raw
        .id
        .or_else(|| v.get("id").map(encode))
        .unwrap_or_default();
    if method.is_empty() {
        if job.steering
            && let Some(request) = v["id"].as_str()
        {
            if request.is_empty() || request != job.steer_id || job.preparing.is_some() {
                return;
            }
            job.steer_id.clear();
            let accepted = v.get("method").is_none()
                && v.get("error").is_none()
                && text_at(&v["result"], "outcome") == "injected";
            if accepted {
                settle_message(job, out)
            }
            out.push(Event::Steering(Steering::Reply {
                request: request.into(),
                accepted,
                turn: String::new(),
            }));
            return;
        }
        if (job.steering || job.image) && job.acp_request == 4 && id != "4" {
            return;
        }
        return acp_answered(&v, &id, job, out);
    }
    if !id.is_empty() {
        if method == "elicitation/create" {
            acp_elicit(&v, &id, job, out)
        } else if method == "session/request_permission"
            && let Some(params) = v.get("params")
        {
            let answer = acp_asked(id, params, job, out);
            out.push(answer)
        } else {
            out.push(Event::Send(format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":-32601,\"message\":\"Nimbeam does not support this request.\"}}}}\n")))
        }
        return;
    }
    if method == "$/cancel_request"
        && let Some(request) = raw
            .request_id
            .or_else(|| v["params"].get("requestId").map(encode))
    {
        out.push(Event::Withdrawn(request));
        return;
    }
    if method != "session/update" {
        return;
    }
    let Some(params) = v.get_mut("params") else {
        return;
    };
    let Some(mut update) = params.get_mut("update").map(Value::take) else {
        return;
    };
    let session = text_at(params, "sessionId");
    if !session.is_empty() && !job.session.is_empty() && session != job.session {
        return;
    }
    let event = text_at(&update, "sessionUpdate");
    let mut parent = String::new();
    if let Some(child) = acp_child(&update) {
        parent = text_at(child, "id").into();
        if job.loading || parent.is_empty() || parent == job.session {
            return;
        }
        note_child(job, &parent, text_at(child, "title"), out, "", "");
        if !matches!(
            event,
            "agent_message_chunk" | "tool_call" | "tool_call_update"
        ) {
            return;
        }
    }
    match event {
        "available_commands_update" => acp_commands(&update, job.seat.agent, out),
        "config_option_update" => {
            acp_model_usage(&update, job, out);
            out.push(Event::Models(acp_options(&update, job)))
        }
        "usage_update" => {
            let session = if session.is_empty() {
                &job.session
            } else {
                session
            };
            out.extend(acp_usage(&update, job.seat.agent, session).map(Event::Meter))
        }
        _ if job.loading => {}
        "current_mode_update" => {
            if !job.session.is_empty() && session == job.session {
                acp_current(&update, job, out)
            }
        }
        "plan" | "session_info_update" => acp_status(params, &update, job, out),
        "agent_message_chunk" => {
            let Some(content) = update.get_mut("content") else {
                return;
            };
            let mut text = take_text(content, "text");
            if text.is_empty() {
                let Some(media) = media_text(content) else {
                    return;
                };
                text = format!("\n\n{media}\n\n")
            }
            if text == job.acp.notice {
                return;
            }
            if parent.is_empty() {
                job.said.push_str(&text);
                out.push(Event::Delta(text));
            } else {
                out.push(child_text(&parent, text, true))
            }
        }
        "tool_call" | "tool_call_update" => {
            let tool = text_at(&update, "toolCallId").to_owned();
            let previous = job.calls.remove(&tool);
            let start = event == "tool_call";
            if !start && previous.is_none() {
                return;
            }
            let call = if let Some(old) = previous {
                acp_fields(old, update, true)
            } else {
                update
            };
            if parent.is_empty()
                && let Some(child) = acp_child(&call)
            {
                parent = text_at(child, "id").into()
            }
            if start && parent.is_empty() {
                settle_message(job, out)
            }
            out.push(acp_activity(&call, &parent));
            if !tool.is_empty() && !matches!(text_at(&call, "status"), "completed" | "failed") {
                job.calls.insert(tool, call);
            }
        }
        _ => {}
    }
}

pub(crate) fn signed_out(agent: Agent) -> String {
    t!("{agent} is not signed in.", agent = agent.label())
}

fn acp_error(error: &Value, agent: Agent) -> String {
    let message = text_at(error, "message");
    let lower = message.to_ascii_lowercase();
    if error["code"].as_i64() == Some(-32000)
        || [
            "authenticat",
            "unauthori",
            "not signed in",
            "sign in",
            "sign-in",
            "not logged in",
            "log in",
            "login",
            "auth required",
            "auth failed",
        ]
        .iter()
        .any(|term| lower.contains(term))
    {
        if matches!(agent, Agent::Custom(_)) {
            let first = t!(
                "Sign in to {agent} in a terminal first.",
                agent = agent.label()
            );
            return format!("{first}\n\n{message}").trim().into();
        }
        return format!(
            "{} {}\n\n{message}",
            signed_out(agent),
            t!("Sign in from the settings.")
        )
        .trim()
        .into();
    }
    if message.is_empty() {
        t!("{agent} refused the request.", agent = agent.label())
    } else {
        message.into()
    }
}

/// Takes the servers out of a run whose agent refused them. Its answer may repeat their values.
pub(crate) fn drop_servers(job: &mut Job) -> Event {
    job.servers.clear();
    let label = job.seat.agent.label();
    Event::Step(t!(
        "{label} refused the MCP servers. This run goes on without them.",
        label
    ))
}

fn acp_new(job: &Job) -> Event {
    acp_call(
        2,
        "session/new",
        &format!(
            r#""cwd":{},"mcpServers":{}"#,
            encode(&job.folder),
            acp_servers(job)
        ),
    )
}

fn acp_fresh(job: &mut Job) -> Event {
    job.session.clear();
    job.told = false;
    job.loading = false;
    job.prompt = std::mem::take(&mut job.fresh_prompt);
    acp_new(job)
}

fn acp_session(result: &Value, job: &mut Job) -> Event {
    if job.session.is_empty() {
        return acp_new(job);
    }
    let mut resume = job.seat.agent == Agent::Antigravity && !job.compact;
    if let Some(caps) = result.get("agentCapabilities") {
        resume |= caps["sessionCapabilities"].get("resume").is_some();
        job.loading = !resume && flag_at(caps, "loadSession");
    }
    if !resume && !job.loading {
        return acp_fresh(job);
    }
    acp_open(job)
}

fn acp_open(job: &Job) -> Event {
    acp_call(
        2,
        if job.loading {
            "session/load"
        } else {
            "session/resume"
        },
        &format!(
            r#""sessionId":{},"cwd":{},"mcpServers":{}"#,
            encode(&job.session),
            encode(&job.folder),
            acp_servers(job)
        ),
    )
}

fn acp_cached(result: &Value) -> bool {
    rows(&result["authMethods"])
        .iter()
        .any(|m| text_at(m, "id") == "cached_token")
}

pub(crate) fn acp_prompt(job: &Job) -> Event {
    acp_call(
        4,
        "session/prompt",
        &format!(
            r#""sessionId":{},"prompt":[{{"type":"text","text":{}}}]"#,
            encode(&job.session),
            encode(&job.prompt)
        ),
    )
}

fn acp_answered(v: &Value, id: &str, job: &mut Job, out: &mut Vec<Event>) {
    let agent = job.seat.agent;
    if needs_plan(job) && matches!(id, "2" | "3" | "6" | "7") {
        if job.acp.waiting != id {
            return;
        }
        job.acp.waiting.clear();
    }
    if let Some(error) = v.get("error") {
        let lost = agent == Agent::Antigravity && error["code"].as_i64() == Some(-32002);
        if id == "2"
            && !lost
            && !job.servers.is_empty()
            && !acp_error(error, agent).starts_with(&signed_out(agent))
        {
            job.refused = std::mem::take(&mut job.servers);
            out.push(if job.session.is_empty() {
                acp_new(job)
            } else {
                acp_open(job)
            });
            return;
        }
        if id == "2"
            && !job.session.is_empty()
            && !job.fresh_prompt.is_empty()
            && (lost || agent != Agent::Antigravity)
        {
            job.acp.waiting = "2".into();
            job.servers.append(&mut job.refused);
            out.push(acp_fresh(job));
            return;
        }
        settle_message(job, out);
        if id == "3" && needs_plan(job) {
            return refuse_plan(job, out);
        }
        let message = acp_error(error, agent);
        let auth = message.starts_with(&signed_out(agent));
        if id == "3"
            && job.mode == Mode::Bypass
            && offers_mode(&job.acp.mode, acp_bypass(agent, &job.acp.mode))
            && !auth
        {
            out.push(Event::Step(
                mark!("Bypass mode was refused. Approving individual requests.").into(),
            ));
            return acp_configure("3", job, out);
        }
        out.push(Event::Fault(if id == "6" && !auth {
            t!(
                "{agent} refused model {model}. {message}",
                agent = agent.label(),
                model = job.model,
                message
            )
        } else {
            message
        }));
        out.push(Event::Finished);
        return;
    }
    let result = &v["result"];
    match id {
        "1" => {
            job.hello = result.clone();
            if !flag_at(&result["agentCapabilities"]["mcpCapabilities"], "http") {
                job.servers.retain(|s| s.url.is_empty())
            }
            job.image = flag_at(&result["agentCapabilities"]["promptCapabilities"], "image");
            job.steering =
                agent == Agent::OpenCode && flag_at(&result["_meta"]["steering"], "supported");
            job.acp_request = 2;
            let start = acp_session(result, job);
            if job.compact && job.session.is_empty() {
                out.push(Event::Fault(
                    mark!("The session could not be resumed.").into(),
                ));
                out.push(Event::Finished);
                return;
            }
            if agent == Agent::Grok && acp_cached(result) {
                job.acp_request = 5;
                job.after_sign_in = Some(start);
                out.push(acp_call(5, "authenticate", r#""methodId":"cached_token""#));
            } else {
                out.push(start)
            }
        }
        "5" => {
            if let Some(start) = job.after_sign_in.take() {
                job.acp_request = 2;
                out.push(start)
            }
        }
        "2" => {
            job.loading = false;
            let new = job.session.is_empty();
            if new {
                job.session = text_at(result, "sessionId").into()
            }
            if job.session.is_empty() {
                out.push(Event::Fault(t!(
                    "{agent} did not return a session ID.",
                    agent = agent.label()
                )));
                out.push(Event::Finished);
                return;
            }
            job.acp.notice = text_at(&result["_meta"]["piAcp"], "startupInfo").into();
            if !std::mem::take(&mut job.refused).is_empty() {
                out.push(drop_servers(job))
            }
            out.push(Event::Session(job.session.clone()));
            acp_model_usage(result, job, out);
            if needs_plan(job) {
                job.acp.mode = AcpSelect::default()
            }
            let mut list = acp_options(result, job);
            if new {
                list.default.clone_from(&job.acp.model.current);
                list.level.clone_from(&job.acp.effort.current)
            }
            if job.listing {
                out.push(Event::Models(list));
                let caps = &job.hello["agentCapabilities"]["sessionCapabilities"];
                let session = format!(r#""sessionId":{}"#, encode(&job.session));
                out.push(if caps.get("delete").is_some() {
                    acp_call(8, "session/delete", &session)
                } else {
                    Event::Finished
                });
                return;
            }
            if let Some(mode) = acp_mode(job) {
                job.acp_request = 3;
                let failed = matches!(mode, Event::Fault(_));
                out.push(mode);
                if failed {
                    out.push(Event::Finished)
                }
            } else {
                acp_configure("3", job, out)
            }
            out.push(Event::Models(list))
        }
        "3" | "6" | "7" => {
            if needs_plan(job) && !plan_reply(id, result, job) {
                return refuse_plan(job, out);
            }
            let list = result
                .get("configOptions")
                .map(|_| acp_options(result, job));
            acp_configure(id, job, out);
            out.extend(list.map(Event::Models));
        }
        "4" => {
            job.acp_request = 0;
            settle_message(job, out);
            if !job.instructions.is_empty() && !job.told && !is_command(&job.prompt) {
                out.push(Event::Told(job.instructions.clone()))
            }
            let reason = text_at(result, "stopReason");
            if reason != "end_turn" {
                out.push(Event::Fault(t!(
                    "The turn did not finish ({reason}).",
                    reason
                )))
            }
            out.push(Event::Finished)
        }
        "8" => out.push(Event::Finished),
        _ => {}
    }
}

pub(crate) fn acp_fields(previous: Value, part: Value, tool: bool) -> Value {
    let mut merged = match previous {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    if let Value::Object(mut fields) = part {
        if tool {
            fields.retain(|_, v| !v.is_null());
            if let Some(input) = fields.get_mut("rawInput")
                && input.is_object()
                && let Some(old) = merged.shift_remove("rawInput")
            {
                *input = acp_fields(old, input.take(), false);
            }
        }
        merged.retain(|name, _| !fields.contains_key(name));
        merged.extend(fields);
    }
    Value::Object(merged)
}
