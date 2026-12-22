use crate::*;

use super::activity_tests::hear_line;

#[test]
fn plans_replace_whole_lists_and_waits_follow_their_own_session_and_lifecycle() {
    let mut j = job(Agent::OpenCode);
    j.session = "s".into();
    let mut g = Stage {
        threads: vec![Thread::new(
            1,
            "",
            Setup {
                folder: "/work".into(),
                ..Default::default()
            },
        )],
        live: vec![j.seat],
        ..Default::default()
    };
    let plan = r#"{"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"plan","entries":[{"content":"Build","status":"in_progress"},{"content":"Test","status":"pending"}]}}}"#;
    hear_line(&mut g, &mut j, plan);
    assert_eq!(g.threads[0].plan.len(), 2);
    assert!(decode(&mut j, &plan.replace("pending", "unknown")).is_empty());
    assert!(decode(&mut j, &plan.replace("in_progress", "inProgress")).is_empty());
    let mut c = job(Agent::Codex);
    c.session = "c".into();
    hear_line(
        &mut g,
        &mut c,
        r#"{"method":"turn/plan/updated","params":{"threadId":"c","turnId":"t","plan":[{"step":"Ship","status":"inProgress"}]}}"#,
    );
    assert_eq!(
        g.threads[0].plan,
        [PlanStep {
            text: "Ship".into(),
            status: PlanStatus::InProgress
        }]
    );
    hear_line(
        &mut g,
        &mut j,
        r#"{"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"plan","entries":[]}}}"#,
    );
    assert!(g.threads[0].plan.is_empty());
    let retry = r#"{"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"session_info_update","_meta":{"opencode/retry":{"nextRetryAt":"2026-10-02T12:00:05.000Z","error":{"message":"Busy"}}}}}}"#;
    assert!(decode(&mut j, &retry.replace("2026-10-02", "invalid")).is_empty());
    hear_line(&mut g, &mut j, retry);
    assert!(g.waits[&1].retry_ms > 0 && g.waits[&1].error == "Busy");
    let compact = r#"{"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"session_info_update","_meta":{"opencode/retry":null,"opencode/compaction":{"status":"started","messageId":"m"}}}}}"#;
    hear_line(&mut g, &mut j, compact);
    assert!(g.waits[&1].retry_ms == 0 && g.waits[&1].compacting.as_deref() == Some("m"));
    hear_line(&mut g, &mut j, &compact.replace("started", "failed"));
    assert!(!g.waits.contains_key(&1));
    let item = r#"{"method":"item/started","params":{"threadId":"c","item":{"type":"contextCompaction","id":"1"}}}"#;
    hear_line(&mut g, &mut c, item);
    hear_line(
        &mut g,
        &mut c,
        &item.replace("started", "completed").replace('1', "2"),
    );
    assert_eq!(g.waits[&1].compacting.as_deref(), Some("1"));
    hear_line(&mut g, &mut c, &item.replace("started", "completed"));
    assert!(!g.waits.contains_key(&1));
    let mut claude = job(Agent::Claude);
    hear_line(
        &mut g,
        &mut claude,
        r#"{"type":"system","subtype":"status","status":"compacting"}"#,
    );
    assert!(g.waits.contains_key(&1));
    hear_line(
        &mut g,
        &mut claude,
        r#"{"type":"system","subtype":"compact_boundary"}"#,
    );
    assert!(!g.waits.contains_key(&1));
    let mut pi = job(Agent::Pi);
    g.usage.now_ms = 3000;
    hear_line(
        &mut g,
        &mut pi,
        r#"{"type":"auto_retry_start","delayMs":5000,"errorMessage":"Busy"}"#,
    );
    assert_eq!(g.waits[&1].retry_ms, 8000);
    g.ended(pi.seat, Outcome::Stopped);
    assert!(!g.waits.contains_key(&1));
}
