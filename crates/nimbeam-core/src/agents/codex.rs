use crate::*;
use serde_json::Value;

pub(crate) const CODEX_LOGO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M22.282 9.821a5.985 5.985 0 0 0-.516-4.91 6.046 6.046 0 0 0-6.51-2.9A6.065 6.065 0 0 0 4.981 4.18a5.985 5.985 0 0 0-3.998 2.9 6.046 6.046 0 0 0 .743 7.097 5.98 5.98 0 0 0 .51 4.911 6.051 6.051 0 0 0 6.515 2.9A5.985 5.985 0 0 0 13.26 24a6.056 6.056 0 0 0 5.772-4.206 5.99 5.99 0 0 0 3.997-2.9 6.056 6.056 0 0 0-.747-7.073zM13.26 22.43a4.476 4.476 0 0 1-2.876-1.04l.141-.081 4.779-2.758a.795.795 0 0 0 .392-.681v-6.737l2.02 1.168a.071.071 0 0 1 .038.052v5.583a4.504 4.504 0 0 1-4.494 4.494zM3.6 18.304a4.47 4.47 0 0 1-.535-3.014l.142.085 4.783 2.759a.771.771 0 0 0 .78 0l5.843-3.369v2.332a.08.08 0 0 1-.033.062L9.74 19.95a4.5 4.5 0 0 1-6.14-1.646zM2.34 7.896a4.485 4.485 0 0 1 2.366-1.973V11.6a.766.766 0 0 0 .388.676l5.815 3.355-2.02 1.168a.076.076 0 0 1-.071 0l-4.83-2.786A4.504 4.504 0 0 1 2.34 7.872zm16.597 3.855l-5.833-3.387L15.119 7.2a.076.076 0 0 1 .071 0l4.83 2.791a4.494 4.494 0 0 1-.676 8.105v-5.678a.79.79 0 0 0-.407-.667zm2.01-3.023l-.141-.085-4.774-2.782a.776.776 0 0 0-.785 0L9.409 9.23V6.897a.066.066 0 0 1 .028-.061l4.83-2.787a4.5 4.5 0 0 1 6.68 4.66zm-12.64 4.135l-2.02-1.164a.08.08 0 0 1-.038-.057V6.075a4.5 4.5 0 0 1 7.375-3.453l-.142.08L8.704 5.46a.795.795 0 0 0-.393.681zm1.097-2.365l2.602-1.5 2.607 1.5v2.999l-2.597 1.5-2.607-1.5z"/></svg>"#;
pub(crate) const CODEX_HELLO: &str = "{\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"nimbeam\",\"title\":\"Nimbeam\",\"version\":\"0.1.0\"},\"capabilities\":null}}\n";

pub(crate) fn codex_profile() -> Profile {
    Profile {
        label: "Codex",
        program: "codex",
        logo: CODEX_LOGO,
        edit_modes: &[],
        read_modes: &[],
        sign_in: &["login"],
        sign_in_word: "",
        signed_in: &["login", "status"],
        sign_out: &["logout"],
        account_var: "CODEX_HOME",
        token_vars: &["OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN"],
        arguments: |_| vec!["app-server".into()],
        opening: |_| CODEX_HELLO.into(),
        reply: codex_reply,
        decode: decode_codex,
    }
}

pub(crate) fn codex_session(job: &Job) -> String {
    use serde_json::json;
    let (approval, reviewer, sandbox) = match job.mode {
        Mode::ReadOnly => ("never", "user", "read-only"),
        Mode::Ask => ("on-request", "user", "workspace-write"),
        Mode::Auto => ("on-request", "auto_review", "workspace-write"),
        Mode::Bypass => ("never", "user", "danger-full-access"),
    };
    let (method, mut params) = if job.session.is_empty() {
        ("thread/start", json!({}))
    } else {
        (
            "thread/resume",
            json!({"threadId":job.session,"excludeTurns":true}),
        )
    };
    params["cwd"] = json!(job.folder);
    params["approvalPolicy"] = json!(approval);
    params["approvalsReviewer"] = json!(reviewer);
    params["sandbox"] = json!(sandbox);
    if !job.model.is_empty() {
        params["model"] = json!(job.model);
    }
    if !job.effort.is_empty() {
        params["config"]["model_reasoning_effort"] = json!(job.effort);
    }
    if let Some(link) = &job.services {
        params["config"]["mcp_servers.nimbeam"] = link.codex();
    }
    format!("{}\n", json!({"id":2,"method":method,"params":params}))
}

fn codex_turn(job: &Job) -> String {
    let session = encode(&job.session);
    if job.compact {
        return format!(
            "{{\"id\":3,\"method\":\"thread/compact/start\",\"params\":{{\"threadId\":{session}}}}}\n"
        );
    }
    let mut choices = String::new();
    for (name, value) in [("model", &job.model), ("effort", &job.effort)] {
        if !value.is_empty() {
            choices.push_str(&format!(",\"{name}\":{}", encode(value)))
        }
    }
    let skill = &job.commands.skill;
    let text = if !skill.is_empty()
        && let Some(rest) = job.prompt.strip_prefix('/')
    {
        encode(&format!("{}{rest}", '$'))
    } else {
        encode(&job.prompt)
    };
    format!(
        "{{\"id\":3,\"method\":\"turn/start\",\"params\":{{\"threadId\":{session},\"input\":[{{\"type\":\"text\",\"text\":{text}}}{skill}]{choices}}}}}\n"
    )
}

