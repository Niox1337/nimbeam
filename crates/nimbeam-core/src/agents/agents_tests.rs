use crate::*;

use Answer::*;

pub(crate) fn job(agent: Agent) -> Job {
    Job {
        seat: Seat {
            thread: 1,
            agent,
            ..Default::default()
        },
        prompt: "Say \"ok\"".into(),
        folder: "/work".into(),
        mode: Mode::Ask,
        ..Default::default()
    }
}

pub(super) fn send(event: &Event) -> &str {
    let Event::Send(line) = event else {
        panic!("Expected Send")
    };
    line
}

fn asked(event: &Event) -> &Ask {
    let Event::Ask(ask) = event else {
        panic!("Expected Ask")
    };
    ask
}

#[test]
fn claude_output_decodes_to_events() {
    let mut claude = job(Agent::Claude);
    assert_eq!(
        decode(
            &mut claude,
            r#"{"type":"system","subtype":"init","session_id":"abc"}"#
        ),
        [Event::Session("abc".into())]
    );
    assert_eq!(
        decode(
            &mut claude,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"ok"}},"parent_tool_use_id":null}"#
        ),
        [Event::Delta("ok".into())]
    );
    assert_eq!(
        decode(
            &mut claude,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Reading"},{"type":"tool_use","name":"Read","input":{"file_path":"/a.txt"}}]}}"#
        ),
        [
            Event::Message("Reading".into()),
            Event::Step("Read  /a.txt".into())
        ]
    );
    assert!(decode(&mut claude, "not json").is_empty());
}

