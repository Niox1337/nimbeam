use super::test_helper::*;
use super::*;
#[test]
fn settling_leaves_the_thread_searchable_and_a_cue_returns_it_to_the_timeline() -> Result {
    let mut s = sample();
    s.stage.live.push(seat(7));
    s.update(Msg::Inbox(InboxMsg::Settle(7)));
    assert_eq!(s.stage.threads[0].inbox.place, Place::Active);
    s.stage.live.clear();
    s.update(Msg::HoldTimeline(true));
    s.update(Msg::Inbox(InboxMsg::Settle(7)));
    assert!(timeline(&s).is_empty());
    s.stage.threads[0].worktree = Some(Worktree {
        origin: "/work".into(),
        path: "/copy".into(),
        base: "base".into(),
        branch: "nimbeam/fix".into(),
        inside: String::new(),
        repos: vec![],
    });
    search(&mut s, "", "NIMBEAM/FIX")?;
    assert_eq!(s.timeline.search.hits[0].id, 7);
    assert_eq!(
        s.stage
            .submit(s.current, prompt("Check"), s.setup.clone(), 8, true),
        s.current
    );
    assert_eq!(timeline(&s), [0]);
    Ok(())
}
#[test]
fn snooze_keeps_working_and_a_failure_wakes_the_thread_unread_across_a_restart() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.now_ms = 100000000;
    s.stage.live.push(seat(7));
    s.update(Msg::Timeline(TimelineMsg::More(7)));
    assert_eq!(s.focus, Some(Focus::Menu("pin")));
    s.update(Msg::Inbox(InboxMsg::Times));
    assert!(s.timeline.times);
    s.update(Msg::Inbox(InboxMsg::Snooze(Snooze::Hour)));
    assert!(inbox_work(&mut s, dir, 1) && s.stage.busy(7));
    keep_now(&mut s, dir);
    s.stage.threads = load(dir);
    assert!(wake_threads(&mut s, 1) && s.inbox.due_ns == 3600000000001 && timeline(&s).is_empty());
    assert!(
        !receive_news(&mut s, 0, News::Failed) && wake_threads(&mut s, 2) && s.inbox.due_ns == 0
    );
    s.update(Msg::Tick);
    assert_eq!(timeline(&s), [0]);
    assert_eq!(s.unread.get(&7), Some(&News::Failed));
    keep_now(&mut s, dir);
    assert_eq!(load(dir)[0].inbox.unread, Some(News::Failed));
    Ok(())
}
#[test]
fn archive_undo_restores_the_file_and_permanent_deletion_removes_only_its_draft() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.composer.show("Keep");
    save(dir, &s.stage.threads[0])?;
    s.update(Msg::Archive(7));
    keep_now(&mut s, dir);
    s.composer.show("Other");
    s.update(Msg::Inbox(InboxMsg::Undo));
    assert!(inbox_work(&mut s, dir, 0) && load(dir)[0].id == 7);
    assert_eq!(s.composer.drafts.saved[0].prompt.text, "Keep");
    s.timeline.deleting = Some(7);
    assert!(delete(&mut s, dir) && s.inbox.undo.is_none());
    let drafts = load_drafts(dir)?;
    assert_eq!(drafts.len(), 1);
    assert!(drafts[0].thread.is_none());
    assert_eq!(drafts[0].prompt.text, "Other");
    Ok(())
}
#[test]
fn a_new_conversation_preserves_unreadable_files_and_reports_them_at_startup() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    assert!(startup_notice(&load_with_report(dir).1, false, "").is_empty());
    let mut t = Thread::new(8, "Existing", Setup::default());
    t.push(EntryKind::Reply, Agent::Claude, TEXT);
    save(dir, &t)?;
    let bad = format!("{dir}/7.json");
    fs::write(&bad, "private text")?;
    let (threads, skipped) = load_with_report(dir);
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].id, 8);
    let notice = startup_notice(&skipped, true, "Config error.");
    for part in [
        "1 conversation (7.json)",
        "file was kept",
        "folder private",
        "Config error.",
    ] {
        assert!(notice.contains(part))
    }
    assert!(!notice.contains("private text"));
    let mut s = State {
        now_ms: 7,
        skipped,
        ..Default::default()
    };
    s.stage.threads = threads;
    s.setup.folder = "/work".into();
    s.stage.available.push(s.setup.lead());
    s.notice = notice;
    s.update(Msg::Front(true));
    assert!(!s.notice.is_empty());
    s.composer.show("New");
    send_prompt(&mut s);
    keep_now(&mut s, dir);
    assert_eq!(s.current, Some(9));
    assert_eq!(load(dir)[0].id, 9);
    assert_eq!(fs::read_to_string(&bad)?, "private text");
    fs::write(format!("{dir}/10.json"), [255])?;
    assert_eq!(
        startup_notice(&load_with_report(dir).1, false, ""),
        "Could not read 2 conversations. The files were kept."
    );
    assert_eq!(
        startup_notice(&load_with_report(&bad).1, false, ""),
        "Could not read the conversation folder."
    );
    Ok(())
}
#[test]
fn sidebar_spacers_preserve_every_visible_row_and_the_title_being_edited() {
    let mut s = sample();
    s.settings.appearance.density = "compact".into();
    s.settings.prefs.folded.push("/work/2".into());
    s.inbox.snoozed = true;
    s.inbox.settled = true;
    s.unread.insert(7, News::Finished);
    for id in 8..408 {
        s.setup.folder = format!("/work/{}", id % 5);
        let mut t = Thread::new(id, format!("Thread {id}"), s.setup.clone());
        t.pinned = id == 8;
        if id % 11 == 0 {
            t.inbox.place = Place::Snoozed(id)
        } else if id % 17 == 0 {
            t.inbox.place = Place::Settled(id)
        }
        s.stage.threads.push(t)
    }
    s.timeline.renaming = Some(8);
    s.timeline.field = "New name".into();
    let rows = timeline(&s);
    assert!(!rows.contains(&5));
    assert!(rows.contains(&1));
    s.update(Msg::Timeline(TimelineMsg::Save));
    assert_eq!(s.stage.threads[1].title, "New name");
    assert_eq!(s.focus, Some(Focus::Thread(8, false)));
}
