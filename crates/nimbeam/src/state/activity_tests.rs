use super::test_helper::*;
use super::*;
#[test]
fn a_folded_group_keeps_only_running_steps_visible_and_find_reveals_its_output() {
    let mut s = sample();
    let t = &mut s.stage.threads[0];
    t.entries[0].text = "line\n".repeat(5);
    t.push(EntryKind::Step, Agent::Codex, "Run  a");
    t.push(EntryKind::Step, Agent::Codex, "Run  b");
    t.entries[2].failed = true;
    let log = s.stage.tools.entry(7).or_default();
    let tool = log.details.entry(1).or_default();
    tool.output = "needle\n".repeat(10);
    tool.done = true;
    let other = log.details.entry(2).or_default();
    other.code = Some(2);
    other.done = true;
    other.output = " 1%\r100%\r\nok".into();
    assert_eq!(step_text(other), "Exit code 2\n100%\nok");
    let rows = step_tree(t, log, "", 0..t.entries.len());
    assert!(rows.keep.is_empty());
    log.details.entry(2).or_default().done = false;
    let rows = step_tree(t, log, "", 0..t.entries.len());
    assert!(rows.keep.contains(&2) && !rows.keep.contains(&1));
    s.update(Msg::Activity(ActivityMsg::Fold(1)));
    assert!(s.activity.open.contains(&1));
    s.update(Msg::Activity(ActivityMsg::Fold(1)));
    assert!(!s.activity.open.contains(&1));
    assert!(s.reading.above);
    s.update(Msg::Read(Read::Find));
    s.update(Msg::Read(Read::Query("needle".into())));
    let log = &s.stage.tools[&7];
    let rows = step_tree(
        &s.stage.threads[0],
        log,
        &s.reading.search.field,
        0..s.stage.threads[0].entries.len(),
    );
    assert!(rows.detail.contains(&1));
}
#[test]
fn a_score_question_keeps_its_draft_and_returns_one_answer_to_its_part() {
    let mut s = sample();
    let seat = Seat {
        part: Some(1),
        ..seat(7)
    };
    let mut j = nimbeam_core::Job::default();
    j.seat = seat;
    let line = r#"{"type":"control_request","request_id":"q","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Where?","options":[{"label":"A"},{"label":"B"}],"multiSelect":true}]}}}"#;
    for e in nimbeam_core::decode(&mut j, line) {
        s.stage.hear(seat, e)
    }
    s.update(Msg::Activity(ActivityMsg::Choose(seat, "q".into(), 0, 1)));
    s.update(Msg::Activity(ActivityMsg::Write(
        seat,
        "q".into(),
        0,
        "C".into(),
    )));
    s.update(Msg::New);
    s.update(Msg::Open(7));
    assert_eq!(s.stage.questions[0].ask.questions[0].own, "C");
    s.now_ms = 500;
    s.update(Msg::Activity(ActivityMsg::Send(
        seat,
        "q".into(),
        FormAction::Accept,
    )));
    assert_eq!(s.stage.deliveries.len(), 1);
    assert_eq!(s.stage.deliveries[0].seat, seat);
    assert!(
        s.stage.deliveries[0]
            .line
            .contains(r#""answers":{"Where?":"B, C"}"#)
            && s.stage.questions.is_empty()
    );
}
#[test]
fn an_acp_child_stays_folded_while_its_edit_acquires_a_target_and_a_diff() {
    let mut s = sample();
    let t = &mut s.stage.threads[0];
    t.push(EntryKind::Step, Agent::OpenCode, "Scout");
    t.entries[1].child = true;
    t.push(EntryKind::Step, Agent::OpenCode, "Edit  file.c");
    t.entries[2].parent = Some(1);
    let log = s.stage.tools.entry(7).or_default();
    log.details.entry(1).or_default().output = "private".into();
    let rows = step_tree(t, log, "", 0..t.entries.len());
    assert_eq!(rows.children[&1], [2]);
    assert!(rows.detail.is_empty());
    assert!(
        step_tree(t, log, "Edit  file.c", 0..t.entries.len())
            .detail
            .contains(&1)
    );
    let tool = log.details.entry(2).or_default();
    tool.done = true;
    tool.diffs = vec![
        ToolDiff {
            path: "a".into(),
            before: "before".into(),
            after: "after".into(),
        },
        ToolDiff {
            path: "b".into(),
            before: String::new(),
            after: "created".into(),
        },
    ];
    for word in ["before", "after", "created", "private"] {
        assert!(
            step_tree(t, log, word, 0..t.entries.len())
                .detail
                .contains(&1)
        )
    }
    assert!(
        !serde_json::to_string(t)
            .expect("thread")
            .contains("private")
    );
}
