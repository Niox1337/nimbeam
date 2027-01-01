use crate::*;

pub(super) fn hear_line(g: &mut Stage, j: &mut Job, line: &str) {
    for event in decode(j, line) {
        g.hear(j.seat, event)
    }
}

#[test]
fn a_nested_tool_result_stays_out_of_saved_history() -> serde_json::Result<()> {
    let mut j = job(Agent::Claude);
    let mut g = Stage {
        threads: vec![Thread::new(1, "Check", Setup::default())],
        ..Default::default()
    };
    for line in [
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"p","name":"Agent","input":{"subagent_type":"Explore"}}]}}"#,
        r#"{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"I"}}}"#,
        r#"{"type":"assistant","parent_tool_use_id":"p","message":{"content":[{"type":"tool_use","id":"c","name":"Bash","input":{"command":"ls"}}]}}"#,
        r#"{"type":"user","parent_tool_use_id":"p","message":{"content":[{"type":"tool_result","tool_use_id":"c","is_error":true,"content":[{"type":"text","text":"private"}]}]}}"#,
    ] {
        hear_line(&mut g, &mut j, line)
    }
    g.hear(j.seat, Event::Message("I checked.".into()));
    let saved = serde_json::to_string(&g.threads[0])?;
    let t: Thread = serde_json::from_str(&saved)?;
    assert!(!saved.contains("private") && t.entries[0].text == "Agent  Explore");
    assert_eq!(t.entries.len(), 3);
    assert_eq!(t.entries[1].text, "I checked.");
    assert!(t.entries[2].parent == Some(0) && t.entries[2].failed);
    let call = &g.tools[&1].details[&2];
    assert!(call.output == "private" && call.command == "ls");
    assert_eq!(output_tail(&"a\n".repeat(201)), "a\n".repeat(200));
    assert_eq!(output_tail(&"界".repeat(6000)), "界".repeat(5461));
    Ok(())
}

