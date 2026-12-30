use crate::*;
use serde_json::{Value, json};

#[test]
fn only_a_matching_turn_accepts_a_steer_and_a_refusal_leaves_the_queue_intact()
-> serde_json::Result<()> {
    let mut j = job(Agent::Codex);
    j.session = "session".into();
    j.seat.account = 8;
    let mut g = Stage {
        available: vec![
            j.seat.member(),
            Member {
                agent: Agent::Codex,
                account: 0,
            },
        ],
        live: vec![j.seat],
        ..Default::default()
    };
    let mut setup = Setup {
        folder: "/work".into(),
        conductor: Agent::Codex,
        ..Default::default()
    };
    g.restore(Thread::new(1, "Test", setup.clone()));
    for e in decode(&mut j, r#"{"id":3,"result":{"turn":{"id":"turn"}}}"#) {
        g.hear(j.seat, e)
    }
    for account in [0, 8, 8] {
        setup.account = account;
        assert!(
            g.submit(
                Some(1),
                Prompt {
                    text: "Follow".into(),
                    files: vec!["/a".into()],
                    from: None,
                },
                setup.clone(),
                2,
                false
            )
            .is_some()
        );
    }
    assert!(!g.steer(1, 2) && g.steer(1, 3) && !g.steer(1, 3));
    let line: Value = serde_json::from_str(&steering_line(&mut g, &mut j))?;
    assert!(line["method"] == "turn/steer" && line["params"]["expectedTurnId"] == "turn");
    let ack = json!({"id":line["id"],"result":{"turnId":"turn"}}).to_string();
    g.hear(j.seat, Event::Delta("Hello ".into()));
    for _ in 0..2 {
        for e in decode(&mut j, &ack) {
            g.hear(j.seat, e)
        }
    }
    g.hear(j.seat, Event::Delta("world".into()));
    g.hear(j.seat, Event::Message("Hello world".into()));
    assert!(
        g.threads[0].entries.len() == 2
            && g.threads[0].entries[0].text == "Hello world"
            && g.threads[0].entries[1].text == "Follow\n/a"
            && g.threads[0].entries[1].account == 8
    );
    assert!(g.steer(1, 4));
    let second: Value = serde_json::from_str(&steering_line(&mut g, &mut j))?;
    let error = json!({"id":second["id"],"error":{"message":"ended"}}).to_string();
    for e in decode(&mut j, &error) {
        g.hear(j.seat, e)
    }
    g.ended(j.seat, Outcome::Done);
    assert!(g.jobs.is_empty() && g.threads[0].queue.len() == 2 && g.threads[0].queue[1].id == 4);
    Ok(())
}

#[test]
fn a_steer_is_sent_once_and_one_that_was_never_sent_starts_the_next_run() {
    let mut j = job(Agent::Claude);
    let mut g = Stage {
        available: vec![j.seat.member()],
        live: vec![j.seat],
        ..Default::default()
    };
    let setup = Setup {
        folder: "/work".into(),
        conductor: Agent::Claude,
        ..Default::default()
    };
    g.restore(Thread::new(1, "Test", setup.clone()));
    for text in ["Written", "Unwritten"] {
        let prompt = Prompt {
            text: text.into(),
            ..Default::default()
        };
        assert!(g.submit(Some(1), prompt, setup.clone(), 2, false).is_some());
    }
    for e in decode(
        &mut j,
        r#"{"type":"system","subtype":"init","session_id":"s"}"#,
    ) {
        g.hear(j.seat, e)
    }
    assert!(g.steer(1, 2) && !g.prompts.answers_later(j.seat));
    let line: Value = serde_json::from_str(&steering_line(&mut g, &mut j)).expect("a line");
    assert!(g.prompts.answers_later(j.seat) && g.prompts.paused(1));
    let echo = json!({"type":"user","isReplay":true,"uuid":line["uuid"]}).to_string();
    for e in decode(&mut j, &echo) {
        g.hear(j.seat, e)
    }
    assert!(!g.prompts.answers_later(j.seat) && g.threads[0].queue.len() == 1);
    assert!(g.steer(1, 3));
    g.ended(j.seat, Outcome::Done);
    assert!(g.threads[0].queue.is_empty() && g.jobs.len() == 1);
    assert!(g.jobs[0].prompt.ends_with("Unwritten"));
}
