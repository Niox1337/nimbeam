use super::test_helper::*;
use super::*;
#[test]
fn search_ranks_prefixes_before_words_and_substrings_newest_first_on_ties() -> Result {
    let mut s = sample();
    for (id, title) in [(8, "Reset"), (6, "Reset settings")] {
        s.stage.restore(Thread::new(id, title, s.setup.clone()))
    }
    search(&mut s, "", "SET")?;
    assert_eq!(s.timeline.search.hits[0].title, "Settings");
    for (id, title) in [(3, "Set colours"), (4, "Set font")] {
        s.stage.restore(Thread::new(id, title, s.setup.clone()))
    }
    search(&mut s, "", "SET")?;
    assert_eq!(
        s.timeline
            .search
            .hits
            .iter()
            .take(4)
            .map(|h| h.id)
            .collect::<Vec<_>>(),
        [4, 3, 6, 8]
    );
    let mut t = Thread::new(9, "Narwhal", s.setup.clone());
    t.push(EntryKind::Reply, Agent::Claude, "Draw a blue narwhal");
    let output = |path: &str| nimbeam_core::Output {
        path: path.into(),
        ..Default::default()
    };
    t.entries[0].outputs.push(output("blue narwhal.png"));
    t.push(EntryKind::Reply, Agent::Claude, "Saved");
    t.entries[1].outputs = vec![output("图/blue narwhal.png"), output("blue narwhal.png")];
    for i in 1..=4 {
        t.entries[1]
            .outputs
            .push(output(&format!("{i}/dark blue.png")));
    }
    s.stage.restore(t);
    search(&mut s, "", "narwhal")?;
    let hits = &s.timeline.search.hits;
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[0].title, "Narwhal");
    assert_eq!(hits[1].excerpt, "图/blue narwhal.png");
    assert_eq!(hits[2].excerpt, "blue narwhal.png");
    for h in &hits[1..] {
        assert!(h.file && h.entry == 1);
        assert_eq!(&h.excerpt[h.found.start..h.found.end], "narwhal");
    }
    search(&mut s, "", "blue")?;
    let hits = &s.timeline.search.hits;
    assert_eq!(hits.len(), 6);
    assert!(hits[0].file && hits[1].file);
    assert_eq!(hits[2].excerpt, "Draw a blue narwhal");
    assert!(
        hits[3..]
            .iter()
            .all(|h| h.file && h.excerpt.ends_with("dark blue.png"))
    );
    Ok(())
}
#[test]
fn a_search_hit_reopens_the_whole_history_for_the_next_agent_and_a_queued_turn() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.installed.push(Agent::Claude);
    s.settings.agents.push(Agent::Claude);
    let t = &mut s.stage.threads[0];
    t.push(EntryKind::Prompt, Agent::Claude, "Check the parser");
    t.push(
        EntryKind::Reply,
        Agent::Claude,
        format!("{} narwhal", "x".repeat(140000)),
    );
    s.stage.saves.push(7);
    s.update(Msg::New);
    keep_now(&mut s, dir);
    assert!(s.stage.threads[0].away.is_some() && s.stage.threads[0].entries.is_empty());
    search(&mut s, dir, "narwhal")?;
    assert_eq!(s.timeline.search.hits.len(), 1);
    assert_eq!(s.timeline.search.hits[0].entry, 2);
    assert!(s.stage.threads[0].entries.is_empty());
    let msg = visit(&s.timeline.search.hits[0]);
    assert!(prepare_message(&mut s, dir, &msg));
    s.update(msg);
    assert_eq!(s.current, Some(7));
    assert_eq!(s.timeline.search.locate, Some(2));
    s.composer.show("Continue");
    s.update(Msg::Send);
    assert!(s.stage.jobs[0].prompt.contains("Check the parser"));
    s.composer.show("Next");
    s.update(Msg::Send);
    s.update(Msg::New);
    keep_now(&mut s, dir);
    let job = s.stage.jobs.pop().expect("first job");
    s.stage.ended(job.seat, Outcome::Done);
    assert_eq!(s.stage.jobs.len(), 1);
    assert!(s.stage.jobs[0].prompt.ends_with("Next"));
    keep_now(&mut s, dir);
    let job = s.stage.jobs.pop().expect("queued job");
    s.stage.ended(job.seat, Outcome::Done);
    let blocked = format!("{}/blocked", temp.0);
    fs::write(&blocked, "file")?;
    keep_now(&mut s, &blocked);
    assert!(s.unsaved.contains(&7));
    assert_eq!(s.stage.threads[0].entries[4].text, "Next");
    s.stage.saves.push(7);
    keep_now(&mut s, dir);
    assert!(s.stage.threads[0].away.is_some());
    assert!(prepare_message(&mut s, dir, &Msg::Open(7)));
    let entries = &s.stage.threads[0].entries;
    assert_eq!(entries.len(), 6);
    assert_eq!(entries[5].kind, EntryKind::Fault);
    assert_eq!(entries[0].text, TEXT);
    assert!(entries[2].text.ends_with("narwhal"));
    assert_eq!(entries[3].text, "Continue");
    assert_eq!(entries[4].text, "Next");
    keep_now(&mut s, dir);
    let file = format!("{dir}/7.json");
    fs::write(&file, "{")?;
    assert!(!prepare_message(&mut s, dir, &Msg::Open(7)) && !s.notice.is_empty());
    assert!(
        s.stage
            .request(Some(7), "Stop", &s.setup, 9, false)
            .is_none()
    );
    assert_eq!(fs::read_to_string(file)?, "{");
    Ok(())
}
