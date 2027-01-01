use super::test_helper::*;
use super::*;
#[test]
fn a_fork_from_a_prompt_gets_only_the_earlier_conversation_and_no_session() {
    let mut s = sample();
    s.now_ms = 7;
    s.installed = vec![Agent::Claude];
    s.settings.agents = s.installed.clone();
    allow_bypass(&mut s, true);
    s.settings.set_project(Project {
        folder: s.setup.folder.clone(),
        mode: Some(Mode::Bypass),
        ..Default::default()
    });
    let t = &mut s.stage.threads[0];
    t.remember(Agent::Claude, "old", 0);
    t.push(EntryKind::Prompt, Agent::Claude, "one\ntwo");
    t.push(EntryKind::Reply, Agent::Claude, "later");
    s.update(Msg::Fork(7, Some(1)));
    assert!(s.current == Some(8) && s.stage.jobs.is_empty());
    assert_eq!(s.setup.mode, Mode::Bypass);
    assert_eq!(s.composer.text(), "one\ntwo");
    s.update(Msg::Send);
    let t = &s.stage.threads[1];
    assert_eq!(t.entries.len(), 3);
    assert_eq!(t.session(Agent::Claude, 0), "old");
    let job = &s.stage.jobs[0];
    assert_eq!(job.mode, Mode::Bypass);
    assert!(
        job.session.is_empty()
            && job.prompt.contains(TEXT)
            && !job.prompt.contains("later")
            && job.prompt.ends_with("one\ntwo")
    );
}
#[test]
fn a_rewind_archives_the_whole_conversation_or_removes_nothing() -> Result {
    let tmp = TempDir::new()?;
    let dir = tmp.timeline();
    let archive = format!("{}/archive", tmp.0);
    let mut s = sample();
    s.now_ms = 20;
    let t = &mut s.stage.threads[0];
    t.push(EntryKind::Prompt, Agent::Claude, "Change it");
    t.push(EntryKind::Reply, Agent::Claude, "Changed");
    t.remember(Agent::Claude, "old", 0);
    save(&dir, t)?;
    fs::write(&archive, "")?;
    s.update(Msg::Rewind(RewindMsg::Conversation(1)));
    rewind_work(&mut s, &dir);
    assert!(s.stage.threads[0].entries.len() == 3 && !s.notice.is_empty());
    assert!(s.composer.text().is_empty());
    fs::remove_file(&archive)?;
    s.update(Msg::Rewind(RewindMsg::Conversation(1)));
    rewind_work(&mut s, &dir);
    let full: Thread = serde_json::from_slice(&fs::read(format!("{archive}/20.json"))?)?;
    let kept: Thread = serde_json::from_slice(&fs::read(format!("{dir}/7.json"))?)?;
    assert!(full.entries.len() == 3 && full.session(Agent::Claude, 0) == "old");
    assert!(kept.entries.len() == 1 && kept.session(Agent::Claude, 0).is_empty());
    assert_eq!(s.stage.threads[0], kept);
    assert_eq!(s.composer.text(), "Change it");
    s.composer.clear();
    s.stage.threads[0].push(EntryKind::Prompt, Agent::Claude, "Again");
    s.stage.threads[0].entries[1].checkpoint = 5;
    for (error, left) in [("No", 3), ("", 2)] {
        s.now_ms += 1;
        s.update(Msg::Rewind(RewindMsg::Both(1)));
        rewind_work(&mut s, &dir);
        restored(&mut s, 9, error.into());
        rewind_work(&mut s, &dir);
        assert_eq!(s.stage.threads[0].entries.len(), left);
        s.git = GitState::default()
    }
    assert_eq!(s.stage.threads[0].entries[1].checkpoint, 9);
    Ok(())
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
