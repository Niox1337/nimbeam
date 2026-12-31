use super::test_helper::*;
use super::*;
#[test]
fn slash_completion_skips_terminal_commands_and_inserts_without_sending() -> Result {
    let mut s = sample();
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    fs::create_dir_all(dir)?;
    s.stage.command_lists.push(CommandList {
        agent: Agent::Claude,
        folder: "/work".into(),
        items: vec![
            Slash {
                name: "review".into(),
                description: "Read changes".into(),
                hint: "[path]".into(),
            },
            Slash {
                name: "test".into(),
                ..Default::default()
            },
        ],
    });
    keep_now(&mut s, dir);
    s.stage.commands = load_commands(dir);
    s.composer.show("existing draft");
    s.composer.selection = 0..0;
    s.composer.insert("/");
    s.match_commands();
    assert_eq!(s.composer.mentions.count(), 3);
    assert_eq!(s.composer.mentions.commands[0].description, "Read changes");
    assert_eq!(s.composer.mentions.commands[0].hint, "[path]");
    press(&mut s, "escape");
    assert!(!s.mentioning() && s.stage.stops.is_empty());
    s.composer.insert("e");
    s.match_commands();
    press(&mut s, "down");
    press(&mut s, "enter");
    assert_eq!(s.composer.text(), "/test existing draft");
    assert!(!s.mentioning() && s.stage.jobs.is_empty());
    Ok(())
}
#[test]
fn search_places_actions_between_titles_and_replies_and_pins_the_open_thread() -> Result {
    let mut s = sample();
    s.stage.threads[0].push(EntryKind::Reply, Agent::Claude, "Pin this");
    s.stage.restore(Thread::new(6, "Pin", s.setup.clone()));
    search(&mut s, "", "pin")?;
    assert_eq!(s.timeline.search.hits[0].id, 6);
    assert_eq!(s.timeline.search.hits[2].id, 7);
    s.update(Msg::Search(SearchMsg::Select(1, true)));
    s.update(Msg::Search(SearchMsg::Visit));
    let msg = s.next().expect("command");
    s.update(msg);
    assert!(!s.timeline.search.open && s.stage.threads[0].pinned && !s.stage.threads[1].pinned);
    Ok(())
}
