use crate::*;
use serde_json::Value;
use std::{fs, io};

pub(crate) const PI_LOGO: &str = r#"<svg viewBox="0 0 16 16"><path fill="currentColor" d="M1 1H11.7692V7.9999H8.17942V11.4999H4.58982V15H1V1ZM4.58982 4.50005V7.9999H8.17942V4.50005H4.58982Z"/><path fill="currentColor" d="M11.7692 7.46154H15V15H11.7692V7.46154Z"/></svg>"#;

pub(crate) fn pi_profile() -> Profile {
    Profile {
        label: "Pi",
        program: "pi",
        logo: PI_LOGO,
        edit_modes: &[],
        read_modes: &[],
        sign_in: &[],
        sign_in_word: "/login",
        signed_in: &[],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: pi_arguments,
        opening: pi_opening,
        reply: pi_reply,
        decode: decode_pi,
    }
}

fn pi_arguments(job: Job) -> Vec<String> {
    let mut args = vec!["--mode".into(), "rpc".into()];
    let resumed = !job.session.is_empty();
    if resumed {
        args.extend(["--session".into(), job.session])
    }
    if !job.model.is_empty() {
        args.extend(["--model".into(), job.model])
    }
    if !job.effort.is_empty() {
        args.extend(["--thinking".into(), job.effort])
    }
    if job.compact {
        args.push("--no-mcp".into())
    } else if job.mode == Mode::ReadOnly {
        args.extend(["--tools", "read,grep,find,ls", "--no-mcp"].map(String::from))
    } else if resumed {
        // Pi restores the tools of the last turn, which may have been read only.
        let service = if job.services.is_some() {
            ",+nimbeam_service"
        } else {
            ""
        };
        args.extend([
            "--tools".into(),
            format!("+read,+bash,+edit,+write{service}"),
        ])
    }
    args
}

/// Writes the extension that asks Nimbeam before Pi runs a tool, and returns its path.
pub(crate) fn pi_extension() -> io::Result<String> {
    let text = include_str!("pi_extension.js").replace("\"SERVICE_TOOL\"", &pi_tool().to_string());
    let dir = std::path::absolute(data_dir())?;
    let path = dir.join("pi_extension.js").to_string_lossy().into_owned();
    if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
        fs::create_dir_all(&dir)?;
        write_whole(&path, &text)?;
    }
    Ok(path)
}

fn pi_opening(job: Job) -> String {
    let mut line = String::from("{\"type\":\"get_state\"}\n");
    if job.seat.part.is_none() && !job.compact {
        line.push_str("{\"type\":\"get_commands\"}\n{\"type\":\"get_available_models\"}\n")
    }
    line
}

fn pi_reply(ask: Ask, answer: Answer) -> String {
    format!(
        "{{\"type\":\"extension_ui_response\",\"id\":{},\"confirmed\":{}}}\n",
        encode(&ask.id),
        answer == Answer::Allow
    )
}

/// The call as the user reads it before answering.
fn pi_call(tool: &str, input: &str) -> (String, String) {
    let Ok(v) = serde_json::from_str::<Value>(input) else {
        return (tool.into(), input.into());
    };
    let shown = |fields: &[&str]| {
        v.as_object()
            .is_some_and(|m| m.keys().all(|k| fields.contains(&k.as_str())))
    };
    let path = text_at(&v, "path");
    match tool {
        "bash" | "powershell"
            if shown(&["command", "timeout"]) && !text_at(&v, "command").is_empty() =>
        {
            return ("Shell".into(), text_at(&v, "command").into());
        }
        "write" if shown(&["path", "content"]) && !path.is_empty() => {
            return (
                "File edit".into(),
                format!("{path}\n{}", signed('+', text_at(&v, "content"))),
            );
        }
        "edit" if shown(&["path", "edits"]) && !path.is_empty() => {
            let mut detail = format!("{path}\n");
            for edit in rows(&v["edits"]) {
                detail.push_str(&signed('-', text_at(edit, "oldText")));
                detail.push_str(&signed('+', text_at(edit, "newText")));
            }
            return ("File edit".into(), detail);
        }
        _ => {}
    }
    (tool.into(), codex_raw(&v))
}

fn signed(sign: char, text: &str) -> String {
    text.lines().map(|line| format!("{sign}{line}\n")).collect()
}

