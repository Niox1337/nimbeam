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
