use super::test_helper::*;
use super::*;
#[test]
fn a_line_comment_survives_a_fresh_diff_and_joins_the_draft_without_sending() {
    let mut s = sample();
    s.composer.show("Draft");
    s.review.open = true;
    s.review.open_file = Some("file".into());
    s.review.grid.lines.push(DiffText {
        raw: "+new".into(),
        kind: LineKind::Added,
        run: 0,
        index: 0,
        old: 0,
        new: 8,
        mate: None,
        spans: vec![],
        cuts: vec![],
    });
    let write = || {
        Msg::Review(ReviewMsg::Write {
            thread: 7,
            ix: 0,
            part: 2,
        })
    };
    s.update(write());
    assert_eq!(s.focus, Some(Focus::Menu("comment")));
    s.update(Msg::Review(ReviewMsg::Cancel));
    assert!(s.review.writing.is_none() && s.stage.stops.is_empty());
    s.update(write());
    s.update(Msg::Review(ReviewMsg::Edit("Why?".into())));
    s.update(Msg::Review(ReviewMsg::Keep));
    s.review.grid.lines[0].new = 9;
    relocate(&mut s.history.comments, 7, "file", &s.review.grid);
    assert!(
        s.history.comments[0]
            .line
            .matches(7, "file", &s.review.grid.lines[0])
    );
    s.update(Msg::Review(ReviewMsg::Collect));
    assert_eq!(s.composer.text(), "Draft\n\nfile:9\n> new\nWhy?");
    assert!(s.history.comments.is_empty() && s.stage.jobs.is_empty());
    s.update(write());
    s.update(Msg::Review(ReviewMsg::Edit("Unsent".into())));
    s.update(Msg::Send);
    assert_eq!(s.stage.jobs.len(), 1);
    assert_eq!(s.history.comments[0].text, "Unsent");
}
#[test]
fn late_checkpoints_are_discarded_and_a_busy_folder_blocks_restore_across_threads() {
    let mut s = sample();
    let (requests, _rx) = std::sync::mpsc::channel();
    assert_eq!(
        s.stage.request(s.current, "Change", &s.setup, 8, false),
        s.current
    );
    checkpoint_jobs(&mut s, &requests, None, 1);
    assert!(!s.stage.jobs[0].checked);
    checkpoint_jobs(&mut s, &requests, None, 10000000001);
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
    s.update(Msg::Dismiss);
    assert!(!s.history.asking && s.stage.stops.is_empty());
}
#[test]
fn the_end_of_a_run_is_recorded_after_the_run_and_not_while_it_waits_to_start() {
    let mut s = sample();
    let (requests, rx) = std::sync::mpsc::channel();
    s.stage.request(s.current, "Change", &s.setup, 8, false);
    checkpoint_jobs(&mut s, &requests, None, 1);
    captured(&mut s, 7, 10000000001, 8, String::new());
    assert!(matches!(
        rx.try_recv().unwrap().work,
        GitWork::Capture { .. }
    ));
    checkpoint_ends(&mut s, &requests, None);
    assert!(rx.try_recv().is_err());
    s.stage.jobs.clear();
    checkpoint_ends(&mut s, &requests, None);
    let ended = rx.try_recv().unwrap().work;
    assert!(matches!(ended, GitWork::End { number: 8, .. }));
}
#[test]
fn checkpoints_of_a_removed_thread_are_kept_in_mind_until_they_are_gone() {
    let mut s = sample();
    let (requests, sent) = std::sync::mpsc::channel();
    s.history.forget(7, "/work");
    prune_next(&mut s, &requests, None, 1);
    prune_next(&mut s, &requests, None, 1);
    assert_eq!(sent.try_iter().count(), 1);
    pruned(&mut s, "locked", 1);
    prune_next(&mut s, &requests, None, 2);
    assert_eq!(sent.try_iter().count(), 0);
    let later = s.history.prune_after;
    prune_next(&mut s, &requests, None, later);
    assert!(matches!(
        sent.try_recv().map(|r| r.work),
        Ok(GitWork::Prune(7))
    ));
    pruned(&mut s, "", later);
    prune_next(&mut s, &requests, None, u64::MAX);
    assert_eq!(sent.try_iter().count(), 0);
}
#[test]
fn expanded_context_keeps_the_patch_and_numbers_both_sides() {
    let mut s = sample();
    let report = Report {
        changes: read_diff(b"diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,3 @@\n a\n+b\n c\n@@ -5,2 +6 @@\n-f\n g\n", false),
        ..Report::default()
    };
    let file = &report.changes[0];
    let patch = file.patch(&file.hunks[1]);
    s.review.open = true;
    s.review.open_file = Some("f".into());
    s.show_report(report.clone());
    s.review.grid.context.total = 8;
    s.show_report(report.clone());
    assert_eq!(s.review.grid.hidden, [Some(0), Some(2), Some(2)]);
    inspect(&mut s, Inspect::Expand(1, false));
    inspect(&mut s, Inspect::Expand(2, false));
    s.review.grid.context.text = Some("a\nb\nc\ndGg\ne\ng\nhg\ni".into());
    s.show_report(report);
    let grid = &s.review.grid;
    let lines: Vec<_> = grid
        .rows
        .iter()
        .map(|row| &grid.lines[row.line])
        .filter(|l| l.kind == LineKind::Same)
        .map(|l| (l.raw.as_str(), l.old, l.new))
        .collect();
    assert_eq!(
        lines,
        [
            (" a", 1, 1),
            (" c", 2, 3),
            (" dGg", 3, 4),
            (" e", 4, 5),
            (" g", 6, 6),
            (" hg", 7, 7),
            (" i", 8, 8)
        ]
    );
    assert_eq!(grid.hidden, [Some(0), Some(0), Some(0)]);
    assert_eq!(grid.lines[grid.patch_line(5)].raw, "-f");
    let file = &s.review.report.changes[0];
    assert_eq!(file.patch(&file.hunks[1]), patch);
    s.review.grid.split = true;
    s.layout_review();
    inspect(&mut s, Inspect::Query("g".into()));
    let hit = nimbeam_core::DiffHit {
        file: 0,
        line: 6,
        at: 1,
    };
    scanned(&mut s, ReviewResult::Found("g".into(), 1, vec![hit]));
    let r = &s.review;
    let hits: Vec<_> = r
        .find
        .hits
        .iter()
        .map(|h| (r.grid.lines[h.line as usize].new, h.at))
        .collect();
    assert_eq!(hits, [(4, 2), (4, 3), (6, 1), (7, 2)]);
    inspect(&mut s, Inspect::Move(true));
    let r = &s.review;
    assert_eq!(r.reveal, Some(50. + r.grid.rows[r.grid.rows.len() - 2].top));
    inspect(&mut s, Inspect::Query("d".into()));
    let later = nimbeam_core::DiffHit { file: 1, ..hit };
    scanned(&mut s, ReviewResult::Found("d".into(), 2, vec![later]));
    assert_eq!(s.review.find.current, 0);
    assert_eq!(s.review.find.hits[0].file, 0);
    place_review(&mut s, cpui::Rect::new(0., 0., 760., 80.), 0.);
    let r = &s.review;
    let band = &r.grid.bands[1];
    let centre = 50. + (band.top + band.left) / 2.;
    assert_eq!(r.mark_offset(r.grid.marks[1].0 - 3.), Some(centre - 40.));
    s.review.unfold("f");
    assert_eq!(s.review.find.hits.len(), 1);
    assert_eq!(s.review.find.hits[0].file, 1);
    s.review.unfold("f");
    let mut grid = DiffGrid::default();
    let changed = read_diff(
        b"diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -5,2 +5 @@\n-f\n g\n",
        false,
    )
    .remove(0);
    grid.context = s.review.grid.context.clone();
    grid.context.mark = changed.mark().into();
    grid.context.total = 7;
    grid.context.text = Some("a\nc\ndGg\ne\ng\nhg\ni".into());
    grid.read(&changed);
    assert_eq!(grid.hidden, [Some(4), Some(0)]);
    assert_eq!(grid.lines.last().unwrap().raw, " i");
}

