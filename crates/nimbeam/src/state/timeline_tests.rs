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
fn forks_follow_their_origin_even_when_a_grandchild_has_news() {
    let mut s = sample();
    for (id, origin) in [(8, 7), (9, 7), (10, 8), (11, 99), (12, 13), (13, 12)] {
        let mut t = Thread::new(id, "Thread", s.setup.clone());
        t.origin = Some(origin);
        s.stage.restore(t);
    }
    let rows = |s: &State| {
        thread_order(s)
            .0
            .into_iter()
            .filter(|r| r.shown)
            .map(|r| (s.stage.threads[r.i].id, r.depth))
            .collect::<Vec<_>>()
    };
    s.unread.insert(10, News::Unread);
    let expected = [(7, 0), (9, 1), (8, 1), (10, 2), (13, 0), (12, 1), (11, 0)];
    assert_eq!(rows(&s), expected);
    s.update(Msg::HoldTimeline(true));
    s.unread.clear();
    assert_eq!(rows(&s), expected);
    s.update(Msg::Timeline(TimelineMsg::FoldThread(8)));
    assert_eq!(rows(&s)[3], (13, 0));
    s.update(Msg::Open(10));
    assert_eq!(rows(&s), expected);
    s.update(Msg::HoldTimeline(false));
    let i = s.stage.find(8).unwrap();
    s.stage.threads[i].inbox.place = Place::Settled(1);
    assert_eq!(&rows(&s)[3..], &[(7, 0), (10, 1), (9, 1)]);
    s.stage.archive(8);
    assert_eq!(&rows(&s)[3..], &[(10, 0), (7, 0), (9, 1)]);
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
            .iter()
            .map(|&i| s.stage.threads[i].id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&s), [9, 8, 10]);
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

#[test]
fn other_threads_that_wait_come_first_until_the_pointer_has_left() {
    let mut s = sample();
    for id in 8..10 {
        s.stage.restore(Thread::new(id, "Thread", s.setup.clone()))
    }
    let i = s.stage.find(8).unwrap();
    s.stage.threads[i].inbox.asks = true;
    let first = |s: &State| {
        let (rows, heads) = thread_order(s);
        (s.stage.threads[rows[0].i].id, heads.waiting)
    };
    assert_eq!(first(&s), (8, 1));
    assert_eq!(news_for(&s, 8), Some(News::Asks));
    s.update(Msg::HoldTimeline(true));
    s.update(Msg::Open(8));
    assert_eq!(first(&s), (8, 1));
    s.update(Msg::HoldTimeline(false));
    assert_eq!(first(&s).1, 0);
    s.update(Msg::Open(9));
    assert_eq!(first(&s), (8, 1));
    s.update(Msg::Timeline(TimelineMsg::Question));
    assert_eq!(s.current, Some(8));
    s.update(Msg::Inbox(InboxMsg::Settle(8)));
    assert!(s.waiting_threads().is_empty());
}
