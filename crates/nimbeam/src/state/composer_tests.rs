use super::test_helper::*;
use super::*;
#[test]
fn pasted_lines_keep_the_text_around_the_caret() {
    let mut c = Composer::default();
    c.show("before after");
    c.selection = 7..7;
    c.insert("one\r\n  two\nthree ");
    assert_eq!(c.text(), "before one\n  two\nthree after");
}
#[test]
fn switching_and_restarting_keep_each_draft_with_its_own_files() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = State::default();
    s.composer.show("new\n");
    s.composer.add_files(["/one".into()]);
    s.update(Msg::Open(7));
    assert!(!s.composer.has_prompt());
    s.composer.show("old");
    keep_drafts(&mut s, dir, 1, false);
    assert!(!std::path::Path::new(&format!("{}/drafts.json", temp.0)).exists());
    keep_drafts(&mut s, dir, 1_000_000_001, false);
    s.composer.add_files(["/two".into()]);
    keep_drafts(&mut s, dir, 2, true);
    let mut next = State::default();
    read_drafts(&mut next, dir);
    next.update(Msg::New);
    assert_eq!(next.composer.text(), "new\n");
    assert_eq!(next.composer.files, ["/one"]);
    next.update(Msg::Open(7));
    assert_eq!(next.composer.text(), "old");
    assert_eq!(next.composer.files, ["/two"]);

    let mut s = sample();
    let loaded = s.stage.threads[0].clone();
    s.stage.threads[0].drop_entries();
    let mut opening = Opening::default();
    s.composer.show("first");
    s.composer.add_files(["/one".into()]);
    s.send(Msg::Send);
    opening.messages(&mut s, dir);
    s.composer.show("second");
    s.send(Msg::Send);
    opening.messages(&mut s, dir);
    s.composer.show("draft");
    assert!(s.stage.jobs.is_empty() && s.notice.is_empty() && !s.waiting());
    assert!(s.stage.threads[0].install_entries(loaded));
    opening.messages(&mut s, dir);
    assert!(s.stage.jobs[0].prompt.ends_with("first\n/one"));
    assert_eq!(s.stage.threads[0].queue[0].prompt.text, "second");
    assert_eq!(s.composer.text(), "draft");

    let mut s = sample();
    s.stage.threads[0].drop_entries();
    s.reading.refresh = true;
    s.composer.show("keep");
    s.send(Msg::Send);
    opening.messages(&mut s, dir);
    s.composer.show("later");
    s.send(Msg::Compose(Writing::Edited(5..5)));
    opening.messages(&mut s, dir);
    opening.fail(&mut s, dir);
    opening.messages(&mut s, dir);
    assert_eq!(s.composer.text(), "keep\nlater");
    assert!(!s.reading.refresh && !s.notice.is_empty());
    s.send(Msg::Open(7));
    opening.messages(&mut s, dir);
    assert!(s.notice.is_empty());
    Ok(())
}
#[test]
fn file_completion_keeps_focus_and_only_command_return_sends_when_requested() {
    let mut s = sample();
    s.settings.prefs.send_with_cmd = true;
    s.composer.mentions.files = vec!["src/a".into(), "src/a b".into()];
    s.composer.mentions.folder = "/work".into();
    s.composer.insert("@");
    s.composer.insert("a");
    press(&mut s, "down");
    press(&mut s, "tab");
    assert_eq!(s.composer.text(), "@\"src/a b\" ");
    assert_eq!(s.focus, Some(Focus::Composer));
    press(&mut s, "enter");
    assert!(s.stage.jobs.is_empty());
    assert_eq!(s.composer.text(), "@\"src/a b\" \n");
    press(&mut s, "mod+enter");
    assert_eq!(s.stage.jobs.len(), 1);
    assert!(s.stage.jobs[0].prompt.ends_with("@\"src/a b\""));
    press(&mut s, "up");
    assert_eq!(s.composer.text(), "@\"src/a b\"");
    press(&mut s, "down");
    assert!(s.composer.text().is_empty());

    let loaded = s.stage.threads[0].clone();
    s.stage.threads[0].drop_entries();
    let mut opening = Opening::default();
    s.send(Msg::Compose(Writing::History(true)));
    opening.messages(&mut s, "");
    assert!(s.composer.field.is_empty() && s.notice.is_empty());
    assert!(s.stage.threads[0].install_entries(loaded));
    opening.messages(&mut s, "");
    assert_eq!(s.composer.text(), "@\"src/a b\"");
}
#[test]
fn tab_takes_the_suggested_prompt_and_sends_nothing() {
    let mut s = sample();
    s.update(Msg::Open(7));
    let i = s.at().expect("thread");
    s.stage.threads[i].push(EntryKind::Prompt, Agent::Claude, "Fix it");
    s.stage.threads[i].push(EntryKind::Reply, Agent::Claude, "Done. Test it?");
    let entries = s.stage.threads[i].entries.len();
    let text = "Yes, run the tests".into();
    let suggestion = nimbeam_core::Suggestion { text, entries };
    s.stage.suggestions.insert(7, suggestion);
    assert_eq!(crate::prompt_hint(&s), "Yes, run the tests");
    press(&mut s, "tab");
    assert_eq!(s.composer.text(), "Yes, run the tests");
    assert!(s.stage.jobs.is_empty() && s.suggestion().is_none());
}