#[test]
fn every_character_of_a_line_with_tabs_is_in_a_row_that_fits() {
    let mut s = sample();
    let raw = "+\t\treturn fmt.Errorf(\"open\t%s\", name) // 打开";
    let mut change = Change::default();
    change.runs.push(Run {
        kind: LineKind::Added,
        text: raw.into(),
    });
    s.review.grid.read(&change);
    s.review.report.changes = vec![change];
    s.review.selected = Some(0);
    s.review.grid.columns = 12;
    s.layout_review();
    let grid = &s.review.grid;
    let rows = grid.rows.iter().map(|r| grid.lines[0].piece(r.part).1);
    let rows: Vec<_> = rows.collect();
    assert_eq!(rows.concat(), raw);
    assert_eq!(rows[..2], ["+\t\tretu", "rn fmt.Error"]);
}

#[test]
fn a_folder_of_repositories_shows_the_one_with_changes_and_forgets_marks_of_changed_files() -> Result
{
    let temp = TempDir::new()?;
    let folder = temp.0.clone();
    let git = |name: &str, args: &[&str]| {
        let own = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        let mut git = std::process::Command::new("git");
        let out = git
            .args(own)
            .args(args)
            .current_dir(format!("{folder}/{name}"));
        assert!(
            out.output().is_ok_and(|out| out.status.success()),
            "{args:?}"
        )
    };
    let write = |name: &str, text: &str| fs::write(format!("{folder}/{name}"), text);
    for name in ["api", "web"] {
        fs::create_dir(format!("{folder}/{name}"))?;
        git(name, &["init", "-q"]);
        write(&format!("{name}/a.txt"), "one\n")?;
        git(name, &["add", "."]);
        git(name, &["commit", "-qm", "one"])
    }
    write("web/a.txt", "two\n")?;
    let mut s = sample();
    s.stage.threads[0].folder = folder.clone();
    s.review.open = true;
    let mut scans = None;
    let notify: Notify = std::sync::Arc::new(|| {});
    let mut read = |s: &mut State| {
        look(s, &mut scans, &notify);
        while scans.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            look(s, &mut scans, &notify)
        }
    };
    s.review.wanted = true;
    read(&mut s);
    assert_eq!((&*s.review.repo, s.review.repos.len()), ("web", 2));
    assert_eq!(s.listed_path(&s.review.report.changes[0].path), "web/a.txt");
    s.mark_file("a.txt");
    read(&mut s);
    assert!(s.review.seen.contains("a.txt"));
    s.review.wanted = true;
    read(&mut s);
    assert!(s.review.seen.contains("a.txt"));
    write("web/a.txt", "new\n")?;
    s.review.wanted = true;
    read(&mut s);
    assert!(s.review.seen.is_empty() && s.review.report.changes.len() == 1);
    s.update(Msg::Inspect(Inspect::Repository("api".into())));
    read(&mut s);
    assert!(s.review.repo == "api" && s.review.report.changes.is_empty());
    Ok(())
}

