use crate::*;

use super::activity_tests::hear_line;

#[test]
fn acp_forms_require_typed_answers_omit_blanks_and_honour_withdrawal() {
    let mut j = job(Agent::Gemini);
    j.session = "s".into();
    let mut g = Stage::default();
    g.restore(Thread::new(
        1,
        "Form",
        Setup {
            folder: "/work".into(),
            conductor: Agent::Gemini,
            ..Default::default()
        },
    ));
    assert!(acp_opening(j.clone()).contains(r#""elicitation":{"form":{}}"#));
    let ask = r#"{"id":"q","method":"elicitation/create","params":{"mode":"form","sessionId":"s","message":"Choose","requestedSchema":{"type":"object","properties":{"colour":{"type":"string","oneOf":[{"const":"r","title":"Red"}]},"sizes":{"type":"array","items":{"anyOf":[{"const":"s","title":"Small"},{"const":"l","title":"Large"}]},"minItems":2},"reuse":{"type":"boolean"},"scale":{"type":"number","minimum":0},"note":{"type":"string"},"skip":{"type":"integer"}},"required":["colour","sizes","reuse","scale","note"]}}}"#;
    hear_line(&mut g, &mut j, ask);
    let id = &encode("q");
    assert!(g.questions.len() == 1 && !g.respond(j.seat, id, FormAction::Accept));
    let qs = &mut g.questions[0].ask.questions;
    qs[0].choose(0);
    qs[1].choose(0);
    qs[2].choose(1);
    qs[3].write("-1".into());
    qs[4].write("ok".into());
    assert!(!g.respond(j.seat, id, FormAction::Accept));
    g.questions[0].ask.questions[3].write("1.5".into());
    assert!(!g.respond(j.seat, id, FormAction::Accept));
    g.questions[0].ask.questions[1].choose(1);
    assert!(
        g.respond(j.seat, id, FormAction::Accept) && !g.respond(j.seat, id, FormAction::Accept)
    );
    assert!(g.deliveries[0].line.contains(r#""action":"accept","content":{"colour":"r","sizes":["s","l"],"reuse":false,"scale":1.5,"note":"ok"}"#));
    hear_line(&mut g, &mut j, ask);
    assert!(
        g.respond(j.seat, id, FormAction::Decline)
            && g.deliveries[1].line.contains(r#""action":"decline""#)
    );
    let bad = decode(&mut j, &ask.replace("integer", "object"));
    assert!(
        matches!(&bad[0],Event::Send(no) if no.contains("decline"))
            && matches!(bad[1], Event::Step(_))
    );
    hear_line(&mut g, &mut j, ask);
    hear_line(
        &mut g,
        &mut j,
        r#"{"method":"$/cancel_request","params":{"requestId":"q"}}"#,
    );
    assert!(g.questions.is_empty() && g.deliveries[2].line.contains(r#""action":"cancel""#));
    let scoped = ask.replace(r#""sessionId":"s""#, r#""requestId":1"#);
    assert!(matches!(decode(&mut j, &scoped)[0], Event::Ask(_)));
    assert!(
        matches!(&decode(&mut j,&scoped.replace(r#""requestId":1"#,r#""requestId":6"#))[0],Event::Send(no) if no.contains("decline"))
    );
}

#[test]
fn open_code_steers_only_when_supported_and_consumes_each_injected_prompt_once()
-> serde_json::Result<()> {
    let mut j = job(Agent::OpenCode);
    let setup = Setup {
        folder: "/work".into(),
        conductor: Agent::OpenCode,
        ..Default::default()
    };
    let mut g = Stage {
        available: vec![j.seat.member()],
        live: vec![j.seat],
        ..Default::default()
    };
    g.restore(Thread::new(1, "Test", setup.clone()));
    assert!(
        g.submit(
            Some(1),
            Prompt {
                text: "Follow".into(),
                ..Default::default()
            },
            setup,
            2,
            false
        )
        .is_some()
    );
    let ready = r#"{"id":2,"result":{"sessionId":"s"}}"#;
    hear_line(&mut g, &mut j, ready);
    assert!(!g.steer(1, 2));
    j = job(Agent::OpenCode);
    decode(
        &mut j,
        r#"{"id":1,"result":{"_meta":{"steering":{"supported":true}}}}"#,
    );
    hear_line(&mut g, &mut j, ready);
    let chunk = r#"{"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Before"}}}}"#;
    hear_line(&mut g, &mut j, chunk);
    assert!(g.steer(1, 2));
    let line: serde_json::Value = serde_json::from_str(&steering_line(&mut g, &mut j))?;
    assert_eq!(text_at(&line, "method"), "_session/steering");
    assert_eq!(text_at(&line["params"], "sessionId"), "s");
    assert!(steering_line(&mut g, &mut j).is_empty());
    let ack = format!(
        r#"{{"id":{},"result":{{"outcome":"injected"}}}}"#,
        encode(text_at(&line, "id"))
    );
    for _ in 0..2 {
        hear_line(&mut g, &mut j, &ack)
    }
    hear_line(&mut g, &mut j, &chunk.replace("Before", "After"));
    hear_line(
        &mut g,
        &mut j,
        r#"{"id":4,"result":{"stopReason":"end_turn"}}"#,
    );
    g.ended(j.seat, Outcome::Done);
    assert!(g.jobs.is_empty() && g.threads[0].queue.is_empty());
    let entries = &g.threads[0].entries;
    assert!(entries.len() == 3 && entries[1].text == "Follow" && entries[2].text == "After");
    Ok(())
}

#[test]
fn an_acp_request_is_answered_with_the_chosen_option_and_never_by_itself() {
    let mut j = job(Agent::Gemini);
    let mut g = Stage {
        threads: vec![Thread::new(1, "Check", Setup::default())],
        ..Default::default()
    };
    let line = r#"{"id":9,"method":"session/request_permission","params":{"toolCall":{"toolCallId":"t","kind":"execute","title":"ls"},"options":[{"optionId":"server","name":"Always allow the server","kind":"allow_always"},{"optionId":"tool","name":"Always allow the tool","kind":"allow_always"},{"optionId":"no","name":"No","kind":"reject_once"}]}}"#;
    hear_line(&mut g, &mut j, line);
    let names = g.questions[0].ask.permits.iter().map(|p| p.name.as_str());
    let names: Vec<_> = names.collect();
    assert_eq!(
        names,
        ["Always allow the server", "Always allow the tool", "No"]
    );
    g.answer(j.seat, "9", Answer::Allow);
    g.permit(j.seat, "8", 1);
    g.permit(j.seat, "9", 3);
    assert!(g.deliveries.is_empty());
    g.permit(j.seat, "9", 1);
    assert!(g.questions.is_empty() && g.deliveries.len() == 1);
    assert!(g.deliveries[0].line.contains(r#""id":9,"#));
    assert!(g.deliveries[0].line.contains(r#""optionId":"tool""#));
    for mode in [Mode::Bypass, Mode::ReadOnly] {
        j.mode = mode;
        let events = decode(&mut j, line);
        assert!(
            matches!(events.last(), Some(Event::Send(no)) if !no.contains("server") && !no.contains("tool"))
        );
    }
}
