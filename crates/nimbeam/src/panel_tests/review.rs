use super::*;
use nimbeam_core::{GitReply, GitWork, Report, Seat, Setup, Worktree, read_diff};
#[test]
fn the_first_prompt_waits_for_its_copy_and_survives_a_failed_attempt() {
    let mut s = State {
        now_ms: 1,
        ..Default::default()
    };
    s.setup.folder = "/repo".into();
    s.stage.available.push(s.setup.lead());
    s.composer.show("Fix spacing");
    s.git.own = true;
    assert!(git_intercepts(&mut s, &Msg::Send) && s.stage.jobs.is_empty());
    s.git.pending = None;
    git_finished(&mut s, GitReply::Failed("branch exists".into()));
    assert!(
        s.composer.text() == "Fix spacing"
            && s.stage.jobs.is_empty()
            && s.notice == "branch exists"
    );
    assert!(git_intercepts(&mut s, &Msg::Send));
    let copy = Worktree {
        origin: "/repo".into(),
        path: "/copies/repo-fix-spacing".into(),
        branch: "nimbeam/fix-spacing".into(),
        base: "refs/heads/main".into(),
        inside: String::new(),
        repos: vec![],
    };
    git_finished(&mut s, GitReply::Created(copy.clone()));
    assert!(
        s.stage.jobs.len() == 1
            && s.stage.jobs[0].folder == copy.path
            && s.composer.text().is_empty()
    );
}
fn report(diff: &str) -> Report {
    Report {
        changes: read_diff(diff.as_bytes(), false),
        ..Default::default()
    }
}
#[test]
fn a_line_comment_survives_a_fresh_diff_and_joins_the_draft_without_sending() {
    let mut s = sample();
    s.composer.show("Draft");
    let diff = "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -7 +8 @@\n-old\n+new\n";
    s.review = Review {
        open: true,
        open_file: Some("file".into()),
        ..Default::default()
    };
    s.show_report(report(diff));
    let write = || {
        Msg::Review(ReviewMsg::Write {
            thread: 7,
            ix: 2,
            part: 0,
        })
    };
    s.update(write());
    assert_eq!(s.focus, Some(Focus::Menu("comment")));
    escape(&mut s);
    assert!(s.review.writing.is_none() && s.stage.stops.is_empty());
    s.update(write());
    s.update(Msg::Review(ReviewMsg::Edit("Why?".into())));
    s.update(write());
    s.update(Msg::Review(ReviewMsg::Cancel));
    s.update(write());
    s.update(Msg::Review(ReviewMsg::Edit("Later".into())));
    s.update(Msg::Preference(Preference::Show(Section::Usage)));
    escape(&mut s);
    assert!(!s.in_settings);
    assert_eq!(s.history.comments.pop().unwrap().text, "Later");
    s.show_report(report(&diff.replace("+8", "+9")));
    assert_eq!(s.history.comments[0].line.number, 9);
    s.update(Msg::Review(ReviewMsg::Collect));
    assert_eq!(s.composer.text(), "Draft\n\nfile:9\n> new\nWhy?");
    assert!(s.history.comments.is_empty() && s.stage.jobs.is_empty());

    let changed = report(
        "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -7,4 +7,4 @@\n 7\n same\n 9\n-old\n+new\n",
    );
    s.show_report(changed.clone());
    inspect(&mut s, Inspect::Expand(0, true));
    s.review.grid.context.text = Some("1\nsame\n3\n4\n5\n6\n7\nsame\n9\nnew\n".into());
    s.show_report(changed.clone());
    s.update(write());
    s.update(Msg::Review(ReviewMsg::Edit("First".into())));
    s.update(Msg::Review(ReviewMsg::Keep));
    s.review.unfold("file");
    s.review.unfold("file");
    s.show_report(changed);
    let grid = &s.review.grid;
    assert!(grid.lost.is_empty());
    assert!(
        s.history.comments[0]
            .line
            .matches(7, "file", &grid.lines[2])
    );
    s.update(Msg::Review(ReviewMsg::Collect));
    assert!(s.composer.text().ends_with("file:2\n> same\nFirst"));
}
#[test]
fn late_checkpoints_are_discarded_and_a_busy_folder_blocks_restore_across_threads() {
    let mut s = sample();
    let (tx, _rx) = std::sync::mpsc::channel();
    assert_eq!(
        s.stage.request(s.current, "Change", &s.setup, 8, false),
        s.current
    );
    checkpoint_jobs(&mut s, &tx, None, 1);
    assert!(!s.stage.jobs[0].checked);
    checkpoint_jobs(&mut s, &tx, None, 10000000001);
    captured(&mut s, 7, 10000000001, 8, String::new());
    assert!(s.stage.jobs[0].checked && s.stage.threads[0].entries[1].checkpoint == 0);
    s.stage.restore(Thread::new(9, "Other", s.setup.clone()));
    s.current = Some(9);
    assert!(!s.can_restore(&s.stage.threads[0].folder));
    s.stage.jobs.clear();
    s.current = Some(7);
    s.stage.threads[1].entries[1].checkpoint = 7;
    s.update(Msg::Review(ReviewMsg::Ask(1)));
    assert_eq!(s.focus, Some(Focus::Menu("cancel")));
    assert!(
        s.history.preview.is_none()
            && s.history.asking
            && matches!(
                s.git.pending,
                Some(GitWork::Preview {
                    thread: 7,
                    number: 7
                })
            )
    );
    escape(&mut s);
    assert!(!s.history.asking && s.stage.stops.is_empty());
}
#[test]
fn a_typed_edit_stays_until_git_has_saved_it() {
    let mut s = sample();
    let diff = "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -7 +8 @@\n-old\n+new\n";
    s.review.open = true;
    s.review.open_file = Some("file".into());
    s.show_report(report(diff));
    s.review.report.tracked = true;
    let id = s.review.report.changes[0].hunks[0].id.clone();
    let save = || Msg::Review(ReviewMsg::Save(id.clone()));
    s.update(Msg::Review(ReviewMsg::Change {
        file: 0,
        id: id.clone(),
    }));
    s.update(Msg::Review(ReviewMsg::Typed(id.clone(), "mine".into())));
    let temp = TempDir::new();
    let dir = &temp.path("timeline");
    s.composer.show("Draft");
    keep_drafts(&mut s, dir, 0, true);
    let path = temp.path("drafts.json");
    let mut drafts: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let orphan = serde_json::json!({"thread": 9, "edits": drafts[0]["edits"]});
    drafts[0]["edits"] = serde_json::json!([{}, drafts[0]["edits"][0]]);
    drafts.as_array_mut().unwrap().push(orphan);
    fs::write(path, drafts.to_string()).unwrap();
    let mut s = sample();
    s.current = None;
    read_drafts(&mut s, dir);
    assert_eq!(s.review.edits.len(), 1);
    assert!(s.has_thread_edits(7));
    s.update(Msg::Open(7));
    assert_eq!(s.composer.text(), "Draft");
    s.review.open = true;
    s.review.open_file = Some("file".into());
    s.show_report(report(diff));
    assert_eq!(s.edit_below(0).unwrap().field, "mine");
    s.update(save());
    s.review.applying = s.review.pending.take();
    git_finished(
        &mut s,
        GitReply::Failed("The file changed. Refresh Changes.".into()),
    );
    assert_eq!(
        s.notice,
        "Not saved because the file has changed. Your edit is kept."
    );
    s.review.close();
    assert!(s.has_edits() && s.asks_to_quit());
    assert!(!s.is_idle());
    s.update(Msg::Archive(7));
    assert_eq!(s.page.confirm, Some(Confirmation::Archive(7)));
    s.update(Msg::Dismiss);
    s.settings.prefs.confirm_delete = false;
    s.update(Msg::Timeline(TimelineMsg::More(7)));
    s.update(Msg::Timeline(TimelineMsg::Delete));
    assert!(s.timeline.confirm && s.timeline.deleting.is_none());
    s.update(Msg::Dismiss);
    s.review.open = true;
    s.review.open_file = Some("file".into());
    let earlier = "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -1 +1 @@\n-a\n+b\n";
    s.show_report(report(earlier));
    assert!(s.edit_below(0).is_none());
    let lost = s.lost_edits().next().unwrap().1;
    assert_eq!((lost.field.as_str(), lost.edit.line()), ("mine", 8));
    s.show_report(report(&format!("{earlier}@@ -7 +8 @@\n-old\n+other\n")));
    assert!(s.edit_below(0).is_none());
    assert_eq!(s.edit_below(1).unwrap().field, "mine");
    assert_eq!(s.lost_edits().count(), 0);
    s.show_report(report(&diff.replace("+new", "+other")));
    s.review.report.tracked = true;
    assert_eq!(s.edit_below(0).unwrap().field, "mine");
    assert_eq!(s.lost_edits().count(), 0);
    let found = std::mem::take(&mut s.review.report);
    s.show_report(Report {
        changes: vec![],
        tracked: true,
        ..found.clone()
    });
    assert_eq!(s.lost_edits().count(), 1);
    let mut large = found.changes[0].summary();
    large.large = true;
    s.show_report(Report {
        changes: vec![large],
        ..Default::default()
    });
    assert_eq!(s.lost_edits().next().unwrap().1.field, "mine");
    s.review.open_file = Some("file".into());
    s.show_report(found);
    let fresh = s.review.report.changes[0].hunks[0].id.clone();
    s.update(Msg::Review(ReviewMsg::Change {
        file: 0,
        id: fresh.clone(),
    }));
    s.update(Msg::Review(ReviewMsg::Typed(fresh.clone(), "mine".into())));
    s.update(Msg::Review(ReviewMsg::Save(fresh.clone())));
    s.review.applying = s.review.pending.take();
    s.review.offset = 50. + s.review.grid.rows[1].top;
    git_finished(&mut s, GitReply::Applied);
    assert!(!s.has_edits() && s.history.rejected.is_empty());
    keep_drafts(&mut s, dir, 0, true);
    assert!(nimbeam_core::load_drafts(dir).unwrap()[0].edits.is_empty());
    assert_eq!(s.review.reveal, Some(50. + s.review.grid.rows[1].top));

    s.update(Msg::Review(ReviewMsg::Change {
        file: 0,
        id: fresh.clone(),
    }));
    s.update(Msg::Review(ReviewMsg::Typed(fresh.clone(), "mine".into())));
    s.update(Msg::Review(ReviewMsg::Save(fresh.clone())));
    let (tx, requests) = std::sync::mpsc::channel();
    let (reply, rx) = std::sync::mpsc::channel();
    git_tick(&mut s, &tx, &rx, None);
    assert!(matches!(
        requests.try_recv().unwrap().work,
        GitWork::Apply { .. }
    ));
    s.update(Msg::Review(ReviewMsg::Typed(fresh.clone(), "other".into())));
    assert!(s.has_edits());
    s.update(Msg::Review(ReviewMsg::Typed(fresh, "newer".into())));
    reply.send(GitReply::Applied).unwrap();
    git_tick(&mut s, &tx, &rx, None);
    s.review.wanted = false;
    s.show_report(report(&diff.replace("+new", "+mine")));
    let edit = s.edit_below(0).unwrap();
    assert_eq!(edit.field, "newer");
    let id = edit.id.clone();
    s.review.ignore = true;
    decide(&mut s, 0, 0, &id, true);
    assert!(s.review.pending.is_none());
    s.update(Msg::Review(ReviewMsg::Save(id.clone())));
    git_tick(&mut s, &tx, &rx, None);
    let GitWork::Apply {
        text,
        reverse: false,
    } = requests.try_recv().unwrap().work
    else {
        panic!()
    };
    assert!(text.ends_with("-mine\n+newer\n"));
    s.update(Msg::Review(ReviewMsg::Typed(id, "mine".into())));
    reply.send(GitReply::Applied).unwrap();
    git_tick(&mut s, &tx, &rx, None);
    assert!(s.asks_to_quit());
    s.review.ignore = false;
    s.show_report(report(&diff.replace("+new", "+mine")));
    assert!(!s.has_edits());
}
#[test]
fn review_writes_cannot_race_a_nested_thread_or_strand_a_fork() {
    let mut s = sample();
    s.review = Review {
        open: true,
        open_file: Some("a".into()),
        ..Default::default()
    };
    s.stage.threads[0].worktree = Some(Worktree {
        path: "/work".into(),
        origin: "/source".into(),
        base: "refs/heads/base".into(),
        branch: "nimbeam/test".into(),
        inside: String::new(),
        repos: vec![],
    });
    s.show_report(report(
        "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-a\n+b\n",
    ));
    s.review.message = "Change".into();
    s.settings.prefs.confirm_delete = false;
    s.stage.restore(Thread::new(
        8,
        "Fork",
        Setup {
            folder: "/work/sub".into(),
            ..Default::default()
        },
    ));
    s.stage.live.push(Seat {
        thread: 8,
        agent: Agent::Claude,
        part: None,
        ..Default::default()
    });
    let id = s.review.report.changes[0].hunks[0].id.clone();
    decide(&mut s, 0, 0, &id, true);
    git_update(&mut s, GitMsg::Commit);
    git_update(&mut s, GitMsg::Merge);
    assert!(s.review.pending.is_none() && s.git.pending.is_none());
    s.stage.live.clear();
    git_update(&mut s, GitMsg::Remove);
    assert!(s.git.pending.is_none() && s.notice.contains("thread"));
    for (thread, text) in [(8, "fork"), (7, "copy")] {
        s.current = Some(thread);
        update_review(
            &mut s,
            ReviewMsg::Change {
                file: 0,
                id: id.clone(),
            },
        );
        update_review(&mut s, ReviewMsg::Typed(id.clone(), text.into()));
    }
    s.show_report(report(
        "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-a\n+c\n",
    ));
    assert_eq!(s.edit_below(0).unwrap().field, "copy");
    s.stage.threads.retain(|t| t.id == 7);
    git_update(&mut s, GitMsg::Remove);
    assert!(s.git.pending.is_none() && s.has_edits());
    update_review(&mut s, ReviewMsg::Discard(id));
    let rect = Rect::new(0., 0., 1200., 560.);
    place_review(&mut s, rect, 0.);
    s.update(Msg::Inspect(Inspect::Split));
    place_review(&mut s, rect, 0.);
    assert!(s.review.grid.split && s.review.grid.rows.len() == 2);
    press(&mut s, Shortcut::command('f'));
    assert!(s.review.find.open);
    escape(&mut s);
    assert!(!s.review.find.open && s.stage.stops.is_empty());
    s.update(Msg::Inspect(Inspect::Menu));
    escape(&mut s);
    assert!(!s.review.menu && s.stage.stops.is_empty());
    s.update(Msg::Inspect(Inspect::Menu));
    s.update(Msg::Inspect(Inspect::Whitespace));
    assert!(s.review.ignore && !s.review.menu && !s.can_apply());
}
