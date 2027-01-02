use super::test_helper::*;
use super::*;
#[test]
fn context_actions_keep_the_composer_still_and_continue_without_the_old_session() -> Result {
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
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    save(dir, &s.stage.threads[0])?;
    s.stage.threads[0].drop_entries();
    let msg = Msg::Meter(MeterMsg::Continue);
    assert!(prepare_message(&mut s, dir, &msg));
    s.update(msg);
    assert_eq!(s.current, Some(8));
    assert_eq!(s.window_usage().size, 0);
    assert!(s.stage.threads[0].session(Agent::Claude, 0).is_empty());
    assert!(
        s.stage.threads[0]
            .catch_up(Agent::Claude, false, 0, "")
            .contains(TEXT)
    );
    assert_eq!(s.stage.threads[1].session(Agent::Claude, 0), "session");
    Ok(())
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
    let account = s
        .stage
        .usage
        .accounts
        .entry(s.setup.lead().key())
        .or_default();
    account.data.context = Some(Context {
        model: "gemini-4-neon-high".into(),
        ..Default::default()
    });
    assert_eq!(usage_share(&s, &data, &Context::default()), Some(21));
}
#[test]
fn the_default_names_the_model_that_an_agent_uses() {
    let mut s = sample();
    let list = |agent, default: &str| Models {
        agent,
        default: default.into(),
        ..Default::default()
    };
    s.models.cached = vec![list(Agent::Claude, "claude-opus-5-6[1m]")];
    let claude = s.setup.lead();
    assert_eq!(unchosen_model(&s, claude).0, "opus");
    let named = |id: &str, name: &str| nimbeam_core::ModelItem {
        id: id.into(),
        name: name.into(),
        ..Default::default()
    };
    let names = [named("opus", "Opus 5.6"), named("claude-opus-5", "Opus 5")];
    for (default, id) in [
        ("claude-opus-5-6[1m]", "opus"),
        ("claude-opus-5", "claude-opus-5"),
        ("claude-opus-5-7", "claude-opus-5-7"),
    ] {
        s.models.cached = vec![list(Agent::Claude, default)];
        s.models.cached[0].names = names.to_vec();
        assert_eq!(unchosen_model(&s, claude).0, id);
    }
    let agy = Member {
        agent: Agent::Antigravity,
        account: 0,
    };
    let mut found = list(agy.agent, "");
    for (id, name) in [
        ("gemini-4-neon", "Gemini Neon"),
        ("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
    ] {
        found.names.push(nimbeam_core::ModelItem {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        })
    }
    s.models.listed.push(found);
    for (read, id, level) in [
        ("gemini-4-neon-high", "gemini-4-neon", "high"),
        ("orchestrator-carbon", "gemini-pro-orchestrator", ""),
    ] {
        let account = s.stage.usage.accounts.entry(agy.key()).or_default();
        account.data.context = Some(Context {
            model: read.into(),
            ..Default::default()
        });
        assert_eq!(unchosen_model(&s, agy), (id.into(), level.into()));
    }
}
