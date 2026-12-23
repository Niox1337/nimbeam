use super::test_helper::*;
use super::*;
#[test]
fn the_status_line_keeps_the_last_unfinished_plan_and_its_place_until_the_next_prompt() {
    let mut s = sample();
    s.stage.live.push(seat(7));
    s.stage.heard_ns.insert(7, 1000000000);
    assert_eq!(quiet_seconds(&s, 20999999999), 0);
    assert_eq!(quiet_seconds(&s, 21000000000), 20);
    s.stage.questions.push(Question {
        seat: seat(7),
        ask: Ask {
            id: "a".into(),
            tool: "Test".into(),
            ..Default::default()
        },
        ..Default::default()
    });
    assert_eq!(quiet_seconds(&s, 46000000000), 0);
    s.stage.questions.clear();
    let wait = s.stage.waits.entry(7).or_default();
    wait.retry_ms = 5000;
    wait.error = "Busy".into();
    s.update(Msg::Meter(MeterMsg::Open(Meter::Retry)));
    assert!(status_available(&s, Meter::Retry));
    s.stage.waits.clear();
    assert!(!status_available(&s, Meter::Retry));
    s.update(Msg::Dismiss);
    s.stage.threads[0].plan = vec![
        PlanStep {
            text: "Read".into(),
            status: PlanStatus::Completed,
        },
        PlanStep {
            text: "Edit".into(),
            status: PlanStatus::InProgress,
        },
    ];
    s.stage.ended(seat(7), Outcome::Done);
    assert_eq!(quiet_seconds(&s, 46000000000), 0);
    s.update(Msg::Meter(MeterMsg::Open(Meter::Plan)));
    assert!(status_available(&s, Meter::Plan));
    assert_eq!(s.stage.threads[0].plan[1].status, PlanStatus::InProgress);
    assert_eq!(
        s.stage.request(Some(7), "Continue", &s.setup, 8, false),
        Some(7)
    );
    assert!(s.stage.threads[0].plan.is_empty() && !status_available(&s, Meter::Plan));
}