fn pi_dialog(v: &Value, job: &mut Job, out: &mut Vec<Event>) {
    let id = text_at(v, "id");
    let mode = job.mode;
    match text_at(v, "method") {
        "setStatus" if text_at(v, "statusKey") == "nimbeam:billing" => {
            job.pi_plan = text_at(v, "statusText") == "subscription"
        }
        "confirm" if text_at(v, "title").starts_with("nimbeam:") => {
            let (tool, detail) = pi_call(
                &text_at(v, "title")["nimbeam:".len()..],
                text_at(v, "message"),
            );
            let ask = Ask {
                id: id.into(),
                tool,
                detail,
                ..Default::default()
            };
            out.push(match mode {
                Mode::Bypass => Event::Send(pi_reply(ask, Answer::Allow)),
                Mode::ReadOnly => Event::Send(pi_reply(ask, Answer::Deny)),
                _ => Event::Ask(ask),
            })
        }
        "confirm" => {
            let detail = format!("{}\n\n{}", text_at(v, "title"), text_at(v, "message"))
                .trim()
                .into();
            let ask = Ask {
                id: id.into(),
                tool: "Pi".into(),
                detail,
                ..Default::default()
            };
            if mode == Mode::Bypass {
                out.push(Event::Step(format!(
                    "Confirmed  {}",
                    headline(&ask.detail, 120)
                )));
                out.push(Event::Send(pi_reply(ask, Answer::Allow)));
            } else {
                out.push(Event::Ask(ask))
            }
        }
        "select" | "input" => out.push(pi_question(v, id)),
        "editor" => out.push(Event::Send(format!(
            "{{\"type\":\"extension_ui_response\",\"id\":{},\"cancelled\":true}}\n",
            encode(id)
        ))),
        _ => {}
    }
}

fn pi_response(v: &Value, job: &mut Job, out: &mut Vec<Event>) {
    let command = text_at(v, "command");
    if command == "get_commands" {
        return pi_commands(v, out);
    }
    if command == "steer" {
        out.push(Event::Steering(Steering::Reply {
            request: text_at(v, "id").into(),
            accepted: flag_at(v, "success"),
            turn: String::new(),
        }));
        return;
    }
    if command == "get_available_models" {
        let list = pi_models(&v["data"]["models"]);
        if !list.names.is_empty() {
            out.push(Event::Models(list))
        }
        return;
    }
    if command == "get_session_stats" {
        if flag_at(v, "success") {
            out.push(Event::Meter(pi_stats(&v["data"], job)))
        }
        out.push(Event::Finished);
        return;
    }
    if v["success"].as_bool() == Some(false) {
        settle_message(job, out);
        out.push(Event::Fault(
            match text_at(v, "error") {
                "" => "Pi refused the request.",
                s => s,
            }
            .into(),
        ));
        out.push(Event::Finished);
        return;
    }
    let data = &v["data"];
    match command {
        "get_state" => {
            job.session = text_at(data, "sessionId").into();
            if job.session.is_empty() {
                out.push(Event::Fault("Pi did not return a session ID.".into()));
                out.push(Event::Finished);
                return;
            }
            out.push(Event::Session(job.session.clone()));
            out.push(Event::Send(if job.compact {
                "{\"type\":\"compact\"}\n".into()
            } else {
                format!(
                    "{{\"type\":\"prompt\",\"message\":{}}}\n",
                    encode(&job.prompt)
                )
            }));
        }
        "compact" => out.push(Event::Finished),
        "prompt" if text_at(data, "disposition") == "handled" => out.push(Event::Finished),
        _ => {}
    }
}

const PI_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

fn pi_models(models: &Value) -> Models {
    let mut list = Models {
        agent: Agent::Pi,
        ..Default::default()
    };
    let models = rows(models);
    let several = models
        .iter()
        .any(|m| text_at(m, "provider") != text_at(&models[0], "provider"));
    for m in models {
        let (provider, id) = (text_at(m, "provider"), text_at(m, "id"));
        if provider.is_empty() || id.is_empty() {
            continue;
        }
        let mut item = named(&format!("{provider}/{id}"), text_at(m, "name"));
        if several && item.name != item.id {
            item.name = format!("{} ({provider})", item.name)
        }
        if flag_at(m, "reasoning") {
            let map = &m["thinkingLevelMap"];
            item.levels = PI_LEVELS
                .into_iter()
                .filter(|level| match map.get(level) {
                    Some(name) => !name.is_null(),
                    None => !matches!(*level, "xhigh" | "max"),
                })
                .map(String::from)
                .collect();
        }
        list.names.push(item);
    }
    list.efforts = PI_LEVELS
        .into_iter()
        .filter(|level| {
            list.names
                .iter()
                .any(|m| m.levels.iter().any(|l| l == level))
        })
        .map(|level| named(level, ""))
        .collect();
    list
}

