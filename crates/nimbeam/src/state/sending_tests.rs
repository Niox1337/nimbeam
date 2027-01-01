use super::host::files_copied;
use super::test_helper::*;
use super::*;
#[test]
fn moving_queued_prompts_during_a_turn_preserves_tickets_and_delivery_order() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.stage.live.push(seat(7));
    for text in ["one", "two", "three", "four"] {
        assert_eq!(
            s.stage
                .submit(s.current, prompt(text), s.setup.clone(), 8, false),
            s.current
        )
    }
    s.stage.saves.clear();
    let drag = |kind, y| {
        Msg::Prompt(PromptMsg::Drag(
            7,
            8,
            DragEvent {
                kind,
                rect: Rect::new(0., 0., 100., 26.),
                x: 10.,
                y,
                dx: 0.,
                dy: y - 5.,
            },
        ))
    };
    s.update(drag(DragKind::Start, 5.));
    s.update(drag(DragKind::Move, 53.));
    s.update(Msg::Prompt(PromptMsg::CancelDrag));
    s.update(drag(DragKind::End, 53.));
    assert!(s.stage.stops.is_empty() && s.stage.saves.is_empty());
    s.update(drag(DragKind::Start, 5.));
    s.update(drag(DragKind::Move, 53.));
    let mut offset = 0.;
    for now in [1, 40000001] {
        offset = scroll_queue(&mut s, Rect::new(0., 0., 100., 52.), offset, true, now)
    }
    s.update(drag(DragKind::End, 53.));
    assert!(s.sending.drag.is_none() && s.sending.revision.is_none());
    assert_eq!(s.stage.saves, [7]);
    assert_eq!(s.stage.threads[0].queue[3].id, 8);
    s.update(Msg::Prompt(PromptMsg::Move(7, 8, Some(11))));
    assert_eq!(s.stage.threads[0].queue[2].id, 8);
    s.update(Msg::Prompt(PromptMsg::Move(7, 8, None)));
    keep_now(&mut s, dir);
    s.stage.threads = load(dir);
    assert_eq!(
        s.stage
            .submit(s.current, prompt("five"), s.setup.clone(), 8, false),
        s.current
    );
    assert_eq!(s.stage.threads[0].queue[4].id, 12);
    assert!(s.stage.take_prompt(0, 12).is_some());
    assert_eq!(
        s.stage
            .submit(s.current, prompt("last"), s.setup.clone(), 8, false),
        s.current
    );
    s.stage.saves.clear();
    assert!(!s.stage.move_prompt(7, 12, Some(8)) && !s.stage.move_prompt(7, 8, Some(12)));
    s.stage.prompts.editing.insert(7, 10);
    assert!(!s.stage.move_prompt(7, 10, None));
    s.stage.prompts.editing.remove(&7);
    assert!(s.stage.saves.is_empty());
    s.stage.ended(seat(7), Outcome::Done);
    for text in ["two", "three", "four", "one", "last"] {
        let job = s.stage.jobs.pop().expect("next prompt");
        assert!(job.prompt.ends_with(text));
        s.stage.ended(job.seat, Outcome::Done)
    }
    assert!(s.stage.jobs.is_empty() && s.stage.threads[0].queue.is_empty());
    Ok(())
}
#[test]
fn editing_the_queue_preserves_its_setup_and_the_draft() {
    let mut s = sample();
    s.installed = vec![Agent::Claude];
    s.settings.agents = s.installed.clone();
    assert_eq!(
        s.stage.request(s.current, "first", &s.setup, 1, false),
        s.current
    );
    let setup = Setup {
        folder: "/work".into(),
        mode: Mode::ReadOnly,
        model: "small".into(),
        ..Default::default()
    };
    for n in 2..4 {
        assert_eq!(
            s.stage.submit(
                s.current,
                prompt(&format!("item {n}")),
                setup.clone(),
                n,
                false
            ),
            s.current
        )
    }
    s.composer.show("first");
    s.composer.add_files(["/draft".into()]);
    s.update(Msg::Compose(Writing::Take(2)));
    assert_eq!(s.composer.text(), "item 2");
    assert!(s.composer.files.is_empty());
    s.update(Msg::Prompt(PromptMsg::Cancel));
    assert_eq!(s.composer.text(), "first");
    assert!(s.stage.stops.is_empty());
    s.update(Msg::Compose(Writing::Take(2)));
    s.composer.show("changed");
    let job = s.stage.jobs.pop().expect("running job");
    s.stage.ended(job.seat, Outcome::Done);
    s.history.restoring = "/work".into();
    s.update(Msg::Prompt(PromptMsg::Cancel));
    assert!(s.stage.jobs.is_empty() && s.sending.revision.is_some());
    s.history.restoring.clear();
    s.update(Msg::Send);
    let job = &s.stage.jobs[0];
    assert!(job.prompt.ends_with("changed"));
    assert_eq!(job.model, "small");
    assert_eq!(s.stage.threads[0].queue[0].prompt.text, "item 3");
    s.update(Msg::New);
    s.update(Msg::Open(7));
    assert_eq!(s.composer.text(), "first");
    assert_eq!(s.composer.files, ["/draft"]);
}
#[test]
fn background_send_keeps_the_folder_and_the_next_draft_in_the_timeline() {
    let mut s = State {
        now_ms: 5,
        installed: vec![Agent::Codex, Agent::Claude],
        ..Default::default()
    };
    s.settings.agents = s.installed.clone();
    let start = |folder: &str| Msg::Timeline(TimelineMsg::Start(folder.into()));
    s.update(start("/a"));
    s.setup.conductor = Agent::Codex;
    s.update(Msg::Mode(ModeMsg::Choose(Mode::ReadOnly)));
    s.git.own = true;
    s.composer.insert("one");
    s.update(start("/b"));
    assert!(s.has_draft("/a") && s.composer.text().is_empty() && !s.git.own);
    s.composer.insert("two");
    press(&mut s, "mod+alt+enter");
    assert!(s.current.is_none() && s.setup.folder == "/b" && s.composer.text().is_empty());
    s.update(start("/a"));
    assert!(s.git.own && s.setup.conductor == Agent::Codex && s.setup.mode == Mode::ReadOnly);
    s.update(Msg::Prompt(PromptMsg::Background));
    git_finished(&mut s, GitReply::Failed("Failed".into()));
    assert_eq!(s.composer.text(), "one");
    assert_eq!(s.stage.jobs.len(), 1);
    s.git.own = false;
    s.update(Msg::Send);
    s.unread.insert(5, News::Finished);
    s.composer.insert("next");
    s.update(Msg::Prompt(PromptMsg::Background));
    assert_eq!(s.current, Some(5));
    assert_eq!(s.stage.threads[0].queue[0].prompt.text, "next");
}
#[test]
fn a_running_thread_is_saved_every_half_minute() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let second = 1_000_000_000;
    let mut s = sample();
    save(dir, &s.stage.threads[0])?;
    s.stage.heard_ns.insert(7, second);
    keep_running(&mut s, dir, second);
    s.stage
        .hear(seat(7), Event::Delta("Half a sentence".into()));
    s.stage.heard_ns.insert(7, 2 * second);
    keep_running(&mut s, dir, 30 * second);
    assert_eq!(load(dir)[0].entry_count(), 1);
    assert!(
        s.due_ms(30 * second)
            .is_some_and(|at| at <= s.now_ms + 1000)
    );
    keep_running(&mut s, dir, 31 * second);
    finish_saves(dir, None);
    let saved = &mut load(dir)[0];
    saved.read_entries(dir)?;
    assert_eq!(saved.entries[1].text, "Half a sentence");
    assert!(!saved.entries[1].open);
    // Nothing is written while the agent is silent.
    fs::remove_file(format!("{dir}/7.json"))?;
    keep_running(&mut s, dir, 90 * second);
    finish_saves(dir, None);
    assert!(load(dir).is_empty());
    Ok(())
}
#[test]
fn a_failed_save_is_tried_again() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let blocked = &format!("{}/blocked", temp.0);
    fs::write(blocked, "file")?;
    let mut s = sample();
    s.stage.saves.push(7);
    keep_now(&mut s, blocked);
    keep_running(&mut s, blocked, 1);
    assert!(!save_all(&mut s, blocked) && s.due_ms(1).is_some());
    keep_running(&mut s, dir, KEEP_NS);
    assert!(load(dir).is_empty());
    keep_running(&mut s, dir, KEEP_NS + 1);
    keep_now(&mut s, dir);
    assert_eq!(load(dir)[0].id, 7);
    assert!(s.unsaved.is_empty());
    Ok(())
}
#[test]
fn a_prompt_whose_files_were_copied_goes_out_as_it_was_sent() {
    let mut s = sample();
    let copying = || Copying {
        store: None,
        folder: "/work".into(),
        thread: Some(7),
        background: false,
        prompt: Prompt {
            text: "one".into(),
            files: vec!["/a".into()],
            from: None,
        },
    };
    s.composer.show("two");
    s.composer.files = vec!["/a".into(), "/b".into()];
    files_copied(&mut s, copying(), Err("a".into()));
    assert!(s.stage.jobs.is_empty() && s.composer.text() == "one\ntwo");
    s.composer.show("one two");
    let copied = vec![("/a".to_owned(), "/host/a".to_owned())];
    files_copied(&mut s, copying(), Ok(copied));
    assert!(s.stage.jobs[0].prompt.ends_with("one\n/host/a"));
    assert_eq!(s.composer.text(), "two");
    assert_eq!(s.composer.files, ["/b"]);
}
