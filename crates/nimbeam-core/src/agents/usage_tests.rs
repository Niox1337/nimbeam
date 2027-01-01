use crate::*;

use serde_json::from_str;

#[test]
fn claude_subscription_limits_hide_computed_session_cost() -> serde_json::Result<()> {
    let body = from_str(
        r#"{"session":{"total_cost_usd":2.5},"subscription_type":"max","rate_limits":{"limits":[{"kind":"session","percent":6},{"kind":"weekly_all","percent":33,"resets_at":"2026-12-31T03:00:00+00:00"},{"kind":"weekly_scoped","percent":90,"scope_key":"fable","scope":{"model":{"display_name":"Fable"}}}]}}"#,
    )?;
    let r = claude_usage(&body).unwrap_or_default();
    assert!(
        r.billing == Billing::Subscription && r.money().is_none() && r.tightest("") == Some(33)
    );
    assert!(r.tightest("Fable") == Some(90) && r.limits[1].reset > 0);
    let api = claude_usage(&from_str(
        r#"{"rate_limits_available":false,"session":{"total_cost_usd":2.5}}"#,
    )?)
    .unwrap_or_default();
    let mut g = Stage {
        threads: vec![Thread::new(1, "One", Setup::default())],
        ..Default::default()
    };
    g.usage.day = "2026-12-27".into();
    let seat = Seat {
        thread: 1,
        agent: Agent::Claude,
        ..Default::default()
    };
    g.hear(seat, Event::Session("s".into()));
    g.hear(
        seat,
        Event::Meter(Reading {
            session: "s".into(),
            cost: Some(2500000),
            ..Default::default()
        }),
    );
    g.hear(seat, Event::Meter(r));
    assert!(g.usage.totals(seat.member(), Some(1)).is_none());
    g.hear(seat, Event::Meter(api.clone()));
    g.hear(seat, Event::Meter(api));
    assert_eq!(
        g.usage.totals(seat.member(), Some(1)),
        Some((2500000, 2500000, 2500000))
    );
    let c=claude_context(&from_str(r#"{"totalTokens":32804,"maxTokens":1000000,"categories":[{"name":"System prompt","tokens":3172,"kind":"used"},{"name":"System tools","tokens":23536,"kind":"used"}]}"#)?).unwrap_or_default();
    assert!(
        c.context
            .is_some_and(|w| w.used == 32804 && w.categories[0].name == "System tools")
    );
    Ok(())
}

#[test]
fn codex_and_antigravity_distinguish_used_from_remaining_limits() -> serde_json::Result<()> {
    let r = codex_usage(&from_str(
        r#"{"rateLimits":{"limitId":"codex","primary":{"usedPercent":40}},"rateLimitsByLimitId":{"codex":{"limitId":"codex","primary":{"usedPercent":40,"windowDurationMins":10080,"resetsAt":1798929120},"secondary":null}}}"#,
    )?);
    assert!(r.limits.len() == 1 && r.limits[0].name == "Week" && r.tightest("") == Some(40));
    let event = codex_tokens(
        &from_str(
            r#"{"tokenUsage":{"last":{"totalTokens":42},"total":{"totalTokens":500},"modelContextWindow":100}}"#,
        )?,
        "",
    );
    let Some(Event::Meter(data)) = event else {
        panic!("Expected Meter")
    };
    assert!(
        data.context
            .is_some_and(|c| c.used == 42 && c.size == 100 && c.tokens == Some(500))
    );
    let agy=agy_usage("Gemini Models\tWeekly Limit Remaining\t79%\t2027-01-02T22:36:29Z\nClaude and GPT models\tFive Hour Limit Remaining\t100%\t\n").unwrap_or_default();
    assert!(agy.limits.len() == 2 && agy.tightest("") == Some(21) && agy.limits[0].reset > 0);
    assert!(agy.tightest("Claude") == Some(0) && agy.tightest("Gemini") == Some(21));
    assert!(agy.limits[1].group == "Claude and GPT models" && agy.limits[1].used == 0);
    Ok(())
}

#[test]
fn deep_seek_counts_only_the_matching_session_and_uses_the_last_cached_input() -> std::io::Result<()>
{
    let header = r#"{"type":"session","version":4,"id":"s","cwd":"/work"}
{"type":"request/context","data":{"contextWindow":1000}}
{"type":"assistant/message","data":{"usage":{"inputTokens":10,"totalTokens":15}}}
"#;
    let tail = r#"{"type":"assistant/message","data":{"usage":{"inputTokens":20,"cacheReadTokens":40,"outputTokens":3,"extra":1}}}
{"type":"assistant/message","data":{}}
"#;
    let mut frames = zstd::encode_all(header.as_bytes(), 0)?;
    frames.extend(zstd::encode_all(tail.as_bytes(), 0)?);
    let log = zstd::decode_all(frames.as_slice())?;
    let c = deepseek_context(&log, "s", "/work")?.unwrap_or_default();
    assert!(c.used == 60 && c.size == 1000 && c.tokens == Some(78));
    assert!(deepseek_context(&log, "other", "/work")?.is_none());
    let r=deepseek_balance(r#"{"is_available":false,"balance_infos":[{"currency":"CNY","total_balance":"0.00"},{"currency":"USD","total_balance":2}]}"#).unwrap_or_default();
    assert!(!r.balance.available && r.balance.amounts == ["CNY 0.00", "USD 2"]);
    Ok(())
}

#[test]
fn go_limits_take_every_window_and_refuse_an_answer_without_one() {
    let r = go_limits(r#"{"usage":{"rolling":{"status":"ok","percent":30,"resetsAt":"2026-11-21T15:00:00.000Z"},"weekly":{"status":"rate-limited","percent":100,"resetsAt":"2026-11-23T00:00:00.000Z"},"monthly":{"status":"ok","percent":7,"resetsAt":"2026-12-10T00:00:00.000Z"}}}"#).unwrap_or_default();
    let used: Vec<_> = r.limits.iter().map(|l| l.used).collect();
    assert_eq!(used, [30, 100, 7]);
    assert_eq!(r.limits[0].reset, 1_795_273_200);
    assert!(go_limits(r#"{"type":"error"}"#).is_none());
}

#[test]
fn resets_kept_by_claude_desktop_count_only_what_can_still_be_used() -> std::io::Result<()> {
    let id = "00000000-0000-4000-8000-000000000001";
    let key =
        format!("1/0/https://claude.ai/api/organizations/{id}/usage?cedar_ember=1&skip_spend=1");
    assert_eq!(entry_name("abc"), "6a810647363e99a9_0");
    let dir = std::env::temp_dir().join(format!("nimbeam-desktop-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let body = r#"{"cedar_ember":{"eligible":true,"grants":[
        {"id":"late","resets_left":1,"ends_at":"2027-03-09T07:59:00+00:00"},
        {"id":"soon","resets_left":2,"ends_at":"2027-01-09T07:59:00+00:00"},
        {"id":"over","resets_left":1,"ends_at":"2026-12-01T00:00:00+00:00"},
        {"id":"used","resets_left":0},
        {"id":"held","resets_left":1,"paused":true}]}}"#;
    let mut entry = 0xfcfb_6d1b_a772_5c30u64.to_le_bytes().to_vec();
    entry.resize(24, 0);
    entry.extend(key.as_bytes());
    entry.extend(zstd::encode_all(body.as_bytes(), 0)?);
    entry.extend(b"\0HTTP/1.1 200\0date:Tue, 29 Dec 2026 01:23:59 GMT\0content-encoding:zstd\0");
    std::fs::write(dir.join(entry_name(&key)), entry)?;
    let saved = cached_resets(&dir, id, 1_798_510_000).unwrap_or_default();
    let other = cached_resets(&dir, "00000000-0000-4000-8000-000000000002", 1_798_510_000);
    std::fs::remove_dir_all(&dir)?;
    let ids: Vec<_> = saved.list.iter().map(|r| r.id.as_str()).collect();
    assert!(saved.count == 3 && ids == ["soon", "late"] && other.is_none());
    assert_eq!(saved.seen, 1_798_507_439_000);
    Ok(())
}