fn pi_stats(data: &Value, job: &Job) -> Reading {
    let mut c = Context {
        tokens: count_at(&data["tokens"], "total"),
        ..Default::default()
    };
    let window = &data["contextUsage"];
    if let Some(used) = count_at(window, "tokens").or(job.pi_tokens) {
        c.used = used;
        c.size = count_at(window, "contextWindow").unwrap_or_default();
    }
    Reading {
        billing: if job.pi_plan {
            Billing::Subscription
        } else {
            Billing::Metered
        },
        context: Some(c),
        cost: dollars(data, "cost"),
        session: job.session.clone(),
        ..Default::default()
    }
}

fn pi_message(message: &mut Value, job: &mut Job, out: &mut Vec<Event>) {
    if text_at(message, "role") != "assistant" {
        return;
    }
    let mut text = String::new();
    if let Some(Value::Array(content)) = message.get_mut("content") {
        for block in content {
            if text_at(block, "type") == "text" {
                if text.is_empty() {
                    text = take_text(block, "text")
                } else {
                    text.push_str(text_at(block, "text"))
                }
            }
        }
    }
    if !text.is_empty() {
        job.said = text
    }
    settle_message(job, out);
    job.pi_error.clear();
    let reason = text_at(message, "stopReason");
    if matches!(reason, "error" | "aborted") {
        job.pi_error = match text_at(message, "errorMessage") {
            "" => format!("The turn did not finish ({reason})."),
            s => s.into(),
        };
    }
}

fn pi_target(args: &Value) -> std::borrow::Cow<'_, str> {
    for field in ["command", "path"] {
        let text = text_at(args, field);
        if !text.is_empty() {
            return text.into();
        }
    }
    encode(args).into()
}

fn decode_pi(mut v: Value, job: &mut Job, out: &mut Vec<Event>) {
    match text_at(&v, "type") {
        "auto_retry_start" => pi_retry(&v, out),
        "auto_retry_end" => out.push(Event::Waiting(WaitChange::Resumed)),
        "compaction_start" => out.push(Event::Waiting(WaitChange::Compacting(String::new()))),
        "compaction_end" => {
            job.pi_tokens = count_at(&v["result"], "estimatedTokensAfter");
            out.push(Event::Waiting(WaitChange::CompactionEnded {
                id: String::new(),
                compacted: false,
            }))
        }
        "agent_start" => out.push(Event::Steering(Steering::Ready(job.session.clone()))),
        "response" => pi_response(&v, job, out),
        "extension_ui_request" => pi_dialog(&v, job, out),
        "message_update" => {
            if let Some(event) = v.get_mut("assistantMessageEvent")
                && text_at(event, "type") == "text_delta"
            {
                let text = take_text(event, "delta");
                job.said.push_str(&text);
                out.push(Event::Delta(text))
            }
        }
        "message_end" => {
            if let Some(message) = v.get_mut("message") {
                pi_message(message, job, out)
            }
        }
        "tool_execution_start" => {
            settle_message(job, out);
            let mut tool = Tool {
                id: take_text(&mut v, "toolCallId"),
                label: take_text(&mut v, "toolName"),
                ..Default::default()
            };
            if let Some(args) = v.get_mut("args") {
                if let Some(step) = service_step(&tool.label, args) {
                    tool.label = step
                } else {
                    tool.label.push_str("  ");
                    tool.label.push_str(&headline(&pi_target(args), 120))
                }
                tool.command = take_text(args, "command");
            }
            out.push(tool_start(tool))
        }
        "tool_execution_update" => out.push(pi_output(&v, false)),
        "tool_execution_end" => out.push(pi_output(&v, true)),
        "agent_settled" => {
            settle_message(job, out);
            if !job.pi_error.is_empty() {
                out.push(Event::Fault(std::mem::take(&mut job.pi_error)))
            } else if flag_at(&v, "aborted") {
                out.push(Event::Fault("The turn did not finish (aborted).".into()))
            }
            out.push(Event::Finished)
        }
        _ => {}
    }
}
