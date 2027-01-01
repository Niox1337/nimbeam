use super::test_helper::*;
use super::*;
#[test]
fn a_cue_is_consumed_on_disk_before_dispatch_and_cannot_run_twice() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.now_ms = 100000000;
    s.composer.show("Check");
    s.composer.add_files(["/a b".into()]);
    s.update(Msg::Cue(CueMsg::Open));
    assert_eq!(s.focus, Some(Focus::Menu("time")));
    s.update(Msg::Dismiss);
    assert!(!s.cue.open && s.stage.stops.is_empty());
    s.update(Msg::Cue(CueMsg::Open));
    s.update(Msg::Cue(CueMsg::Choose(CueChoice::Hour)));
    assert!(cue_work(&mut s, dir) && s.composer.files.is_empty() && s.stage.jobs.is_empty());
    allow_bypass(&mut s, true);
    s.settings.prefs.mode = Mode::Bypass;
    s.stage.threads = load(dir);
    run_cues(&mut s, dir, 0);
    assert_eq!(s.cue.due_ns, 3600000000000);
    assert!(s.stage.jobs.is_empty());
    let cue = s.stage.threads[0].cues[0].clone();
    s.update(Msg::Cue(CueMsg::Item {
        thread: 7,
        id: cue.id,
        action: CueAction::Send,
    }));
    assert!(cue_work(&mut s, &temp.0));
    assert_eq!(s.stage.threads[0].cues, [cue]);
    assert!(s.stage.jobs.is_empty() && !s.notice.is_empty());
    s.now_ms += 3600000;
    assert!(run_cues(&mut s, dir, 1));
    assert_eq!(s.stage.jobs.len(), 1);
    assert_eq!(s.stage.jobs[0].mode, Mode::Ask);
    assert!(s.stage.jobs[0].prompt.ends_with("Check\n/a b"));
    s.stage.jobs.clear();
    s.stage.threads = load(dir);
    run_cues(&mut s, dir, 2);
    s.stage.threads[0].read_entries(dir)?;
    assert_eq!(s.stage.threads[0].entries.len(), 2);
    assert!(s.stage.jobs.is_empty() && s.cue.due_ns == 0);
    Ok(())
}
#[test]
fn editing_a_cue_keeps_the_original_until_the_replacement_is_saved() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.now_ms = DAY_MS;
    s.installed.push(Agent::Claude);
    s.settings.agents.push(Agent::Claude);
    let cue = Cue {
        prompt: prompt("Original"),
        repeat: Repetition::Daily,
        skip: Some(Skip::default()),
        ..Default::default()
    };
    assert!(add_cue(&mut s, dir, 0, cue));
    s.update(Msg::Cue(CueMsg::Item {
        thread: 7,
        id: DAY_MS,
        action: CueAction::Take,
    }));
    assert!(cue_work(&mut s, dir));
    assert_eq!(load(dir)[0].cues[0].prompt.text, "Original");
    s.composer.insert(" edited");
    s.stage.restore(Thread::new(6, "Other", s.setup.clone()));
    s.update(Msg::Open(6));
    s.update(Msg::Open(7));
    s.update(Msg::Cue(CueMsg::Open));
    assert!(s.cue.repeat == Repetition::Daily && s.cue.skip);
    s.update(Msg::Cue(CueMsg::Choose(CueChoice::Hour)));
    let blocked = format!("{}/blocked", temp.0);
    fs::write(&blocked, "")?;
    assert!(cue_work(&mut s, &blocked));
    assert_eq!(s.stage.threads[0].cues[0].prompt.text, "Original");
    s.update(Msg::Cue(CueMsg::Open));
    s.update(Msg::Cue(CueMsg::Choose(CueChoice::Hour)));
    assert!(cue_work(&mut s, dir));
    let threads = load(dir);
    assert_eq!(threads[0].cues.len(), 1);
    assert!(threads[0].cues[0].repeat == Repetition::Daily && threads[0].cues[0].skip.is_some());
    assert_eq!(threads[0].cues[0].prompt.text, "Original edited");
    Ok(())
}
#[test]
fn a_repeated_cue_is_skipped_only_when_it_is_of_no_use() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    let setup = s.stage.threads[0].setup();
    s.stage.threads[0].cues.push(Cue {
        id: 7,
        prompt: Prompt {
            text: "Look".into(),
            ..Default::default()
        },
        setup,
        trigger: Trigger::Local(9 * HOUR_MS),
        repeat: Repetition::Daily,
        skip: Some(Skip::default()),
        ..Default::default()
    });
    let mut day = 100;
    let mut due = |s: &mut State, now: &str| {
        day += 1;
        s.now_ms = cue_instant(day * DAY_MS + 9 * HOUR_MS);
        run_cues(s, dir, 1);
        if let Some((_, check)) = s.cue.checks.values_mut().next() {
            *check = CueCheck::Known(FolderState {
                now: now.into(),
                ..Default::default()
            });
            run_cues(s, dir, 2);
        }
        let last = s.stage.threads[0].cues[0].skip.as_ref().unwrap().last;
        (take(&mut s.stage.jobs).len(), last)
    };
    assert_eq!(due(&mut s, "a"), (1, None));
    assert_eq!(due(&mut s, "a"), (0, Some(Skipped::Unchanged)));
    assert_eq!(due(&mut s, "b"), (1, None));
    assert_eq!(due(&mut s, ""), (1, None));
    assert_eq!(due(&mut s, "c"), (1, None));
    s.stage.threads[0].run = Some(RunMark::Turn(Phase::Idle));
    assert_eq!(due(&mut s, "c"), (1, None));
    s.stage.threads[0].run = None;
    assert_eq!(due(&mut s, "c"), (0, Some(Skipped::Unchanged)));
    s.stage.threads[0].failed_at = Some(0);
    assert_eq!(due(&mut s, "c"), (1, None));
    Ok(())
}
#[test]
fn a_due_cue_waits_for_the_connection_to_its_host() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    let host = nimbeam_core::ssh_target("me@far").unwrap();
    s.stage.threads[0].folder = nimbeam_core::remote_folder(&host, "/home/me");
    let setup = s.stage.threads[0].setup();
    s.stage.threads[0].cues.push(Cue {
        id: 7,
        setup,
        trigger: Trigger::Instant(9 * HOUR_MS),
        ..Default::default()
    });
    s.now_ms = 9 * HOUR_MS + 1;
    run_cues(&mut s, dir, 1);
    assert!(s.redialing.wanted == [host] && s.cue.due_ns > 0);
    assert!(s.stage.jobs.is_empty() && s.stage.threads[0].cues[0].trigger != Trigger::Waiting);
    s.now_ms += 600000;
    run_cues(&mut s, dir, 2);
    assert!(s.redialing.wanted.is_empty());
    assert_eq!(s.stage.threads[0].cues[0].trigger, Trigger::Missed(7));
    Ok(())
}
