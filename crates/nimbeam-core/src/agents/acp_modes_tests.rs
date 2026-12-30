use crate::*;

use super::agents_tests::send;

#[test]
fn plan_needs_an_acknowledgement_and_later_updates_belong_to_its_session() {
    let mut legacy = job(Agent::OpenCode);
    legacy.mode = Mode::ReadOnly;
    decode(
        &mut legacy,
        r#"{"id":2,"result":{"sessionId":"s","modes":{"currentModeId":"build","availableModes":[{"id":"plan"},{"id":"build"}]}}}"#,
    );
    assert!(matches!(
        decode(
            &mut legacy.clone(),
            r#"{"id":3,"result":{"currentModeId":"build"}}"#
        )[0],
        Event::Fault(_)
    ));
    let accepted = decode(&mut legacy, r#"{"id":3,"result":{}}"#);
    assert!(accepted[0] == Event::PlanReady && send(&accepted[1]).contains("session/prompt"));
    let mut j = job(Agent::OpenCode);
    j.mode = Mode::ReadOnly;
    let options = r#"{"configOptions":[{"id":"pick","type":"select","category":"mode","currentValue":"build","options":[{"value":"plan"},{"value":"build"}]}],"sessionId":"s"}"#;
    let start = decode(
        &mut j,
        &r#"{"id":2,"result":OPTIONS}"#.replace("OPTIONS", options),
    );
    assert!(send(&start[1]).contains("session/set_config_option"));
    assert!(decode(&mut j, r#"{"id":6,"result":{}}"#).is_empty());
    let reply = r#"{"id":3,"result":OPTIONS}"#.replace("OPTIONS", options);
    for line in [
        reply.as_str(),
        r#"{"id":3,"result":{}}"#,
        r#"{"id":3,"result":false}"#,
    ] {
        let refused = decode(&mut j.clone(), line);
        assert!(matches!(
            refused.as_slice(),
            [Event::Fault(_), Event::Finished]
        ));
    }
    let ok = decode(
        &mut j,
        &reply.replace(r#""currentValue":"build""#, r#""currentValue":"plan""#),
    );
    assert!(ok[0] == Event::PlanReady && send(&ok[1]).contains("session/prompt"));
    let update = r#"{"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"current_mode_update","currentModeId":"build"}}}"#;
    assert!(decode(&mut j, &update.replace(r#""s""#, r#""elsewhere""#)).is_empty());
    assert!(decode(&mut j, &update.replace(r#""build""#, "42")).is_empty());
    assert!(
        matches!(&decode(&mut j,update)[0],Event::CurrentMode(report) if report.mode==Some(Mode::Ask) && report.name=="build")
    );
    assert_eq!(j.mode, Mode::ReadOnly);
}

#[test]
fn a_rested_agent_opens_the_session_of_the_next_turn() {
    let hello = serde_json::json!({"agentCapabilities": {"promptCapabilities": {"image": true}}});
    let mut job = Job::default();
    job.seat.agent = Agent::Antigravity;
    let line = acp_again(&hello, &mut job).unwrap();
    assert!(line.contains("session/new") && job.image);
    job.session = "s1".into();
    let line = acp_again(&hello, &mut job).unwrap();
    assert!(line.contains("session/resume") && line.contains(r#""sessionId":"s1""#));
}
