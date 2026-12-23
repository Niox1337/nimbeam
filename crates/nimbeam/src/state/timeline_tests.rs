use super::test_helper::*;
use super::*;
#[test]
fn search_puts_titles_before_replies_and_opens_the_selected_hit() -> Result {
    let mut s = sample();
    s.current = None;
    s.stage.restore(Thread::new(
        6,
        "Words",
        Setup {
            folder: "/notes".into(),
            ..Default::default()
        },
    ));
    s.update(Msg::Timeline(TimelineMsg::Search));
    assert_eq!(s.timeline.search.hits[0].id, 7);
    search(&mut s, "", "WORDS")?;
    assert_eq!(s.timeline.search.hits[0].id, 6);
    assert_eq!(s.timeline.search.hits[1].excerpt, TEXT);
    s.update(Msg::Search(SearchMsg::Select(1, true)));
    s.update(Msg::Search(SearchMsg::Visit));
    let msg = s.next().expect("result");
    s.update(msg);
    assert_eq!(s.current, Some(7));
    assert!(!s.timeline.search.open);
    Ok(())
}
#[test]
fn folded_folders_leave_pinned_and_unseen_threads_in_shortcut_order_while_held() {
    let mut s = sample();
    for id in 8..12 {
        s.stage.restore(Thread::new(id, "Thread", s.setup.clone()))
    }
    s.stage.threads[1].folder = "/notes".into();
    s.stage.threads[2].pinned = true;
    s.unread.insert(8, News::Finished);
    s.update(Msg::HoldTimeline(true));
    s.update(Msg::Timeline(TimelineMsg::Fold("/work".into())));
    s.stage.threads[2].pinned = false;
    let ids = |s: &State| {
        timeline(s)
            .0
            .iter()
            .map(|&i| s.stage.threads[i].id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&s), [8, 9, 10]);
    s.update(Msg::HoldTimeline(false));
    assert_eq!(ids(&s), [8, 10]);
}
#[test]
fn deletion_checks_again_for_a_run_after_confirmation_and_keeps_a_thread_on_file_failure() -> Result
{
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.update(Msg::Timeline(TimelineMsg::More(7)));
    s.update(Msg::Timeline(TimelineMsg::Delete));
    assert!(s.timeline.confirm && s.timeline.deleting.is_none());
    s.update(Msg::Timeline(TimelineMsg::Confirm));
    assert!(delete(&mut s, dir) && !s.notice.is_empty() && s.stage.find(7).is_some());
    save(dir, &s.stage.threads[0])?;
    s.settings.prefs.confirm_delete = false;
    s.update(Msg::Timeline(TimelineMsg::More(7)));
    s.update(Msg::Timeline(TimelineMsg::Delete));
    s.stage.live.push(seat(7));
    let file = format!("{dir}/7.json");
    assert!(delete(&mut s, dir) && fs::metadata(&file).is_ok());
    s.stage.live.clear();
    assert!(s.stage.delete(dir, 7) && fs::metadata(file).is_err());
    assert!(s.stage.find(7).is_none());
    Ok(())
}
