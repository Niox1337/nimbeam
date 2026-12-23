use super::test_helper::*;
use super::*;
#[test]
fn an_edited_prompt_gets_only_the_earlier_conversation_and_no_session() {
    let mut s = sample();
    s.now_ms = 7;
    let t = &mut s.stage.threads[0];
    t.remember(Agent::Claude, "old", 0);
    t.push(EntryKind::Prompt, Agent::Claude, "one\ntwo");
    t.push(EntryKind::Reply, Agent::Claude, "later");
    s.update(Msg::Read(Read::Edit(1)));
    assert_eq!(s.composer.text(), "one\ntwo");
    s.update(Msg::Send);
    assert_eq!(s.current, Some(8));
    assert_eq!(s.stage.threads.len(), 2);
    let t = &s.stage.threads[1];
    assert_eq!(t.entries.len(), 3);
    assert_eq!(t.session(Agent::Claude, 0), "old");
    let job = &s.stage.jobs[0];
    assert!(
        job.session.is_empty()
            && job.prompt.contains(TEXT)
            && !job.prompt.contains("later")
            && job.prompt.ends_with("one\ntwo")
    );
}
#[test]
fn links_stay_inside_the_folder_through_parent_components_and_symlinks() -> Result {
    let tmp = TempDir::new()?;
    let dir = format!("{}/work", tmp.0);
    let outside = format!("{}/outside", tmp.0);
    fs::create_dir(&dir)?;
    fs::write(format!("{dir}/a"), "a")?;
    fs::write(&outside, "b")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, format!("{dir}/alias"))?;
    assert_eq!(
        local_file(&dir, "a:12"),
        Some(fs::canonicalize(format!("{dir}/a"))?.display().to_string())
    );
    for path in [
        "../outside",
        "alias",
        &outside,
        "file:///work/a",
        "missing",
        "a:",
        "a:bad",
    ] {
        assert!(local_file(&dir, path).is_none() && !web(path))
    }
    assert!(web("https://example.org") && !web("javascript:alert(1)"));
    Ok(())
}
