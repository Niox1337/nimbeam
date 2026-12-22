use crate::*;

#[test]
fn a_score_is_read_and_cued_in_order() {
    let reply = "Two steps.\n\n```score\n[{\"title\":\"A\",\"agent\":\"claude\",\"prompt\":\"do a\",\"after\":[]},{\"title\":\"B\",\"agent\":\"codex\",\"prompt\":\"do b\",\"after\":[0]}]\n```";
    let mut draft = read_score(reply).expect("valid score");
    assert_eq!(draft.note, "Two steps.");
    assert_eq!(cued(&draft.parts), [0]);
    draft.parts[0].status = PartStatus::Done;
    draft.parts[0].result = "a is done".into();
    assert_eq!(cued(&draft.parts), [1]);
    assert!(part_prompt(&draft.parts, 1).contains("a is done"));
}

#[test]
fn a_score_that_waits_on_a_later_part_is_refused() {
    assert!(
        read_score("```score\n[{\"agent\":\"claude\",\"prompt\":\"x\",\"after\":[0]}]\n```")
            .is_none()
    );
}