#[test]
fn a_revised_patch_protects_only_its_own_approval_and_retains_the_grant() {
    let mut j = job(Agent::Codex);
    j.session = "t".into();
    let mut g = Stage {
        threads: vec![Thread::new(1, "Check", Setup::default())],
        ..Default::default()
    };
    let patch = r#"{"method":"item/fileChange/patchUpdated","params":{"threadId":"t","turnId":"u","itemId":"f","changes":[{"path":"a","diff":"+first"}]}}"#;
    let ask = r#"{"id":1,"method":"item/fileChange/requestApproval","params":{"threadId":"t","turnId":"u","itemId":"f","grantRoot":"/work","reason":"Build"}}"#;
    hear_line(&mut g, &mut j, patch);
    hear_line(&mut g, &mut j, ask);
    hear_line(
        &mut g,
        &mut j,
        &ask.replace("1,", "2,").replace(r#""f""#, r#""b""#),
    );
    assert_eq!(
        g.questions[0].ask.detail,
        "a\n+first\n\nAllows every edit in /work\n\nBuild"
    );
    assert!(g.questions[0].changed_ns.is_none());
    let update = patch.replace("+first", "+second");
    hear_line(&mut g, &mut j, &update.replace(r#""u""#, r#""other""#));
    assert!(g.questions[0].changed_ns.is_none());
    g.questions[0].confirming = true;
    g.now_ns = 100;
    hear_line(&mut g, &mut j, &update);
    assert_eq!(
        g.questions[0].ask.detail,
        "a\n+second\n\nAllows every edit in /work\n\nBuild"
    );
    assert!(g.questions[1].changed_ns.is_none() && !g.questions[0].confirming);
    g.now_ns += 499999999;
    hear_line(&mut g, &mut j, &update);
    g.answer(j.seat, "1", Answer::Allow);
    assert!(g.deliveries.is_empty() && g.questions.len() == 2);
    g.now_ns += 1;
    g.answer(j.seat, "1", Answer::Allow);
    assert!(g.deliveries.len() == 1 && g.questions.len() == 1);
    hear_line(&mut g, &mut j, &update.replace(r#""f""#, r#""b""#));
    g.answer(j.seat, "2", Answer::Deny);
    assert!(g.questions.is_empty() && g.deliveries[1].line.contains("decline"));
}

#[test]
fn codex_keeps_command_tails_and_child_sessions_separate_across_interleaved_events()
-> serde_json::Result<()> {
    let mut j = job(Agent::Codex);
    j.session = "t".into();
    let mut g = Stage {
        threads: vec![Thread::new(1, "Check", Setup::default())],
        ..Default::default()
    };
    let start = r#"{"method":"item/started","params":{"threadId":"t","turnId":"u","item":{"id":"run","type":"commandExecution","command":"ls"}}}"#;
    let delta = r#"{"method":"item/commandExecution/outputDelta","params":{"threadId":"t","turnId":"u","itemId":"run","delta":"x"}}"#;
    hear_line(&mut g, &mut j, start);
    hear_line(
        &mut g,
        &mut j,
        &delta.replace(r#""x""#, &encode(&"a\n".repeat(201))),
    );
    hear_line(&mut g, &mut j, delta);
    hear_line(&mut g, &mut j, &delta.replace(r#""u""#, r#""other""#));
    g.hear(j.seat, Event::Delta("A".into()));
    hear_line(
        &mut g,
        &mut j,
        r#"{"method":"item/completed","params":{"threadId":"t","item":{"type":"collabAgentToolCall","receiverThreadIds":["c"],"status":"completed","agentsStates":{"c":{"status":"running"}}}}}"#,
    );
    hear_line(
        &mut g,
        &mut j,
        r#"{"method":"item/completed","params":{"threadId":"t","item":{"type":"subAgentActivity","agentThreadId":"c","agentPath":"Scout","kind":"started"}}}"#,
    );
    hear_line(&mut g, &mut j, &start.replace(r#""t""#, r#""c""#));
    hear_line(
        &mut g,
        &mut j,
        r#"{"method":"item/agentMessage/delta","params":{"threadId":"c","delta":"private"}}"#,
    );
    hear_line(
        &mut g,
        &mut j,
        r#"{"id":4,"method":"item/commandExecution/requestApproval","params":{"threadId":"c","command":"ls"}}"#,
    );
    g.hear(j.seat, Event::Message("Answer".into()));
    assert!(g.questions[0].ask.child == "Scout" && g.threads[0].entries.len() == 4);
    assert!(g.threads[0].entries[1].text == "Answer" && g.threads[0].entries[3].parent == Some(2));
    let child = &g.tools[&1].details[&2];
    assert!(!child.done && child.output == "private");
    assert_eq!(
        g.tools[&1].details[&0].output,
        format!("{}x", "a\n".repeat(199))
    );
    hear_line(
        &mut g,
        &mut j,
        r#"{"method":"item/completed","params":{"threadId":"t","turnId":"u","item":{"id":"run","type":"commandExecution","aggregatedOutput":"final","exitCode":9}}}"#,
    );
    hear_line(&mut g, &mut j, delta);
    let run = &g.tools[&1].details[&0];
    assert!(run.output == "final" && run.command == "ls" && run.code == Some(9));
    hear_line(
        &mut g,
        &mut j,
        &delta
            .replace(r#""t""#, r#""c""#)
            .replace(r#""x""#, &encode(&"界".repeat(6000))),
    );
    assert_eq!(g.tools[&1].details[&3].output, "界".repeat(5461));
    hear_line(
        &mut g,
        &mut j,
        r#"{"method":"item/completed","params":{"threadId":"c","turnId":"u","item":{"id":"run","type":"commandExecution","aggregatedOutput":""}}}"#,
    );
    assert!(g.tools[&1].details[&3].output.is_empty());
    g.ended(j.seat, Outcome::Done);
    let saved: Thread = serde_json::from_str(&encode(&g.threads[0]))?;
    assert!(saved.entries[0].exit_code == Some(9) && saved.entries[2].child);
    let child = &g.tools[&1].details[&2];
    assert!(child.done && child.result.is_empty());
    Ok(())
}

#[test]
fn the_user_hears_once_of_a_call_that_only_repeats_itself() {
    let mut g = Stage {
        threads: vec![Thread {
            id: 7,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut call = |id: usize, label: &str, output: &str| {
        let call = Tool {
            id: id.to_string(),
            label: label.into(),
            output: output.into(),
            done: true,
            ..Default::default()
        };
        record_tool(
            &mut g,
            0,
            Seat {
                thread: 7,
                ..Default::default()
            },
            call,
        );
        g.news.len()
    };
    for id in 0..4 {
        assert_eq!(call(id, "Read  a.rs", "one"), 0);
        assert_eq!(call(id + 100, "Read  a.rs", &id.to_string()), 0)
    }
    assert_eq!(call(10, "Edit  a.rs", "done"), 0);
    for id in 20..24 {
        assert_eq!(call(id, "Read  a.rs", "one"), 0)
    }
    assert_eq!(call(24, "Read  a.rs", "one"), 1);
    for id in 30..40 {
        assert_eq!(call(id, "Read  a.rs", "one"), 1)
    }
}