#[test]
fn a_late_commit_preserves_other_review_drafts_and_pending_comments() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    let choose = |s: &mut State, repo: &str| {
        s.review.open = true;
        s.update(Msg::Inspect(Inspect::Repository(repo.into())));
        s.show_report(Report::default())
    };
    choose(&mut s, "api");
    s.update(Msg::Git(GitMsg::Message("First".into())));
    choose(&mut s, "web");
    assert!(s.review.message.is_empty());
    s.update(Msg::Git(GitMsg::Message("Second".into())));
    s.update(Msg::Git(GitMsg::Include("README".into())));
    s.review.writing = Some(NoteField {
        line: ReviewLine {
            thread: 7,
            path: "web/README".into(),
            number: 4,
            removed: true,
            context: false,
            text: "old".into(),
        },
        part: 0,
        field: "Keep this".into(),
    });
    s.update(Msg::New);
    s.git.thread = Some(7);
    s.git.repo = "api".into();
    git_finished(&mut s, GitReply::Committed("First".into()));
    keep_drafts(&mut s, dir, 0, true);
    let mut next = State::default();
    next.stage.restore(s.stage.threads.remove(0));
    read_drafts(&mut next, dir);
    next.update(Msg::Open(7));
    choose(&mut next, "api");
    assert!(next.review.message.is_empty() && next.included("README"));
    choose(&mut next, "web");
    assert_eq!(next.review.message, "Second");
    assert!(!next.included("README"));
    next.update(Msg::Review(ReviewMsg::Collect));
    assert_eq!(
        next.composer.text(),
        "web/README:4 (removed)\n> old\nKeep this"
    );
    keep_drafts(&mut next, dir, 0, true);
    assert!(load_drafts(dir)?[0].comments.is_empty());
    Ok(())
}
