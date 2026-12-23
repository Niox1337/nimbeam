use super::test_helper::*;
use super::*;
#[test]
fn a_persistent_approval_needs_a_second_click_on_the_same_live_request() {
    let mut s = sample();
    let q = Question {
        seat: seat(7),
        ask: Ask {
            id: "1".into(),
            tool: "Bash".into(),
            detail: "make all".into(),
            input: "{}".into(),
            rules: "[]".into(),
            scope: "Bash(make *)".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let confirm = |on| Msg::ConfirmAlways(seat(7), "1".into(), on);
    let answer = || Msg::Answer {
        seat: seat(7),
        id: "1".into(),
        answer: Answer::Always,
    };
    s.stage.questions.push(q.clone());
    s.update(confirm(true));
    assert!(s.stage.deliveries.is_empty() && s.stage.questions[0].confirming);
    s.update(confirm(false));
    assert!(!s.stage.questions[0].confirming && s.stage.stops.is_empty());
    s.update(confirm(true));
    s.stage.questions.clear();
    s.stage.questions.push(q);
    s.update(answer());
    assert!(s.stage.deliveries.is_empty() && !s.stage.questions[0].confirming);
    s.update(confirm(true));
    s.update(confirm(false));
    assert!(s.stage.deliveries.is_empty() && !s.stage.questions[0].confirming);
    s.update(confirm(true));
    s.update(answer());
    assert!(s.stage.questions.is_empty() && s.stage.deliveries.len() == 1);
}
#[test]
fn plan_failures_keep_the_draft_and_never_enter_the_agent_conversation() {
    for error in [
        "OpenCode did not offer Plan.",
        "OpenCode did not accept Plan.",
    ] {
        let mut s = sample();
        s.setup.conductor = Agent::OpenCode;
        s.stage.available.push(s.setup.lead());
        s.setup.mode = Mode::ReadOnly;
        s.composer.show("Review");
        s.composer.files = vec!["/work/notes".into()];
        let draft = s.composer.prompt();
        s.update(Msg::Send);
        assert_eq!(s.composer.prompt(), draft);
        let job = s.stage.jobs.pop().expect("plan request");
        let p = s.stage.plans.remove(&7).expect("pending plan");
        s.stage.plan_results.push((7, p, error.into()));
        s.stage.ended(job.seat, Outcome::Failed);
        plan_results(&mut s);
        assert_eq!(s.notice, error);
        assert_eq!(s.composer.prompt(), draft);
        assert!(
            !s.stage.threads[0]
                .entries
                .iter()
                .any(|e| e.kind == EntryKind::Prompt)
        );
        s.update(Msg::Send);
        let retry = s.stage.jobs.pop().expect("retry");
        assert!(retry.prompt.contains(TEXT));
        let p = s.stage.plans.remove(&7).expect("retry draft");
        s.stage.plan_results.push((7, p, String::new()));
        plan_results(&mut s);
        assert!(!s.composer.has_prompt());
        assert_eq!(s.setup.mode, Mode::ReadOnly);
    }
}