fn codex_reply(ask: Ask, answer: Answer) -> String {
    let result = if !ask.input.is_empty() {
        let permissions = if answer == Answer::Deny {
            "{}"
        } else {
            &ask.input
        };
        format!(r#"{{"permissions":{permissions},"scope":"turn"}}"#)
    } else {
        match answer {
            Answer::Allow => r#"{"decision":"accept"}"#.into(),
            Answer::Always => format!(
                r#"{{"decision":{{"acceptWithExecpolicyAmendment":{{"execpolicy_amendment":{}}}}}}}"#,
                ask.rules
            ),
            Answer::Deny => r#"{"decision":"decline"}"#.into(),
        }
    };
    format!("{{\"id\":{},\"result\":{result}}}\n", ask.id)
}

fn decode_codex(v: Value, job: &mut Job, out: &mut Vec<Event>) {
    decode_codex_request(v, job, out, Default::default())
}
pub(super) fn decode_codex_request(
    mut v: Value,
    job: &mut Job,
    out: &mut Vec<Event>,
    raw: super::wire::Request,
) {
    let method = take_text(&mut v, "method");
    let id = raw
        .id
        .or_else(|| v.get("id").map(encode))
        .unwrap_or_default();
    if method.is_empty() {
        out.extend(codex_answered(&v, &id, job));
        return;
    }
    if let Some(params) = v.get_mut("params") {
        if !id.is_empty() {
            out.push(codex_asked(&method, id, params, job, raw.input))
        } else if method == "serverRequest/resolved" {
            let request = raw
                .request_id
                .or_else(|| params.get("requestId").map(encode));
            out.extend(request.map(Event::Withdrawn));
        } else {
            codex_events(&method, params, job, out)
        }
    }
}

fn codex_events(method: &str, params: &mut Value, job: &mut Job, out: &mut Vec<Event>) {
    match method {
        "account/rateLimits/updated" => {
            out.push(Event::Meter(codex_usage(params)));
            return;
        }
        "item/fileChange/patchUpdated" => {
            out.extend(codex_patch(params, job));
            return;
        }
        _ => {}
    }
    let thread = text_at(params, "threadId");
    if thread.is_empty() || thread != job.session && !job.children.contains_key(thread) {
        return;
    }
    if matches!(
        method,
        "item/started" | "item/completed" | "item/commandExecution/outputDelta"
    ) {
        out.extend(codex_activity(method, params, job));
        return;
    }
    if thread != job.session {
        if method == "item/agentMessage/delta" {
            let thread = thread.to_owned();
            out.push(child_text(&thread, take_text(params, "delta"), true))
        }
        return;
    }
    match method {
        "turn/plan/updated" => out.extend(plan_events(params, "plan", true)),
        "thread/tokenUsage/updated" => out.extend(codex_tokens(params)),
        "item/agentMessage/delta" => out.push(Event::Delta(take_text(params, "delta"))),
        "turn/started" => {
            if let Some(turn) = params.get("turn") {
                out.push(Event::Steering(Steering::Ready(text_at(turn, "id").into())))
            }
        }
        "turn/completed" => {
            if let Some(turn) = params.get("turn")
                && text_at(turn, "status") != "completed"
            {
                out.push(Event::Fault(run_error(
                    job,
                    codex_error(turn, "The turn did not finish."),
                )))
            }
            out.push(Event::Finished)
        }
        _ => {}
    }
}

fn codex_answered(v: &Value, id: &str, job: &mut Job) -> Vec<Event> {
    let request = text_at(v, "id");
    let result = &v["result"];
    if !request.is_empty() {
        return vec![Event::Steering(Steering::Reply {
            request: request.into(),
            accepted: v.get("error").is_none(),
            turn: text_at(result, "turnId").into(),
        })];
    }
    if id == "4" {
        return codex_skills(v, job);
    }
    if v.get("error").is_some() {
        return vec![
            Event::Fault(run_error(job, codex_error(v, ""))),
            Event::Finished,
        ];
    }
    match id {
        "3" if result.get("turn").is_some() => vec![Event::Steering(Steering::Ready(
            text_at(&result["turn"], "id").into(),
        ))],
        "1" => {
            let mut start = String::from("{\"method\":\"initialized\"}\n");
            if !job.compact && job.seat.part.is_none() {
                start.push_str(&format!(
                    "{{\"id\":4,\"method\":\"skills/list\",\"params\":{{\"cwds\":[{}]}}}}\n",
                    encode(&job.folder)
                ));
                if job.prompt.starts_with('/') {
                    return vec![Event::Send(start)];
                }
            }
            start.push_str(&codex_session(job));
            vec![Event::Send(start)]
        }
        "2" if result.get("thread").is_some() => {
            job.session = text_at(&result["thread"], "id").into();
            vec![
                Event::Session(job.session.clone()),
                Event::Send(codex_turn(job)),
            ]
        }
        _ => vec![],
    }
}

fn codex_error<'a>(v: &'a Value, otherwise: &'a str) -> &'a str {
    match text_at(&v["error"], "message") {
        "" => otherwise,
        s => s,
    }
}

pub(crate) fn codex_files(params: &Value, item: &Value, job: &mut Job, done: bool) -> Vec<Event> {
    let changes = &item["changes"];
    let id = text_at(item, "id");
    if !changes.is_array() || id.is_empty() {
        return vec![];
    }
    let mut out = Vec::new();
    for (i, change) in rows(changes).iter().enumerate() {
        let path = text_at(change, "path");
        if !path.is_empty() {
            out.push(Event::Tool(Tool {
                id: format!("{id}:{i}"),
                label: format!("Edit  {path}"),
                done,
                failed: matches!(text_at(item, "status"), "failed" | "declined"),
                ..Default::default()
            }));
        }
    }
    if !done {
        let mut edit = codex_edit(params, id);
        edit.detail = patch_preview(changes);
        remember_edit(job, edit);
    }
    out
}

fn codex_asked(
    method: &str,
    id: String,
    params: &Value,
    job: &Job,
    raw: Option<super::wire::Payload>,
) -> Event {
    let thread = text_at(params, "threadId");
    let mut ask = Ask {
        id,
        ..Default::default()
    };
    if thread != job.session {
        ask.child = child_name(job, thread)
    }
    let reason = text_at(params, "reason");
    match method {
        "item/tool/requestUserInput" => {
            ask.questions = enquiries(params, Agent::Codex);
            if !ask.questions.is_empty() {
                ask.tool = "Codex".into();
                return Event::Ask(ask);
            }
        }
        "item/commandExecution/requestApproval" => {
            ask.tool = "Shell".into();
            let detail = shell_body(text_at(params, "command"));
            ask.detail = if detail.is_empty() || !matches!(text_at(params, "kind"), "" | "command")
            {
                codex_raw(params)
            } else {
                detail.into()
            };
            let cwd = text_at(params, "cwd");
            if !cwd.is_empty() && cwd != job.folder {
                ask.detail.push_str(&format!("\n\nIn {cwd}"))
            }
            let host = text_at(&params["networkApprovalContext"], "host");
            if !host.is_empty() {
                ask.detail.push_str(&format!("\n\nConnects to {host}"))
            }
            let words = rows(&params["proposedExecpolicyAmendment"]);
            if !words.is_empty()
                && let Some(start) = words
                    .iter()
                    .map(|s| s.as_str().filter(|s| !s.is_empty()))
                    .collect::<Option<Vec<_>>>()
            {
                ask.rules = encode(words);
                ask.scope = format!("commands starting with {}", encode(&start.join(" ")));
            }
        }
        "item/fileChange/requestApproval" => {
            ask.tool = "File edit".into();
            let mut edit = codex_edit(params, text_at(params, "itemId"));
            ask.detail = job
                .edits_seen
                .iter()
                .rev()
                .find(|e| same_edit(e, &edit))
                .filter(|e| !e.detail.is_empty())
                .map_or_else(|| codex_raw(params), |e| e.detail.clone());
            let root = text_at(params, "grantRoot");
            if !root.is_empty() {
                edit.detail
                    .push_str(&format!("\n\nAllows every edit in {root}"))
            }
            if !reason.is_empty() {
                edit.detail.push_str(&format!("\n\n{reason}"))
            }
            ask.detail.push_str(&edit.detail);
            ask.patch = Some(edit);
        }
        "item/permissions/requestApproval" => {
            ask.tool = "More permissions".into();
            if let Some(payload) = raw {
                ask.input = payload.compact;
                ask.detail = payload.pretty;
            } else if let Some(wanted) = params.get("permissions") {
                ask.input = encode(wanted);
                ask.detail = codex_raw(wanted);
            }
        }
        _ => {}
    }
    if ask.detail.is_empty() {
        return Event::Send(format!(
            "{{\"id\":{},\"error\":{{\"code\":-32601,\"message\":\"Nimbeam does not support {method}.\"}}}}\n",
            ask.id
        ));
    }
    if ask.patch.is_none() && !reason.is_empty() {
        ask.detail.push_str(&format!("\n\n{reason}"))
    }
    Event::Ask(ask)
}

pub(crate) fn codex_raw(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| encode(v))
}

pub(crate) fn shell_body(command: &str) -> &str {
    let Some((prefix, body)) = command.split_once("sh -lc ") else {
        return command;
    };
    if prefix.contains(' ') {
        return command;
    }
    for quote in ['\'', '"'] {
        if let Some(inner) = body.strip_prefix(quote).and_then(|s| s.strip_suffix(quote)) {
            return inner;
        }
    }
    body
}
