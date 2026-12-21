use crate::*;
use serde_json::Value;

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
    if !job.session.is_empty() {
        args.extend(["--session".into(), job.session])
    }
    if job.mode == Mode::ReadOnly {
        args.extend(["--tools", "read,grep,find,ls", "--no-mcp"].map(String::from))
    }
    args
}

fn pi_opening(job: Job) -> String {
    let mut line = String::from("{\"type\":\"get_state\"}\n");
    if job.seat.part.is_none() {
        line.push_str("{\"type\":\"get_commands\"}\n")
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

fn pi_dialog(v: &Value, mode: Mode, out: &mut Vec<Event>) {
    let id = text_at(v, "id");
    match text_at(v, "method") {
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
            out.push(Event::Send(format!(
                "{{\"type\":\"prompt\",\"message\":{}}}\n",
                encode(&job.prompt)
            )));
        }
        "prompt" if text_at(data, "disposition") == "handled" => out.push(Event::Finished),
        _ => {}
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
        "compaction_end" => out.push(Event::Waiting(WaitChange::CompactionEnded {
            id: String::new(),
            compacted: false,
        })),
        "agent_start" => out.push(Event::Steering(Steering::Ready(job.session.clone()))),
        "response" => pi_response(&v, job, out),
        "extension_ui_request" => pi_dialog(&v, job.mode, out),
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
                tool.label.push_str("  ");
                tool.label.push_str(&headline(&pi_target(args), 120));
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
