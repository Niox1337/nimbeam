use crate::*;

use super::agents_tests::send;
#[test]
fn codex_sends_the_bundled_id_and_effort_on_resume_and_on_the_turn() {
    let list = bundled_models(
        r#"{"models":[{"slug":"m","display_name":"Model","supported_reasoning_levels":[{"effort":"high"}]}]}"#,
    );
    let mut j = job(Agent::Codex);
    j.session = "t".into();
    j.model = list.names[0].id.clone();
    j.effort = list.levels(&j.model)[0].id.clone();
    let open = decode(&mut j, r#"{"id":1,"result":{}}"#);
    let line = send(&open[0]);
    assert!(
        line.contains("thread/resume")
            && line.contains(r#""model":"m","config":{"model_reasoning_effort":"high"}"#)
    );
    assert!(
        send(&decode(&mut j, r#"{"id":2,"result":{"thread":{"id":"t"}}}"#)[1])
            .contains(r#""model":"m","effort":"high""#)
    );
}

#[test]
fn acp_waits_for_the_model_before_using_its_thought_levels() -> serde_json::Result<()> {
    let mut j = job(Agent::Kimi);
    j.model = "m".into();
    j.effort = "high".into();
    let start = decode(
        &mut j,
        r#"{"id":2,"result":{"sessionId":"s","configOptions":[{"id":"pick","category":"model","options":[{"group":"g","options":[{"value":"m","name":"M"}]}]}]}}"#,
    );
    assert!(send(&start[1]).contains(r#""configId":"pick","value":"m""#));
    let Event::Models(list) = &start[2] else {
        panic!("Expected Models")
    };
    assert_eq!(list.names[0].name, "M");
    assert_eq!(&serde_json::from_str::<Models>(&encode(list))?, list);
    assert!(send(&decode(&mut j,r#"{"id":6,"result":{"configOptions":[{"id":"think","category":"thought_level","options":[{"value":"high"}]}]}}"#)[0]).contains(r#""configId":"think","value":"high""#));
    assert!(send(&decode(&mut j, r#"{"id":7,"result":{}}"#)[0]).contains("session/prompt"));
    Ok(())
}
