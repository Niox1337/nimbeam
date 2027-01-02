use crate::*;
use nimbeam_locale::mark;
use serde_json::Value;

pub(crate) fn claude_profile() -> Profile {
    Profile {
        label: "Claude",
        program: "claude",
        install: "https://code.claude.com/docs/en/setup",
        installer: [
            "curl -fsSL https://claude.ai/install.sh | bash",
            "powershell -ExecutionPolicy ByPass -c \"irm https://claude.ai/install.ps1 | iex\"",
        ],
        apps: &["Claude"],
        edit_modes: &[],
        read_modes: &[],
        sign_in: &["auth", "login"],
        sign_in_word: "",
        signed_in: &["auth", "status"],
        sign_out: &["auth", "logout"],
        account_var: "CLAUDE_CONFIG_DIR",
        token_vars: &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_SECURESTORAGE_CONFIG_DIR",
        ],
        arguments: claude_arguments,
        opening: claude_opening,
        reply: claude_reply,
        decode: decode_claude,
    }
}

pub(crate) fn claude_arguments(job: Job) -> Vec<String> {
    let mut args = Vec::from(
        [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--replay-user-messages",
            "--input-format",
            "stream-json",
            "--permission-prompt-tool",
            "stdio",
        ]
        .map(String::from),
    );
    if !job.model.is_empty() {
        args.extend(["--model".into(), job.model]);
    }
    if !job.effort.is_empty() {
        args.extend(["--effort".into(), job.effort]);
    }
    if job.titling || job.listing {
        let rest = "--no-session-persistence --strict-mcp-config --tools";
        args.extend(rest.split(' ').map(String::from));
        args.extend(["", "--system-prompt", PLAIN].map(String::from));
        return args;
    }
    if job.mode == Mode::Bypass {
        args.push("--allow-dangerously-skip-permissions".into());
    }
    if let Some(link) = &job.services {
        args.extend(["--allowedTools".into(), link.names("mcp__nimbeam__")]);
    }
    if !job.session.is_empty() && !job.told {
        // Claude otherwise repeats the system prompt with which the session began.
        args.extend(["--system-prompt-snapshot", "off"].map(String::from));
    }
    args.push("--permission-mode".into());
    args.push(
        match job.mode {
            Mode::ReadOnly => "default",
            Mode::Ask => "acceptEdits",
            Mode::Auto => "auto",
            Mode::Bypass => "bypassPermissions",
        }
        .into(),
    );
    let mut refused = Vec::new();
    if job.mode == Mode::ReadOnly {
        refused.extend(["Bash", "Edit", "Write", "NotebookEdit"])
    }
    if job.subagents == Some(0) {
        refused.extend(["Agent", "Workflow"])
    }
    if !refused.is_empty() {
        args.extend(["--disallowedTools".into(), refused.join(",")]);
    }
    if !job.session.is_empty() {
        args.extend(["--resume".into(), job.session]);
        if job.fork {
            args.push("--fork-session".into());
        }
    }
    args
}

fn claude_opening(job: Job) -> String {
    if job.listing {
        return claude_control("initialize");
    }
    let init = if job.compact || job.seat.part.is_some() {
        String::new()
    } else {
        claude_control("initialize")
    };
    format!(
        "{init}{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":{}}}}}\n",
        encode(&job.prompt)
    )
}

