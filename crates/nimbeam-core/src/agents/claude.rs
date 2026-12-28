use crate::*;
use serde_json::Value;

pub(crate) const CLAUDE_LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 1200"><path fill="#d97757" d="M 233.959793 800.214905 L 468.644287 668.536987 L 472.590637 657.100647 L 468.644287 650.738403 L 457.208069 650.738403 L 417.986633 648.322144 L 283.892639 644.69812 L 167.597321 639.865845 L 54.926208 633.825623 L 26.577238 627.785339 L 3.3e-05 592.751709 L 2.73832 575.27533 L 26.577238 559.248352 L 60.724873 562.228149 L 136.187973 567.382629 L 249.422867 575.194763 L 331.570496 580.026978 L 453.261841 592.671082 L 472.590637 592.671082 L 475.328857 584.859009 L 468.724915 580.026978 L 463.570557 575.194763 L 346.389313 495.785217 L 219.543671 411.865906 L 153.100723 363.543762 L 117.181267 339.060425 L 99.060455 316.107361 L 91.248367 266.01355 L 123.865784 230.093994 L 167.677887 233.073853 L 178.872513 236.053772 L 223.248367 270.201477 L 318.040283 343.570496 L 441.825592 434.738342 L 459.946411 449.798706 L 467.194672 444.64447 L 468.080597 441.020203 L 459.946411 427.409485 L 392.617493 305.718323 L 320.778564 181.932983 L 288.80542 130.630859 L 280.348999 99.865845 C 277.369171 87.221436 275.194641 76.590698 275.194641 63.624268 L 312.322174 13.20813 L 332.8591 6.604126 L 382.389313 13.20813 L 403.248352 31.328979 L 434.013519 101.71814 L 483.865753 212.537048 L 561.181274 363.221497 L 583.812134 407.919434 L 595.892639 449.315491 L 600.40271 461.959839 L 608.214783 461.959839 L 608.214783 454.711609 L 614.577271 369.825623 L 626.335632 265.61084 L 637.771851 131.516846 L 641.718201 93.745117 L 660.402832 48.483276 L 697.530334 24.000122 L 726.52356 37.852417 L 750.362549 72 L 747.060486 94.067139 L 732.886047 186.201416 L 705.100708 330.52356 L 686.979919 427.167847 L 697.530334 427.167847 L 709.61084 415.087341 L 758.496704 350.174561 L 840.644348 247.490051 L 876.885925 206.738342 L 919.167847 161.71814 L 946.308838 140.29541 L 997.61084 140.29541 L 1035.38269 196.429626 L 1018.469849 254.416199 L 965.637634 321.422852 L 921.825562 378.201538 L 859.006714 462.765259 L 819.785278 530.41626 L 823.409424 535.812073 L 832.75177 534.92627 L 974.657776 504.724915 L 1051.328979 490.872559 L 1142.818848 475.167786 L 1184.214844 494.496582 L 1188.724854 514.147644 L 1172.456421 554.335693 L 1074.604126 578.496765 L 959.838989 601.449829 L 788.939636 641.879272 L 786.845764 643.409485 L 789.261841 646.389343 L 866.255127 653.637634 L 899.194702 655.409424 L 979.812134 655.409424 L 1129.932861 666.604187 L 1169.154419 692.537109 L 1192.671265 724.268677 L 1188.724854 748.429688 L 1128.322144 779.194641 L 1046.818848 759.865845 L 856.590759 714.604126 L 791.355774 698.335754 L 782.335693 698.335754 L 782.335693 703.731567 L 836.69812 756.885986 L 936.322205 846.845581 L 1061.073975 962.81897 L 1067.436279 991.490112 L 1051.409424 1014.120911 L 1034.496704 1011.704712 L 924.885986 929.234924 L 882.604126 892.107544 L 786.845764 811.48999 L 780.483276 811.48999 L 780.483276 819.946289 L 802.550415 852.241699 L 919.087341 1027.409424 L 925.127625 1081.127686 L 916.671204 1098.604126 L 886.469849 1109.154419 L 853.288696 1103.114136 L 785.073914 1007.355835 L 714.684631 899.516785 L 657.906067 802.872498 L 650.979858 806.81897 L 617.476624 1167.704834 L 601.771851 1186.147705 L 565.530212 1200 L 535.328857 1177.046997 L 519.302124 1139.919556 L 535.328857 1066.550537 L 554.657776 970.792053 L 570.362488 894.68457 L 584.536926 800.134277 L 592.993347 768.724976 L 592.429626 766.630859 L 585.503479 767.516968 L 514.22821 865.369263 L 405.825531 1011.865906 L 320.053711 1103.677979 L 299.516815 1111.812256 L 263.919525 1093.369263 L 267.221497 1060.429688 L 287.114136 1031.114136 L 405.825531 880.107361 L 477.422913 786.52356 L 523.651062 732.483276 L 523.328918 724.671265 L 520.590698 724.671265 L 205.288605 929.395935 L 149.154434 936.644409 L 124.993355 914.01355 L 127.973183 876.885986 L 139.409409 864.80542 L 234.201385 799.570435 L 233.879227 799.8927 Z"/></svg>"##;

pub(crate) fn claude_profile() -> Profile {
    Profile {
        label: "Claude",
        program: "claude",
        logo: CLAUDE_LOGO,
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
    if job.mode == Mode::Bypass {
        args.push("--allow-dangerously-skip-permissions".into());
    }
    if let Some(link) = &job.services {
        args.extend(["--mcp-config".into(), link.claude()]);
        args.extend(["--allowedTools", "mcp__nimbeam__service"].map(String::from));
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
    if job.mode == Mode::ReadOnly {
        args.extend(["--disallowedTools", "Bash,Edit,Write,NotebookEdit"].map(String::from));
    }
    if !job.session.is_empty() {
        args.extend(["--resume".into(), job.session]);
    }
    args
}

fn claude_opening(job: Job) -> String {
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
    ask.detail = if command.is_empty()
        || payload
            .as_ref()
            .map_or_else(|| value_len(input), |p| p.members)
            != plain
    {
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

fn decode_claude(v: Value, job: &mut Job, out: &mut Vec<Event>) {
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
                out.push(Event::Session(text_at(&v, "session_id").into()));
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
            if let Some(Value::Array(content)) = v
                .get_mut("message")
                .and_then(|m| m.get_mut("content"))
                .map(Value::take)
            {
                for mut block in content {
                    match text_at(&block, "type") {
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
        }
        "control_request" => {
            let request = &v["request"];
            let Some(mut ask) = claude_ask(text_at(&v, "request_id"), request, raw) else {
                return;
            };
            let agent = text_at(request, "agent_id");
            let tool = text_at(request, "tool_use_id");
            if !parent.is_empty() {
                ask.child = child_name(job, parent)
            } else if job.children.contains_key(tool) {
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
            } else {
                claude_reading(&v, out)
            }
        }
        "result" => {
            claude_result(&v, out);
            if flag_at(&v, "is_error") {
                out.push(Event::Fault(run_error(job, text_at(&v, "result"))))
            }
            out.push(Event::Finished)
        }
        _ => {}
    }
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
