use crate::*;

#[test]
fn only_a_successful_run_releases_the_next_stored_request() -> serde_json::Result<()> {
    let mut g = Stage::default();
    g.available.push(Member::default());
    let setup = Setup {
        folder: "/work".into(),
        ..Default::default()
    };
    let id = g.request(None, "first", &setup, 7, false);
    let seat = g.jobs[0].seat;
    for text in ["second", "third"] {
        assert_eq!(
            g.submit(
                id,
                Prompt {
                    text: text.into(),
                    files: vec!["/a b".into()]
                },
                setup.clone(),
                8,
                false
            ),
            id
        );
    }
    g.threads[0] = serde_json::from_slice(&serde_json::to_vec(&g.threads[0])?)?;
    g.jobs.clear();
    g.ended(seat, Outcome::Done);
    assert!(g.jobs.len() == 1 && g.jobs[0].prompt.ends_with("second\n/a b"));
    g.jobs.clear();
    g.ended(seat, Outcome::Stopped);
    assert!(g.jobs.is_empty() && g.threads[0].queue.len() == 1);
    assert_eq!(g.request(id, "retry", &setup, 10, false), id);
    g.jobs.clear();
    g.ended(seat, Outcome::Failed);
    assert!(g.jobs.is_empty() && g.send_next(0) && g.jobs[0].prompt.ends_with("third\n/a b"));
    Ok(())
}