pub(crate) fn claude_reply(ask: Ask, answer: Answer) -> String {
    let decision = match answer {
        Answer::Allow => format!(r#"{{"behavior":"allow","updatedInput":{}}}"#, ask.input),
        Answer::Always => format!(
            r#"{{"behavior":"allow","updatedInput":{},"updatedPermissions":{}}}"#,
            ask.input, ask.rules
        ),
        Answer::Deny => r#"{"behavior":"deny","message":"The user denied this."}"#.into(),
    };
    format!(
        "{{\"type\":\"control_response\",\"response\":{{\"subtype\":\"success\",\"request_id\":{},\"response\":{decision}}}}}\n",
        encode(&ask.id)
    )
}

fn claude_ask(id: &str, request: &Value, raw: super::wire::Request) -> Option<Ask> {
    if text_at(request, "subtype") != "can_use_tool" {
        return None;
    }
    let input = request.get("input")?;
    let mut payload = raw.input;
    let mut ask = Ask {
        id: id.into(),
        tool: text_at(request, "tool_name").into(),
        input: payload
            .as_mut()
            .map_or_else(|| encode(input), |p| std::mem::take(&mut p.compact)),
        ..Default::default()
    };
    if ask.tool == "AskUserQuestion" {
        ask.questions = enquiries(input, Agent::Claude);
        return Some(ask);
    }
    let command = text_at(input, "command");
    let plain = ["command", "description", "timeout"]
        .iter()
        .filter(|k| input.get(**k).is_some())
        .count();
    let members = payload
        .as_ref()
        .map_or_else(|| value_len(input), |p| p.members);
    ask.detail = if let Some(preview) = claude_preview(&ask.tool, input, members) {
        ask.changes = true;
        preview
    } else if command.is_empty() || members != plain {
        payload.map_or_else(|| codex_raw(input), |p| p.pretty)
    } else {
        command.into()
    };
    let offered = &request["permission_suggestions"];
    ask.scope = claude_scope(offered);
    if !ask.scope.is_empty() {
        ask.rules = raw.rules.unwrap_or_else(|| encode(offered));
        ask.confirmation = claude_confirmation(offered, &ask.scope);
    }
    Some(ask)
}

fn claude_scope(offered: &Value) -> String {
    let mut names = Vec::new();
    for update in rows(offered) {
        let rules = rows(&update["rules"]);
        if text_at(update, "type") != "addRules"
            || text_at(update, "behavior") != "allow"
            || rules.is_empty()
        {
            return String::new();
        }
        for rule in rules {
            let tool = text_at(rule, "toolName");
            if tool.trim().is_empty() || rule.get("ruleContent").is_some_and(|v| !v.is_string()) {
                return String::new();
            }
            let content = text_at(rule, "ruleContent");
            names.push(if content.is_empty() {
                tool.into()
            } else {
                format!("{tool}({content})")
            });
        }
    }
    names.join(", ")
}

/// Whether another model answers than the one named at the start of the run.
fn claude_rerouted(model: &str, job: &Job) -> Option<Event> {
    let from = job.running.split('[').next().unwrap_or_default();
    let named = model.starts_with("claude-") && from.starts_with("claude-");
    let same = model.starts_with(from) || from.starts_with(model);
    (named && !same && !job.model.ends_with("plan")).then(|| Event::Rerouted {
        from: from.into(),
        to: model.into(),
    })
}

pub(crate) fn decode_claude(v: Value, job: &mut Job, out: &mut Vec<Event>) {
    decode_claude_request(v, job, out, Default::default())
}
pub(super) fn decode_claude_request(
    mut v: Value,
    job: &mut Job,
    out: &mut Vec<Event>,
    raw: super::wire::Request,
) {
    let parent = text_at(&v, "parent_tool_use_id");
    let kind = text_at(&v, "type");
    if parent.is_empty() {
        if !v["parent_tool_use_id"].is_null()
            || matches!(kind, "assistant" | "user") && !v["agent_id"].is_null()
        {
            return;
        }
    } else if matches!(kind, "assistant" | "user") {
        note_child(job, parent, "", out, "", "");
        let agent = text_at(&v, "agent_id");
        if !agent.is_empty() {
            job.children.insert(agent.into(), child_name(job, parent));
        }
    } else if !matches!(kind, "control_request" | "control_cancel_request") {
        return;
    }
    match kind {
        "system" => match text_at(&v, "subtype") {
            "init" => {
                let session = text_at(&v, "session_id");
                out.push(Event::Session(session.into()));
                note_default(job, text_at(&v, "model"), "", out);
                job.handed = true;
                job.running = text_at(&v, "model").into();
                let servers = rows(&v["mcp_servers"]).iter().filter_map(|server| {
                    let up = match text_at(server, "status") {
                        "connected" => true,
                        "failed" => false,
                        _ => return None,
                    };
                    Some((text_at(server, "name").into(), up))
                });
                let servers: Vec<_> = servers.collect();
                if !servers.is_empty() {
                    out.push(Event::Servers(servers))
                }
                if job.session.is_empty() && !job.instructions.is_empty() {
                    out.push(Event::Told(job.instructions.clone()))
                }
                job.commands.names(&v, out);
            }
            "commands_changed" => job.commands.details(&v, out, true),
            _ => claude_compaction(&v, out),
        },
        "user" if flag_at(&v, "isReplay") => out.push(Event::Steering(Steering::Reply {
            request: text_at(&v, "uuid").into(),
            accepted: true,
            turn: String::new(),
        })),
        "user" => claude_outputs(&v, out),
        "stream_event" => {
            if let Some(delta) = v.get_mut("event").and_then(|e| e.get_mut("delta"))
                && text_at(delta, "type") == "text_delta"
            {
                let text = take_text(delta, "text");
                if !text.is_empty() {
                    out.push(Event::Delta(text))
                }
            }
        }
        "assistant" => {
            let parent = parent.to_owned();
            let failed = !v["error"].is_null();
            let rerouted = claude_rerouted(text_at(&v["message"], "model"), job);
            if let Some(Value::Array(content)) = v
                .get_mut("message")
                .and_then(|m| m.get_mut("content"))
                .map(Value::take)
            {
                for mut block in content {
                    match text_at(&block, "type") {
                        // The result that follows carries the same text as the fault.
                        "text" if failed && parent.is_empty() => {}
                        "text" => {
                            let text = take_text(&mut block, "text");
                            out.push(if parent.is_empty() {
                                Event::Message(text)
                            } else {
                                child_text(&parent, text, true)
                            });
                        }
                        "tool_use" => {
                            claude_plan(&v, &block, out);
                            out.push(claude_call(&block, &parent, job))
                        }
                        _ => {}
                    }
                }
            }
            // The text above ends the reply that was streamed.
            out.extend(rerouted.filter(|_| parent.is_empty() && !failed))
        }
        "control_request" => {
            let request = &v["request"];
            if text_at(request, "subtype") == "elicitation" {
                let id = encode(&v["request_id"]);
                out.push(Event::Send(format!(
                    "{{\"type\":\"control_response\",\"response\":{{\"subtype\":\"success\",\"request_id\":{id},\"response\":{{\"action\":\"decline\"}}}}}}\n"
                )));
                out.push(Event::Step(mark!("Unsupported form declined.").into()));
                return;
            }
            let Some(mut ask) = claude_ask(text_at(&v, "request_id"), request, raw) else {
                return;
            };
            let agent = text_at(request, "agent_id");
            let tool = text_at(request, "tool_use_id");
            if !parent.is_empty() {
                ask.child = child_name(job, parent)
            } else if (ask.tool != "Skill" || !agent.is_empty()) && job.children.contains_key(tool)
            {
                ask.child = child_name(job, tool)
            } else if !agent.is_empty() {
                ask.child = child_name(job, agent)
            }
            out.push(
                if ask.tool == "AskUserQuestion" && ask.questions.is_empty() {
                    Event::Send(claude_reply(ask, Answer::Deny))
                } else {
                    Event::Ask(ask)
                },
            );
        }
        "control_cancel_request" => out.push(Event::Withdrawn(text_at(&v, "request_id").into())),
        "rate_limit_event" => out.extend(claude_rate(&v).map(Event::Meter)),
        "control_response" => {
            let reply = &v["response"];
            if text_at(reply, "request_id") == "initialize"
                && let Some(body) = reply.get("response")
            {
                job.commands.details(body, out, false);
                if job.listing {
                    out.push(Event::Models(offered_models(&body["models"])));
                    out.push(Event::Finished)
                }
            } else {
                claude_reading(&v, out)
            }
        }
        "result" if claude_lost(&v, job) => {
            job.lost = true;
            out.push(Event::Finished)
        }
        "result" => {
            claude_result(&v, out);
            if flag_at(&v, "is_error") {
                let mut reason = text_at(&v, "result").to_owned();
                if reason.is_empty() {
                    let errors = rows(&v["errors"]).iter().filter_map(Value::as_str);
                    let shown = errors.filter(|e| !e.starts_with("[ede_diagnostic]"));
                    reason = shown.collect::<Vec<_>>().join("\n")
                }
                out.push(Event::Fault(run_error(job, &reason)))
            }
            out.push(Event::Finished)
        }
        _ => {}
    }
}

fn claude_lost(v: &Value, job: &Job) -> bool {
    let lost = format!("No conversation found with session ID: {}", job.session);
    !job.fresh_prompt.is_empty()
        && rows(&v["errors"])
            .iter()
            .any(|e| e.as_str().is_some_and(|e| e.contains(&lost)))
}

pub(crate) fn claude_step(block: &Value) -> String {
    let name = text_at(block, "name");
    if let Some(step) = service_step(name, &block["input"]) {
        return step;
    }
    for field in [
        "command",
        "file_path",
        "pattern",
        "path",
        "url",
        "query",
        "description",
    ] {
        let detail = text_at(&block["input"], field);
        if !detail.is_empty() {
            return format!("{name}  {}", headline(detail, 120));
        }
    }
    name.into()
}