#[test]
fn codex_starts_a_session_then_sends_the_prompt_to_it() {
    let mut j = job(Agent::Codex);
    let hello = decode(&mut j, r#"{"id":1,"result":{"userAgent":"x"}}"#);
    let open = send(&hello[0]);
    assert!(
        open.contains(r#""method":"thread/start""#)
            && open.contains(r#""sandbox":"workspace-write""#)
    );
    let begun = decode(&mut j, r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
    assert_eq!(begun.len(), 2);
    assert_eq!(begun[0], Event::Session("t1".into()));
    let turn = send(&begun[1]);
    assert!(turn.contains(r#""threadId":"t1""#) && turn.contains(r#"Say \"ok\""#));
    assert_eq!(
        decode(
            &mut j,
            r#"{"method":"item/started","params":{"threadId":"t1","item":{"type":"commandExecution","command":"/bin/zsh -lc 'echo hi'"}}}"#
        ),
        [Event::Step("Run  echo hi".into())]
    );
    assert_eq!(
        decode(
            &mut j,
            r#"{"method":"item/completed","params":{"threadId":"t1","item":{"type":"agentMessage","text":"ok"}}}"#
        ),
        [Event::Message("ok".into())]
    );
    assert!(decode(&mut j,r#"{"method":"turn/completed","params":{"threadId":"other","turn":{"status":"completed"}}}"#).is_empty());
    assert_eq!(
        decode(
            &mut j,
            r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"status":"failed","error":{"message":"No"}}}}"#
        ),
        [Event::Fault("No".into()), Event::Finished]
    );
}

#[test]
fn a_codex_request_shows_what_it_does_and_gets_a_matching_answer() {
    let mut j = job(Agent::Codex);
    j.session = "t1".into();
    let reply = Agent::Codex.profile().reply;
    let run = decode(
        &mut j,
        r#"{"id":0,"method":"item/commandExecution/requestApproval","params":{"threadId":"t1","command":"/bin/zsh -lc 'make all'","cwd":"/else","proposedExecpolicyAmendment":["make","all"]}}"#,
    );
    let shell = asked(&run[0]);
    assert!(
        shell.id == "0"
            && shell.scope.contains("\"make all\"")
            && shell.detail == "make all\n\nIn /else"
    );
    assert!(reply(shell.clone(), Allow).contains(r#""id":0,"result":{"decision":"accept"}"#));
    assert!(reply(shell.clone(), Always).contains(r#""execpolicy_amendment":["make","all"]"#));
    assert!(reply(shell.clone(), Deny).contains(r#""decision":"decline""#));
    decode(
        &mut j,
        r#"{"method":"item/started","params":{"threadId":"t1","item":{"type":"fileChange","id":"f1","changes":[{"path":"/etc/a","diff":"+x"}]}}}"#,
    );
    let edit = decode(
        &mut j,
        r#"{"id":1,"method":"item/fileChange/requestApproval","params":{"threadId":"t1","itemId":"f1"}}"#,
    );
    let file = asked(&edit[0]);
    assert!(file.detail == "/etc/a\n+x" && file.rules.is_empty());
    let more = decode(
        &mut j,
        r#"{"id":2,"method":"item/permissions/requestApproval","params":{"threadId":"t1","permissions":{"network":{"enabled":true}}}}"#,
    );
    let grant = asked(&more[0]);
    assert!(
        reply(grant.clone(), Deny).contains(r#""permissions":{}"#)
            && reply(grant.clone(), Allow).contains(r#""enabled":true"#)
    );
    assert!(
        send(
            &decode(
                &mut j,
                r#"{"id":3,"method":"item/tool/call","params":{"threadId":"t1"}}"#
            )[0]
        )
        .contains(r#""error""#)
    );
    for command in [
        "rm a; sh -lc 'ls'",
        "/tmp/evil/bash -lc 'ls'",
        "./zsh -lc 'ls'",
        "notash -lc 'ls'",
        "/bin/../tmp/sh -lc 'ls'",
    ] {
        assert_eq!(shell_body(command), command);
    }
    for command in ["bash -lc 'ls'", "/bin/zsh -lc 'ls'", "/usr/bin/sh -lc ls"] {
        assert_eq!(shell_body(command), "ls");
    }
}

#[test]
fn an_ask_shows_the_whole_input_and_is_answered_with_it() {
    let mut claude = job(Agent::Claude);
    let line = r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"make all","description":"Build"},"permission_suggestions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"make *"}],"behavior":"allow","destination":"localSettings"}]}}"#;
    let events = decode(&mut claude, line);
    assert_eq!(events.len(), 1);
    let ask = asked(&events[0]);
    assert!(ask.id == "r1" && ask.detail == "make all" && ask.scope == "Bash(make *)");
    assert_eq!(
        ask.confirmation,
        "Always allow Bash(make *) in this project"
    );
    let reply = Agent::Claude.profile().reply;
    assert!(reply(ask.clone(), Allow).contains(
        r#""behavior":"allow","updatedInput":{"command":"make all","description":"Build"}}"#
    ));
    assert!(reply(ask.clone(), Always).contains(r#""ruleContent":"make *""#));
    let denial = reply(ask.clone(), Deny);
    assert!(denial.contains(r#""behavior":"deny""#) && !denial.contains("allow"));
    let hidden = decode(
        &mut claude,
        &line.replace(
            r#""description":"Build""#,
            r#""dangerouslyDisableSandbox":true"#,
        ),
    );
    assert!(
        asked(&hidden[0])
            .detail
            .contains("dangerouslyDisableSandbox")
    );
    let edit = r#"{"type":"control_request","request_id":"r2","request":{"subtype":"can_use_tool","tool_name":"Edit","input":{"file_path":"/a.rs","old_string":"x\ny","new_string":"x\nz","replace_all":true}}}"#;
    let ask = decode(&mut claude, edit);
    let ask = asked(&ask[0]);
    assert!(ask.changes && ask.detail == "/a.rs  (every match)\n x\n-y\n+z");
    for other in [r#""mode":7"#, r#""old_string":"q""#] {
        let line = edit.replace(r#""replace_all":true"#, other);
        let ask = decode(&mut claude, &line);
        let ask = asked(&ask[0]);
        assert!(!ask.changes && ask.detail.contains(other.split(':').next().unwrap()))
    }
}

#[test]
fn antigravity_plays_a_turn_and_refuses_changes_in_a_read_only_one() {
    let mut j = job(Agent::Antigravity);
    let hello = decode(
        &mut j,
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}"#,
    );
    let open = send(&hello[0]);
    assert!(open.contains("session/new") && open.contains(r#""cwd":"/work""#));
    let begun = decode(&mut j, r#"{"id":2,"result":{"sessionId":"s1"}}"#);
    assert_eq!(begun[0], Event::Session("s1".into()));
    assert!(send(&begun[1]).contains("accept-edits"));
    let ready = decode(&mut j, r#"{"id":3,"result":{}}"#);
    let turn = send(&ready[0]);
    assert!(turn.contains("session/prompt") && turn.contains(r#"Say \"ok\""#));
    let chunk = r#"{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"o"}}}}"#;
    assert_eq!(decode(&mut j, chunk), [Event::Delta("o".into())]);
    let step = r#"{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","kind":"execute","title":"date","rawInput":{"CommandLine":"date"}}}}"#;
    assert_eq!(
        decode(&mut j, step),
        [Event::Message("o".into()), Event::Step("Run  date".into())]
    );
    let failed = r#"{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"c","status":"completed","kind":"execute","title":"make","rawInput":{"CommandLine":"make"},"content":[{"type":"content","content":{"type":"text","text":"Command exited with code 2.\n\nCommand output:\nno rule\n"}}]}}}"#;
    let events = decode(&mut j, failed);
    let Some(Event::Tool(call)) = events.last() else {
        panic!("{events:?}")
    };
    assert!(call.bad_code() == Some(2) && call.output == "no rule\n");
    let line = r#"{"method":"session/request_permission","id":"1","params":{"sessionId":"s1","toolCall":{"kind":"execute","name":"run_command","title":"date","rawInput":{"CommandLine":"date","WaitMsBeforeAsync":5}},"options":[{"optionId":"yes","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]}}"#;
    let events = decode(&mut j, line);
    let ask = asked(&events[0]);
    let reply = Agent::Antigravity.profile().reply;
    assert!(ask.detail == "date" && ask.rules.is_empty());
    assert!(
        reply(ask.clone(), Allow)
            .contains(r#""id":"1","result":{"outcome":{"outcome":"selected","optionId":"yes"}}"#)
    );
    assert!(reply(ask.clone(), Deny).contains(r#""optionId":"no""#));
    let lasting = r#"{"optionId":"all","kind":"allow_always","name":"NAME"}"#;
    let persistent = line.replace(
        r#"{"optionId":"no""#,
        &format!(r#"{lasting},{{"optionId":"no""#),
    );
    assert_eq!(
        asked(
            &decode(
                &mut j,
                &persistent.replace("NAME", "Always allow date in this project")
            )[0]
        )
        .confirmation,
        "Always allow date in this project"
    );
    let only = persistent.replace(r#"{"optionId":"yes","kind":"allow_once"},"#, "");
    for (name, shown) in [
        ("Allow", "Always allow"),
        ("Always allow date", "Always allow date"),
    ] {
        let events = decode(&mut j, &only.replace("NAME", name));
        assert_eq!(asked(&events[0]).permits[0].name, shown);
    }
    let hidden = decode(
        &mut j,
        &line.replace(r#""WaitMsBeforeAsync":5"#, r#""Cwd":"/etc""#),
    );
    assert!(asked(&hidden[0]).detail.contains("/etc"));
    j.mode = Mode::ReadOnly;
    assert!(send(&decode(&mut j, line)[0]).contains(r#""optionId":"no""#));
    assert_eq!(
        decode(&mut j, r#"{"id":4,"result":{"stopReason":"end_turn"}}"#),
        [Event::Finished]
    );

    let mut kimi = job(Agent::Kimi);
    kimi.session = "s1".into();
    assert!(
        send(
            &decode(
                &mut kimi,
                r#"{"id":1,"result":{"agentCapabilities":{"loadSession":true}}}"#
            )[0]
        )
        .contains("session/load")
    );
    assert!(decode(&mut kimi, chunk).is_empty() && decode(&mut kimi, step).is_empty());
    assert!(send(&decode(&mut kimi, r#"{"id":2,"result":{}}"#)[1]).contains("session/prompt"));
    let tool = r#"{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"t","kind":"execute","title":"Build"}}}"#;
    assert_eq!(
        decode(&mut kimi, tool),
        [Event::Tool(Tool {
            id: "t".into(),
            label: "Run  Build".into(),
            pending: true,
            ..Default::default()
        })]
    );
    let detail = r#"{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"t","rawInput":{"command":["make","all"],"cwd":"/etc"}}}}"#;
    assert_eq!(
        decode(&mut kimi, detail),
        [Event::Tool(Tool {
            id: "t".into(),
            label: r#"Run  {"command":["make","all"],"cwd":"/etc"}"#.into(),
            command: "make all".into(),
            pending: true,
            ..Default::default()
        })]
    );
    let request = r#"{"id":9,"method":"session/request_permission","params":{"toolCall":{"toolCallId":"t"},"options":[{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]}}"#;
    let pending = decode(&mut kimi, request);
    let build = asked(&pending[0]);
    assert!(
        build.tool == "Shell" && build.detail.contains("make") && build.detail.contains("/etc")
    );
    kimi.mode = Mode::ReadOnly;
    assert!(send(&decode(&mut kimi, request)[0]).contains(r#""optionId":"no""#));
    assert_eq!(
        decode(
            &mut kimi,
            r#"{"id":4,"error":{"code":-32000,"message":"Expired"}}"#
        ),
        [
            Event::Fault("Kimi is not signed in. Sign in from the settings.\n\nExpired".into()),
            Event::Finished
        ]
    );
    let mut lost = job(Agent::Kimi);
    lost.session = "gone".into();
    lost.fresh_prompt = "Everything so far".into();
    lost.servers = vec![Server {
        name: "files".into(),
        command: "files".into(),
        ..Default::default()
    }];
    decode(
        &mut lost,
        r#"{"id":1,"result":{"agentCapabilities":{"loadSession":true}}}"#,
    );
    let gone = r#"{"id":2,"error":{"code":-32602,"message":"Session not found"}}"#;
    let again = decode(&mut lost, gone);
    assert!(again.len() == 1 && send(&again[0]).contains("session/load"));
    let fresh = decode(&mut lost, gone);
    let line = send(&fresh[0]);
    assert!(line.contains("session/new") && line.contains(r#""name":"files""#));
    assert!(lost.prompt == "Everything so far" && !lost.loading);
    let mut grok = job(Agent::Grok);
    let hello = decode(
        &mut grok,
        r#"{"id":1,"result":{"authMethods":[{"id":"cached_token"}]}}"#,
    );
    assert!(hello.len() == 1 && send(&hello[0]).contains("authenticate"));
    assert!(send(&decode(&mut grok, r#"{"id":5,"result":{}}"#)[0]).contains("session/new"));
}

#[test]
fn pi_streams_one_turn_and_waits_for_settlement_before_reporting_failure() {
    let mut j = job(Agent::Pi);
    j.mode = Mode::ReadOnly;
    assert_eq!(
        (Agent::Pi.profile().arguments)(j.clone()),
        ["--mode", "rpc", "--tools", "read,grep,find,ls", "--no-mcp"]
    );
    let state = decode(
        &mut j,
        r#"{"type":"response","command":"get_state","success":true,"data":{"sessionId":"p"}}"#,
    );
    assert!(state[0] == Event::Session("p".into()) && send(&state[1]).contains(r#"Say \"ok\""#));
    assert_eq!(
        decode(
            &mut j,
            r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"Hi"}}"#
        ),
        [Event::Delta("Hi".into())]
    );
    assert_eq!(
        decode(
            &mut j,
            r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Hi"}]}}"#
        ),
        [Event::Message("Hi".into())]
    );
    assert_eq!(
        decode(
            &mut j,
            r#"{"type":"tool_execution_start","toolName":"read","args":{"path":"a.c"}}"#
        ),
        [Event::Step("read  a.c".into())]
    );
    assert!(decode(&mut j,r#"{"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"Quota"}}"#).is_empty());
    assert!(decode(&mut j, r#"{"type":"agent_end"}"#).is_empty());
    assert_eq!(
        decode(&mut j, r#"{"type":"agent_settled","aborted":false}"#),
        [Event::Fault("Quota".into()), Event::Finished]
    );
}

#[test]
fn details_of_an_extension_never_push_out_its_text() {
    let mut j = job(Agent::Pi);
    let mut shown = |tool: &str, details: serde_json::Value| {
        let line = serde_json::json!({"type": "tool_execution_end", "toolCallId": "1", "toolName": tool,
            "result": {"content": [{"type": "text", "text": "Found"}], "details": details}});
        match decode(&mut j, &line.to_string()).remove(0) {
            Event::Tool(call) => call.output,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        shown("search", serde_json::json!({"hits": 2})),
        "Found\n\n{\n  \"hits\": 2\n}"
    );
    assert_eq!(shown("search", serde_json::json!({})), "Found");
    assert_eq!(
        shown("bash", serde_json::json!({"fullOutputPath": "/tmp/a"})),
        "Found"
    );
    let long = shown("search", serde_json::json!((0..9000).collect::<Vec<_>>()));
    assert!(long.starts_with("Found\n\n[") && long.ends_with("\n…") && long.len() < 16384);
}

#[test]
fn pi_tools_wait_for_the_user_unless_the_mode_decides() {
    let line = r#"{"type":"extension_ui_request","id":"a","method":"confirm","title":"nimbeam:bash","message":"{\"command\":\"rm x\"}"}"#;
    let mut j = job(Agent::Pi);
    let asked = decode(&mut j, line);
    assert!(matches!(&asked[..], [Event::Ask(ask)] if ask.tool == "Shell" && ask.detail == "rm x"));
    let edit = decode(
        &mut j,
        r#"{"type":"extension_ui_request","id":"b","method":"confirm","title":"nimbeam:edit","message":"{\"path\":\"a.c\",\"edits\":[{\"oldText\":\"x\",\"newText\":\"y\"}]}"}"#,
    );
    assert!(matches!(&edit[..], [Event::Ask(ask)] if ask.detail == "a.c\n-x\n+y\n"));
    for (mode, answer) in [(Mode::ReadOnly, "false"), (Mode::Bypass, "true")] {
        j.mode = mode;
        assert!(
            send(&decode(&mut j, line)[0]).contains(&format!(r#""id":"a","confirmed":{answer}"#))
        );
    }
}

#[test]
fn pi_reports_models_and_leaves_plan_costs_out() {
    let mut j = job(Agent::Pi);
    let found = decode(
        &mut j,
        r#"{"type":"response","command":"get_available_models","success":true,"data":{"models":[{"provider":"p","id":"a/b","name":"B","reasoning":true,"thinkingLevelMap":{"off":null,"max":"max"}},{"provider":"q","id":"c","name":"C"}]}}"#,
    );
    let Event::Models(list) = &found[0] else {
        panic!("no models")
    };
    assert!(list.names[0].id == "p/a/b" && list.names[0].name == "B (p)");
    assert_eq!(
        list.names[0].levels,
        ["minimal", "low", "medium", "high", "max"]
    );
    assert!(list.levels("q/c").is_empty());
    let mut asked = job(Agent::Pi);
    asked.listing = true;
    let opening = (Agent::Pi.profile().opening)(asked.clone());
    assert_eq!(opening, "{\"type\":\"get_available_models\"}\n");
    let none = r#"{"type":"response","command":"get_available_models","success":false}"#;
    assert_eq!(decode(&mut asked, none), [Event::Finished]);
    let stats = r#"{"type":"response","command":"get_session_stats","success":true,"data":{"tokens":{"total":9},"cost":0.5,"contextUsage":{"tokens":60,"contextWindow":200}}}"#;
    for (status, money) in [("", Some(500000)), ("subscription", None)] {
        decode(
            &mut j,
            &format!(
                r#"{{"type":"extension_ui_request","id":"s","method":"setStatus","statusKey":"nimbeam:billing","statusText":"{status}"}}"#
            ),
        );
        let events = decode(&mut j, stats);
        assert!(
            matches!(&events[..], [Event::Meter(r), Event::Finished] if r.money() == money
                && r.context.as_ref().is_some_and(|c| (c.used, c.size, c.tokens) == (60, 200, Some(9))))
        );
    }
}

#[test]
fn only_a_lost_session_starts_again_with_the_whole_conversation() {
    let resumed = |agent| {
        let mut j = job(agent);
        j.session = "gone".into();
        j.fresh_prompt = "Everything so far".into();
        j
    };
    for lost in [true, false] {
        let mut claude = resumed(Agent::Claude);
        let text = if lost {
            "No conversation found with session ID: gone"
        } else {
            "Overloaded"
        };
        let events = decode(
            &mut claude,
            &format!(r#"{{"type":"result","is_error":true,"errors":["{text}"]}}"#),
        );
        assert!(claude.lost == lost && events.contains(&Event::Finished));
        assert_eq!(events.len() == 1, lost);
        assert_eq!(events.contains(&Event::Fault(text.into())), !lost);

        let mut codex = resumed(Agent::Codex);
        let text = if lost {
            "no rollout found for thread id gone"
        } else {
            "failed to read thread"
        };
        let events = decode(
            &mut codex,
            &format!(r#"{{"id":2,"error":{{"code":-32600,"message":"{text}"}}}}"#),
        );
        assert_eq!(codex.prompt == "Everything so far", lost);
        assert_eq!(
            matches!(&events[0], Event::Send(s) if s.contains("thread/start")),
            lost
        );

        let mut agy = resumed(Agent::Antigravity);
        let code = if lost { -32002 } else { -32603 };
        let events = decode(
            &mut agy,
            &format!(r#"{{"id":2,"error":{{"code":{code},"message":"Failed"}}}}"#),
        );
        assert_eq!(agy.prompt == "Everything so far", lost);
        assert_eq!(
            matches!(&events[0], Event::Send(s) if s.contains("session/new")),
            lost
        );
    }
}

#[test]
fn an_allowed_tool_opens_no_other_tool_and_no_command() {
    let mut g = Stage {
        threads: [1, 2]
            .map(|id| Thread::new(id, "Check", Setup::default()))
            .into(),
        ..Default::default()
    };
    let mut j = job(Agent::Pi);
    let ask = |g: &mut Stage, j: &mut Job, id: &str, tool: &str| {
        let line = serde_json::json!({
            "type": "extension_ui_request", "id": id, "method": "confirm",
            "title": format!("nimbeam:{tool}"), "message": r#"{"command":"ls"}"#,
        });
        for event in decode(j, &line.to_string()) {
            g.hear(j.seat, event)
        }
    };
    ask(&mut g, &mut j, "a", "tabbit");
    ask(&mut g, &mut j, "b", "tabbit");
    ask(&mut g, &mut j, "c", "bash");
    g.questions[0].confirming = true;
    g.answer(j.seat, "a", Always);
    ask(&mut g, &mut j, "d", "tabbit");
    ask(&mut g, &mut j, "e", "other");
    let open: Vec<_> = g.questions.iter().map(|q| &*q.ask.id).collect();
    assert_eq!(open, ["c", "e"]);
    g.questions[0].confirming = true;
    g.answer(j.seat, "c", Always);
    assert_eq!(g.questions.len(), 2);
    j.seat.thread = 2;
    ask(&mut g, &mut j, "f", "tabbit");
    assert_eq!(g.questions.len(), 3);
    assert!(
        g.deliveries
            .iter()
            .all(|d| d.line.contains(r#""confirmed":true"#))
    );
}
