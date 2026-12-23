use super::test_helper::*;
use super::*;
#[test]
fn context_actions_keep_the_composer_still_and_continue_without_the_old_session() {
    let mut s = sample();
    s.now_ms = 8;
    s.stage.threads[0].remember(Agent::Claude, "session", 0);
    s.stage.threads[0].contexts.push(Context {
        used: 84000,
        size: 200000,
        ..Default::default()
    });
    let data = nimbeam_core::Reading {
        billing: Billing::Subscription,
        limits: vec![Limit {
            name: "Week".into(),
            used: 33,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(usage_share(&s, &data, &s.window_usage()), Some(33));
    s.stage.usage.accounts.insert(
        s.setup.lead().key(),
        Allowance {
            data,
            ..Default::default()
        },
    );
    s.update(Msg::Meter(MeterMsg::Open(Meter::Usage)));
    assert_eq!(s.meters.open, Some(Meter::Usage));
    s.update(Msg::Dismiss);
    assert!(s.meters.open.is_none());
    s.update(Msg::Meter(MeterMsg::Open(Meter::Context)));
    assert_eq!(s.meters.open, Some(Meter::Context));
    s.update(Msg::Meter(MeterMsg::Continue));
    assert_eq!(s.current, Some(8));
    assert_eq!(s.window_usage().size, 0);
    assert!(s.stage.threads[0].session(Agent::Claude, 0).is_empty());
    assert!(
        s.stage.threads[0]
            .catch_up(Agent::Claude, false, 0, "")
            .contains(TEXT)
    );
    assert_eq!(s.stage.threads[1].session(Agent::Claude, 0), "session");
}
#[test]
fn antigravity_ring_follows_the_thread_model_then_the_session_model_then_the_tightest_group() {
    let mut s = sample();
    s.setup.conductor = Agent::Antigravity;
    s.stage.threads[0].conductor = Agent::Antigravity;
    let data = nimbeam_core::Reading {
        limits: vec![
            Limit {
                group: "Gemini Models".into(),
                name: "Week".into(),
                used: 21,
                ..Default::default()
            },
            Limit {
                group: "Claude and GPT models".into(),
                name: "Week".into(),
                used: 67,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    s.stage.threads[0].contexts.push(Context {
        member: s.setup.lead().key(),
        model: "Gemini".into(),
        ..Default::default()
    });
    let c = s.window_usage();
    assert_eq!(usage_share(&s, &data, &c), Some(21));
    s.stage.threads[0].model = "Claude".into();
    assert_eq!(usage_share(&s, &data, &c), Some(67));
    s.stage.threads[0].model.clear();
    assert_eq!(usage_share(&s, &data, &Context::default()), Some(67));
}
