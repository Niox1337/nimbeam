use crate::*;
use nimbeam_locale::{mark, t};
use serde_json::Value;

pub(crate) const CODEX_HELLO: &str = "{\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"nimbeam\",\"title\":\"Nimbeam\",\"version\":\"0.1.0\"},\"capabilities\":null}}\n";

pub(crate) fn codex_profile() -> Profile {
    Profile {
        label: "Codex",
        program: "codex",
        install: "https://developers.openai.com/codex/cli",
        installer: [
            "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
            "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\"",
        ],
        apps: &["Codex"],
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
            if job.fork {
                "thread/fork"
            } else {
                "thread/resume"
            },
            json!({"threadId":job.session,"excludeTurns":true}),
        )
    };
    params["cwd"] = json!(job.folder);
    if job.titling {
        params["ephemeral"] = json!(true);
        params["baseInstructions"] = json!(PLAIN);
    }
    params["approvalPolicy"] = json!(approval);
    params["approvalsReviewer"] = json!(reviewer);
    params["sandbox"] = json!(sandbox);
    if !job.model.is_empty() {
        params["model"] = json!(job.model);
    }
    if !job.effort.is_empty() {
        params["config"]["model_reasoning_effort"] = json!(job.effort);
    }
    match job.subagents {
        None => {}
        Some(0) => {
            params["config"]["agents.enabled"] = json!(false);
            params["config"]["features.multi_agent_v2"] = json!(false)
        }
        Some(most) => params["config"]["agents.max_concurrent_threads_per_session"] = json!(most),
    }
    if let Some(link) = &job.services {
        params["config"]["mcp_servers.nimbeam"] = link.codex();
    }
    codex_servers(job, &mut params);
    if !job.instructions.is_empty() {
        params["developerInstructions"] = json!(job.instructions);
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

/// Gives a resumed thread the instructions it does not have yet.
fn codex_told(job: &Job) -> Event {
    use serde_json::json;
    let content = json!([{"type":"input_text","text":job.instructions}]);
    let item = json!({"type":"message","role":"developer","content":content});
    let params = json!({"threadId":job.session,"items":[item]});
    let call = json!({"id":5,"method":"thread/inject_items","params":params});
    Event::Send(format!("{call}\n"))
}

/// Marks a question about a tool of an MCP server.
const TOOL_CALL: &str = "mcp_tool_call";

fn codex_reply(ask: Ask, answer: Answer) -> String {
    let result = if ask.input == TOOL_CALL {
        if answer == Answer::Deny {
            r#"{"action":"decline"}"#.into()
        } else {
            r#"{"action":"accept","content":{}}"#.into()
        }
    } else if !ask.input.is_empty() {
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
        "mcpServer/startupStatus/updated" => {
            let ready = match text_at(params, "status") {
                "ready" => true,
                "failed" => false,
                _ => return,
            };
            out.push(Event::Servers(vec![(take_text(params, "name"), ready)]))
        }
        "model/rerouted" => out.push(Event::Rerouted {
            from: take_text(params, "fromModel"),
            to: take_text(params, "toModel"),
        }),
        "turn/plan/updated" => out.extend(plan_events(params, "plan", true)),
        "thread/tokenUsage/updated" => out.extend(codex_tokens(params, &job.running)),
        "item/agentMessage/delta" => out.push(Event::Delta(take_text(params, "delta"))),
        "turn/started" => {
            if let Some(turn) = params.get("turn") {
                job.running = text_at(turn, "id").into();
                out.push(Event::Steering(Steering::Ready(text_at(turn, "id").into())))
            }
        }
        "turn/completed" => {
            if let Some(turn) = params.get("turn")
                && text_at(turn, "status") != "completed"
            {
                out.push(Event::Fault(run_error(
                    job,
                    codex_error(turn, t!("The turn did not finish.")),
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
    if id == "5" {
        return vec![];
    }
    let lost = format!("no rollout found for thread id {}", job.session);
    let lost = codex_error(v, "").contains(&lost);
    if id == "2" && !job.fork && !job.fresh_prompt.is_empty() && lost {
        job.session.clear();
        job.told = false;
        job.prompt = std::mem::take(&mut job.fresh_prompt);
        return vec![Event::Send(codex_session(job))];
    }
    if v.get("error").is_some() && id == "2" && !lost && !job.servers.is_empty() {
        return vec![drop_servers(job), Event::Send(codex_session(job))];
    }
    if v.get("error").is_some() {
        return vec![
            Event::Fault(run_error(job, codex_error(v, ""))),
            Event::Finished,
        ];
    }
    match id {
        "3" if result.get("turn").is_some() => {
            job.handed = true;
            vec![Event::Steering(Steering::Ready(
                text_at(&result["turn"], "id").into(),
            ))]
        }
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
            let resumed = !job.session.is_empty();
            let mut out = vec![];
            let level = text_at(result, "reasoningEffort");
            note_default(job, text_at(result, "model"), level, &mut out);
            job.session = text_at(&result["thread"], "id").into();
            out.push(Event::Session(job.session.clone()));
            if !job.compact && !job.instructions.is_empty() {
                if resumed && !job.told {
                    out.push(codex_told(job))
                }
                out.push(Event::Told(job.instructions.clone()))
            }
            out.push(Event::Send(codex_turn(job)));
            out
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
                label: format!("{}  {path}", mark!("Edit")),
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
            ask.tool = mark!("Shell").into();
            let detail = shell_body(text_at(params, "command"));
            ask.detail = if detail.is_empty() || !matches!(text_at(params, "kind"), "" | "command")
            {
                codex_raw(params)
            } else {
                detail.into()
            };
            ask.command_end = ask.detail.len();
            let cwd = text_at(params, "cwd");
            if !cwd.is_empty() && cwd != job.folder {
                ask.detail
                    .push_str(&format!("\n\n{}", t!("In {folder}", folder = cwd)))
            }
            let host = text_at(&params["networkApprovalContext"], "host");
            if !host.is_empty() {
                ask.detail
                    .push_str(&format!("\n\n{}", t!("Connects to {host}", host)))
            }
            let words = rows(&params["proposedExecpolicyAmendment"]);
            if !words.is_empty()
                && let Some(start) = words
                    .iter()
                    .map(|s| s.as_str().filter(|s| !s.is_empty()))
                    .collect::<Option<Vec<_>>>()
            {
                ask.rules = encode(words);
                ask.scope = t!(
                    "commands starting with {text}",
                    text = encode(&start.join(" "))
                );
            }
        }
        "mcpServer/elicitation/request" => {
            if text_at(&params["_meta"], "codex_approval_kind") != TOOL_CALL {
                let mut form = params.clone();
                form["sessionId"] = job.session.clone().into();
                return form_event(&form, &ask.id, job);
            }
            ask.tool = text_at(params, "serverName").into();
            ask.input = TOOL_CALL.into();
            ask.detail = text_at(params, "message").into();
            let input = &params["_meta"]["tool_params"];
            if !input.is_null() {
                ask.detail.push_str(&format!("\n\n{}", codex_raw(input)))
            }
        }
        "item/fileChange/requestApproval" => {
            ask.tool = mark!("File edit").into();
            let mut edit = codex_edit(params, text_at(params, "itemId"));
            ask.detail = job
                .edits_seen
                .iter()
                .rev()
                .find(|e| same_edit(e, &edit))
                .filter(|e| !e.detail.is_empty())
                .map_or_else(|| codex_raw(params), |e| e.detail.clone());
            let root = text_at(params, "grantRoot");
            ask.lasting = !root.is_empty();
            if ask.lasting {
                edit.detail
                    .push_str(&format!("\n\n{}", t!("Allows every edit in {root}", root)))
            }
            if !reason.is_empty() {
                edit.detail.push_str(&format!("\n\n{reason}"))
            }
            ask.detail.push_str(&edit.detail);
            ask.patch = Some(edit);
            ask.changes = true;
        }
        "item/permissions/requestApproval" => {
            ask.tool = mark!("More permissions").into();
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

/// The script of a login shell, or the whole command when another program runs it.
pub(crate) fn shell_body(command: &str) -> &str {
    let Some((program, body)) = command.split_once(" -lc ") else {
        return command;
    };
    let (folder, name) = program.rsplit_once('/').unwrap_or(("/bin", program));
    let folders = ["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"];
    if !folders.contains(&folder) || !["sh", "bash", "zsh", "dash", "ksh", "fish"].contains(&name) {
        return command;
    }
    for quote in ['\'', '"'] {
        if let Some(inner) = body.strip_prefix(quote).and_then(|s| s.strip_suffix(quote)) {
            return inner;
        }
    }
    body
}
