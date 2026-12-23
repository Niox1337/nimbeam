use super::test_helper::*;
use super::*;
#[test]
fn next_question_cycles_by_arrival_and_return_never_answers_the_focused_card() {
    let mut s = sample();
    for id in 8..11 {
        s.stage.restore(Thread::new(id, "Thread", s.setup.clone()))
    }
    for id in [9, 8, 9, 10] {
        let mut ask = Ask {
            id: "a".into(),
            tool: "Bash".into(),
            detail: "ls".into(),
            input: "{}".into(),
            ..Default::default()
        };
        if id == 8 {
            let mut item = Enquiry::default();
            item.id = "b".into();
            item.text = "Where?".into();
            ask.questions.push(item)
        }
        s.stage.questions.push(Question {
            seat: seat(id),
            ask,
            ..Default::default()
        })
    }
    s.update(Msg::Timeline(TimelineMsg::Search));
    s.update(Msg::Search(SearchMsg::Query("Next question".into())));
    s.update(Msg::Search(SearchMsg::Visit));
    let msg = s.next().expect("action");
    s.update(msg);
    for (k, id) in [9, 8, 10, 9].into_iter().enumerate() {
        if k > 0 {
            s.update(Msg::Timeline(TimelineMsg::Question))
        }
        assert_eq!(s.current, Some(id));
        let q = &s.stage.questions[s.stage.question(id).expect("question")];
        assert_eq!(s.focus, Some(Focus::Question(question_key(q))));
        assert!(s.stage.deliveries.is_empty() && s.stage.questions.len() == 4)
    }
    s.stage.questions.retain(|q| q.seat.thread == 9);
    s.update(Msg::Timeline(TimelineMsg::Question));
    assert!(s.current == Some(9) && !s.notice.is_empty());
}
#[test]
fn filter_buttons_and_typed_status_follow_a_thread_through_a_question_and_failure() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.stage.live.push(seat(7));
    s.update(Msg::Timeline(TimelineMsg::Search));
    s.update(Msg::Search(SearchMsg::Toggle(Filter::Running)));
    assert_eq!(s.timeline.search.field.trim(), "is:running");
    assert_eq!(s.timeline.search.hits.len(), 1);
    s.update(Msg::Search(SearchMsg::Toggle(Filter::Running)));
    search(&mut s, dir, "is:waiting words")?;
    assert!(s.timeline.search.hits.is_empty());
    s.stage.questions.push(Question {
        seat: seat(7),
        ..Default::default()
    });
    assert!(search_status(&mut s));
    search(&mut s, dir, "is:waiting words")?;
    assert_eq!(s.timeline.search.hits.len(), 1);
    assert_eq!(s.timeline.search.shown, [Filter::Waiting]);
    s.stage.threads[0].push(EntryKind::Fault, Agent::Claude, "Failed");
    s.stage.threads[0].failed_at = Some(1);
    s.stage.ended(seat(7), Outcome::Failed);
    assert!(search_status(&mut s));
    assert!(s.timeline.search.hits.is_empty());
    assert_eq!(s.timeline.search.shown, [Filter::Failed]);
    search(&mut s, dir, "is:failed")?;
    assert_eq!(s.timeline.search.hits.len(), 1);
    assert_eq!(s.timeline.search.hits[0].id, 7);
    Ok(())
}
#[test]
fn reading_survives_new_entries_and_reflow_until_a_prompt_jump_replaces_it() -> Result {
    let mut s = sample();
    for _ in 0..180 {
        let t = &mut s.stage.threads[0];
        t.push(EntryKind::Prompt, Agent::Claude, "Same prompt");
        t.push(
            EntryKind::Reply,
            Agent::Claude,
            "a long line of reply text ".repeat(8),
        )
    }
    s.stage.restore(Thread::new(6, "Other", s.setup.clone()));
    s.reading.above = true;
    track_passage(&mut s, Passage { row: 206, top: -9. }, 2069., 4000.);
    assert_eq!(s.timeline.places[&7].row, 206);
    s.update(Msg::Open(6));
    s.stage.threads[0].push(EntryKind::Prompt, Agent::Claude, "Newest");
    s.update(Msg::Open(7));
    assert_eq!(s.timeline.restore.map(|p| p.row), Some(206));
    for k in 0..2 {
        s.update(Msg::Timeline(TimelineMsg::Prompts));
        search(&mut s, "", "")?;
        assert_eq!(s.timeline.search.hits[0].title, "Newest");
        search(&mut s, "", "same")?;
        assert_eq!(s.timeline.search.hits.len(), 180);
        assert_eq!(s.timeline.search.hits[0].id, 359);
        if k == 0 {
            s.update(Msg::Dismiss)
        }
    }
    s.update(visit(&s.timeline.search.hits[0]));
    Ok(())
}
#[test]
fn find_and_a_jump_keep_their_place_while_reserved_rows_get_their_real_height() {
    let mut s = sample();
    for k in 0..200 {
        let t = &mut s.stage.threads[0];
        t.push(
            EntryKind::Prompt,
            Agent::Claude,
            format!("Question {k} end"),
        );
        t.push(
            EntryKind::Reply,
            Agent::Claude,
            "a long line of reply text ".repeat(20),
        )
    }
    s.to_end = false;
    s.reading.above = true;
    track_passage(&mut s, Passage { row: 141, top: 0. }, 14100., 40000.);
    s.update(Msg::Read(Read::Find));
    s.update(Msg::Read(Read::Close));
    assert_eq!(s.timeline.places[&7].row, 141);
    let entry = s.stage.threads[0].entries.len() - 316;
    let text = s.stage.threads[0].entries[entry].text.clone();
    s.update(Msg::Timeline(TimelineMsg::Prompts));
    s.update(Msg::Search(SearchMsg::Find(7, entry, text.clone())));
    assert_eq!(s.timeline.search.locate, Some(entry));
}
