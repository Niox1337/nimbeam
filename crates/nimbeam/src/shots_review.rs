use crate::shots::{audit, sample, shot, window_of};
use crate::*;
use nimbeam_core::{
    Check, CheckResult, DiffHit, EntryKind, GitReply, LineKind, Pull, PullBranch, PullPhase,
    PullText, Report, Scope, Theme, Worktree, read_diff, reader,
};
use std::process::Command;

const SAMPLE_DIFF: &str = "\
diff --git a/src/cache.rs b/src/cache.rs
--- a/src/cache.rs
+++ b/src/cache.rs
@@ -1,9 +1,11 @@
 use std::fs;
 use std::path::Path;
 
-pub fn load_file(path: &Path) -> Vec<u8> {
-    let _size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
-    fs::read(path).unwrap_or_default()
+pub fn load_cached(path: &Path) -> std::io::Result<Vec<u8>> {
+    // Read once without probing metadata first
+    let bytes = fs::read(path)?;
+    Ok(bytes)
 }
 
 pub fn cache_key(name: &str) -> String {
@@ -18,5 +20,6 @@
 pub fn clear_cache(dir: &Path) {
     if let Ok(entries) = fs::read_dir(dir) {
         for entry in entries.flatten() {
+            let _ = fs::remove_file(entry.path());
         }
     }
 }
diff --git a/src/parser.rs b/src/parser.rs
--- a/src/parser.rs
+++ b/src/parser.rs
@@ -10,4 +10,5 @@
 fn parse_token(input: &str) -> &str {
-    input.trim()
+    input.trim_matches(|c: char| c.is_whitespace())
 }
diff --git a/docs/a-very-long-nested-folder-name/implementation-notes-for-cache-and-parser.md b/docs/a-very-long-nested-folder-name/implementation-notes-for-cache-and-parser.md
--- a/docs/a-very-long-nested-folder-name/implementation-notes-for-cache-and-parser.md
+++ b/docs/a-very-long-nested-folder-name/implementation-notes-for-cache-and-parser.md
@@ -1,2 +1,3 @@
 # Notes
+Keep the single-read fast path.
";

pub(super) fn review_sample() -> State {
    let mut s = sample();
    let i = s.at().expect("thread");
    let thread_id = s.stage.threads[i].id;
    let first_cp = s.now_ms - 45 * 60_000;
    let second_cp = s.now_ms - 5 * 60_000;
    s.stage.threads[i].entries[0].checkpoint = first_cp;
    s.stage.threads[i].push(
        EntryKind::Prompt,
        nimbeam_core::Agent::Claude,
        "Clean up the cache reader and parser trim helper",
    );
    if let Some(last) = s.stage.threads[i].entries.last_mut() {
        last.checkpoint = second_cp;
    }
    s.stage.threads[i].last_checkpoint = second_cp;
    s.stage.threads[i].worktree = Some(Worktree {
        origin: "/work/parser".into(),
        path: "/work/worktrees/parser-cache".into(),
        base: "refs/heads/main".into(),
        branch: "nimbeam/cache".into(),
        inside: String::new(),
        repos: vec![],
    });
    let changes = read_diff(SAMPLE_DIFF.as_bytes(), false);
    if let Some(h) = changes[0].hunks.get(1) {
        s.stage.threads[i].accepted.push(h.id.clone());
    }
    let report = Report {
        tracked: true,
        changes,
        head: "abc123".into(),
        branch: "nimbeam/cache".into(),
        ahead: 2,
        push: Some(("origin".into(), "refs/heads/release".into())),
        staged: true,
        merge_base: "def456".into(),
        checkpoints: vec![second_cp, first_cp],
        scope: Scope::Working,
        ..Report::default()
    };
    s.review.open = true;
    s.review.message = "Read cached files in a single pass".into();
    s.review.open_file = Some("src/cache.rs".into());
    s.show_report(report);
    s.review.find.open = true;
    s.review.find.field = "bytes".into();
    s.review.find.hits = vec![
        DiffHit {
            file: 0,
            line: 9,
            at: 9,
        },
        DiffHit {
            file: 0,
            line: 10,
            at: 8,
        },
    ];
    s.review.find.current = 0;
    if let Some(line) = s.review.grid.lines.get(8)
        && let Some(text) = line.raw.get(1..)
    {
        s.history.comments.push(Comment {
            line: ReviewLine {
                thread: thread_id,
                path: "src/cache.rs".into(),
                number: line.number(),
                removed: false,
                context: line.kind == LineKind::Same,
                text: text.into(),
            },
            text: "Avoid cloning if the caller only borrows slices.".into(),
        });
    }
    if let Some(line) = s.review.grid.lines.get(9)
        && let Some(text) = line.raw.get(1..)
    {
        s.review.writing = Some(NoteField {
            line: ReviewLine {
                thread: thread_id,
                path: "src/cache.rs".into(),
                number: line.number(),
                removed: false,
                context: line.kind == LineKind::Same,
                text: text.into(),
            },
            part: 0,
            field: "Return the raw bytes directly?".into(),
        });
    }
    s.layout_review();
    s
}

fn check_cases(prefix: &str, build: impl Fn(Theme, f32, f32) -> State) {
    for (suffix, theme, w, h) in [
        ("light", Theme::Light, 1080., 720.),
        ("dark-small", Theme::Dark, 760., 460.),
        ("dark", Theme::Dark, 1080., 720.),
        ("light-small", Theme::Light, 760., 460.),
    ] {
        let s = build(theme, w, h);
        let mut h = window_of(s, w, h);
        h.settle();
        shot(&mut h, &format!("{prefix}-{suffix}"));
        audit(&mut h);
    }
}

#[test]
fn review_view_shots() {
    check_cases("review", |theme, _, _| {
        let mut s = review_sample();
        s.settings.prefs.theme = theme;
        s
    });
}

#[test]
fn scrolling_keeps_the_edit_caret_and_undo_history() {
    use cpui_test::Role::MultilineTextInput;
    let mut s = review_sample();
    let id = s.review.report.changes[0].hunks[0].id.clone();
    update_review(&mut s, ReviewMsg::Change { file: 0, id });
    let mut h = window_of(s, 760., 460.);
    h.type_text("ab");
    h.key(cpui::Key::Left);
    h.app.s.review.reveal = Some(500.);
    h.settle();
    assert!(h.app.s.review.offset > 50. + h.app.s.review.grid.rows[0].height);
    h.app.s.review.reveal = Some(0.);
    h.settle();
    h.type_text("x");
    h.frame();
    assert!(h.app.s.review.edits[0].field.starts_with("axb"));
    h.click(MultilineTextInput, "Edit");
    h.key(cpui::Key::Undo);
    h.key(cpui::Key::Undo);
    h.frame();
    assert!(!h.app.s.review.edits[0].is_changed());
}

#[test]
fn patch_actions_keep_file_boundaries_and_all_hunks() {
    use cpui_test::Role::Button;
    let mut s = review_sample();
    s.review.find.open = false;
    s.review.writing = None;
    s.review.excluded.push("src/parser.rs".into());
    let mut h = window_of(s, 1080., 720.);
    h.settle();
    h.hover(Button, "Fold src/cache.rs");
    h.frame();
    shot(&mut h, "review-file-actions");
    let first = SAMPLE_DIFF
        .split_once("diff --git a/src/parser.rs")
        .unwrap()
        .0;
    let copied = h.click(Button, "Copy patch for src/cache.rs").clipboard;
    assert_eq!(copied.as_deref(), Some(first));
    h.click(Button, "Save patch for src/cache.rs");
    h.frame();
    let saved = h.app.s.export.take().unwrap();
    assert_eq!(saved.name, "cache.rs.patch");
    assert_eq!(saved.bytes, first.as_bytes());
    h.click(Button, "Changes in Working tree");
    h.settle();
    let all = h.click(Button, "Copy all changes").clipboard;
    assert_eq!(all.as_deref(), Some(SAMPLE_DIFF));
}

#[test]
fn saving_a_folded_patch_reads_only_the_requested_file() {
    use cpui_test::Role::Button;
    let dir = std::env::temp_dir().join(format!("nimbeam-patch-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.to_str().unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q", path])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(dir.join("first.rs"), "first\n").unwrap();
    std::fs::write(dir.join("second.rs"), "second\n").unwrap();
    let report = reader(path)
        .unwrap()
        .list_changes(&Default::default())
        .unwrap();
    let mut s = review_sample();
    let i = s.at().unwrap();
    s.stage.threads[i].folder = path.into();
    s.review.open_file = None;
    s.review.find.open = false;
    s.review.writing = None;
    s.show_report(report);
    let mut h = window_of(s, 760., 460.);
    h.settle();
    h.hover(Button, "Expand second.rs");
    h.frame();
    h.click(Button, "Save patch for second.rs");
    let start = std::time::Instant::now();
    while h.app.s.export.is_none() && start.elapsed().as_secs() < 5 {
        h.frame();
    }
    std::fs::remove_dir_all(dir).unwrap();
    let file = h.app.s.export.take().expect("saved patch");
    let text = String::from_utf8(file.bytes).unwrap();
    assert_eq!(file.name, "second.rs.patch");
    assert!(text.contains("+second\n") && !text.contains("first.rs"));
    assert!(h.app.s.review.selected.is_none());
}

#[test]
fn review_split_and_scope_shots() {
    for (suffix, theme, w, h) in [
        ("light", Theme::Light, 1080., 720.),
        ("dark", Theme::Dark, 1080., 720.),
    ] {
        let mut s = review_sample();
        s.settings.prefs.theme = theme;
        s.settings.prefs.split_diff = true;
        s.timeline.hidden = true;
        s.review.writing = None;
        s.review.find.open = false;
        s.layout_review();
        let mut harness = window_of(s, w, h);
        harness.settle();
        shot(&mut harness, &format!("review-split-{suffix}"));
        audit(&mut harness);
    }
    check_cases("review-folded", |theme, _, _| {
        let mut s = review_sample();
        s.settings.prefs.theme = theme;
        s.review.select_file(None);
        s.review.find.open = false;
        s.review.writing = None;
        s.review.excluded.push("src/parser.rs".into());
        s.review.seen.insert("src/cache.rs".into());
        s
    });
    check_cases("review-scope", |theme, _, _| {
        let mut s = review_sample();
        s.settings.prefs.theme = theme;
        s.review.menu = true;
        s.review.find.open = false;
        s.review.repo = "libs/web".into();
        s.review.repos = vec![
            ("api".into(), 12),
            ("libs/web".into(), 3),
            ("tools".into(), 0),
        ];
        s.review.writing = None;
        s.layout_review();
        s
    });
}

fn pull_sample(theme: Theme, phase: PullPhase, first: Option<CheckResult>) -> State {
    let mut s = review_sample();
    s.settings.prefs.theme = theme;
    s.review.find.open = false;
    s.review.writing = None;
    s.layout_review();
    let i = s.at().expect("thread");
    let check = |name: &str, result| Check {
        name: name.into(),
        result,
        link: "https://github.com/work/parser/actions".into(),
    };
    let checks = first.map_or(vec![], |first| {
        vec![
            check("CI / build (windows-latest, a long matrix name)", first),
            check("CI / build (ubuntu-latest)", CheckResult::Passed),
            check("Docs / publish", CheckResult::Skipped),
        ]
    });
    let branch = PullBranch {
        branch: "nimbeam/cache".into(),
        base: "main".into(),
        commits: vec![
            "Read cached files once".into(),
            "Trim tokens\n\nWith care".into(),
        ],
        push: Some(2),
        pull: first.map(|_| Pull {
            number: 128,
            url: "https://github.com/work/parser/pull/128".into(),
            phase,
            checks,
        }),
        ..PullBranch::default()
    };
    let place = PullPlace {
        folder: s.stage.threads[i].folder.clone(),
        branch: branch.branch.clone(),
        ..PullPlace::default()
    };
    s.pull.found = Some((place, branch));
    s
}

#[test]
fn pull_request_shots() {
    check_cases("pull-checks", |theme, _, _| {
        let mut s = pull_sample(theme, PullPhase::Open, Some(CheckResult::Failed));
        s.pull.checks = true;
        s
    });
    let mut s = pull_sample(Theme::Light, PullPhase::Open, None);
    let branch = s.pull.found.as_ref().expect("branch").1.clone();
    s.pull.form = Some(PullForm {
        open: true,
        branch,
        text: PullText {
            title: "Explain the cache".into(),
            body: "- Read cached files once\n- Trim tokens".into(),
            base: "main".into(),
            draft: true,
        },
        error: "No commits between main and nimbeam/cache".into(),
        edited: false,
    });
    let mut h = window_of(s, 760., 460.);
    h.settle();
    shot(&mut h, "pull-dialog-light-small");
    audit(&mut h);
}

#[test]
fn review_large_diff_shot() {
    let mut raw = String::from(
        "diff --git a/src/big.rs b/src/big.rs\n--- a/src/big.rs\n+++ b/src/big.rs\n@@ -1,1500 +1,1500 @@\n",
    );
    for n in 1..=1500 {
        raw.push_str(&format!("-let old_{n} = compute({n});\n"));
        raw.push_str(&format!("+let new_{n} = compute_fast({n});\n"));
    }
    let changes = read_diff(raw.as_bytes(), false);
    let report = Report {
        tracked: true,
        changes,
        scope: Scope::Working,
        ..Report::default()
    };
    let mut s = sample();
    s.review.open = true;
    s.review.open_file = Some("src/big.rs".into());
    s.show_report(report);
    let mut h = window_of(s, 1080., 720.);
    h.settle();
    shot(&mut h, "review-large");
    audit(&mut h);
}

#[test]
fn remove_copy_shots() {
    check_cases("remove-copy", |theme, _, _| {
        let mut s = review_sample();
        s.settings.prefs.theme = theme;
        s.git.confirm = true;
        s
    });
}

fn sample_preview(thread: u64) -> nimbeam_core::Preview {
    let dir = std::env::temp_dir().join(format!("nimbeam-restore-shot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.to_str().expect("utf8 path");
    let run = |args: &[&str]| {
        let ok = Command::new("git")
            .args(["-C", path])
            .args(args)
            .status()
            .expect("git")
            .success();
        assert!(ok, "git {args:?} failed");
    };
    run(&["init", "-q"]);
    std::fs::write(dir.join("keep.rs"), "fn keep() {}\n").expect("keep");
    std::fs::write(dir.join("old.rs"), "fn old() {}\n").expect("old");
    run(&["add", "."]);
    let repo = reader(path).expect("repo");
    repo.capture(thread, 1, 0, false).expect("capture");
    std::fs::write(dir.join("keep.rs"), "fn keep_updated() {}\n").expect("edit");
    std::fs::remove_file(dir.join("old.rs")).expect("remove");
    std::fs::write(dir.join("added.rs"), "fn added() {}\n").expect("add");
    let reply = repo.compare(thread, 1, None, 0).expect("compare");
    let _ = std::fs::remove_dir_all(&dir);
    match reply {
        GitReply::Compared(preview) => preview,
        _ => panic!("expected preview"),
    }
}

#[test]
fn restore_dialog_shots() {
    let preview = sample_preview(5);
    check_cases("restore-dialog", |theme, _, _| {
        let mut s = sample();
        s.settings.prefs.theme = theme;
        s.history.asking = true;
        s.history.preview = Some(preview.clone());
        s
    });
}

pub(super) fn file_sample() -> State {
    let mut s = sample();
    let source = "\
use std::fs;
use std::path::Path;

/// Reads a configuration file from disk in one pass.
pub fn load_cached(path: &Path) -> std::io::Result<Vec<u8>> {
    let bytes = fs::read(path)?;
    Ok(bytes)
}

pub fn cache_key(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}
";
    let mut doc = document(source);
    doc.go(Position { row: 5, col: 4 }, false);
    doc.go(Position { row: 5, col: 32 }, true);
    s.file = FilePanel {
        folder: "/work/parser".into(),
        link: "src/cache.rs:6".into(),
        path: "/work/parser/src/cache.rs".into(),
        language: "rust".into(),
        original: source.into(),
        doc,
        ..Default::default()
    };
    s.file.page.mark = Some(5);
    s
}

#[test]
fn file_panel_shots() {
    check_cases("file-panel", |theme, _, _| {
        let mut s = file_sample();
        s.settings.prefs.theme = theme;
        s
    });
    check_cases("file-find", |theme, _, _| {
        let mut s = file_sample();
        s.settings.prefs.theme = theme;
        s.file.search.open = true;
        s.file.search.field = "bytes".into();
        s.file.search.count = 1;
        s
    });
    check_cases("file-miss", |theme, _, _| {
        let mut s = file_sample();
        s.settings.prefs.theme = theme;
        s.file.path = "/work/parser/src/a-very-long-name-for-the-cache-implementation.rs".into();
        s.file.search.open = true;
        s.file.search.field = "absent".into();
        s
    });
    check_cases("file-readonly", |theme, _, _| {
        let mut s = file_sample();
        s.settings.prefs.theme = theme;
        s.file.readonly = true;
        s
    });
    check_cases("file-closing", |theme, _, _| {
        let mut s = file_sample();
        s.settings.prefs.theme = theme;
        s.file.doc.insert("// edit\n", None);
        s.file.closing = true;
        s
    });
    check_cases("file-conflict", |theme, _, _| {
        let mut s = file_sample();
        s.settings.prefs.theme = theme;
        s.file.doc.insert("// edit\n", None);
        s.file.other = Some("changed on disk\n".into());
        s
    });
}

#[test]
fn file_copies_the_full_path_and_unsaved_buffer() {
    let mut s = file_sample();
    s.file.doc.insert("updated", None);
    let contents = s.file.doc.text();
    let mut h = window_of(s, 760., 460.);
    h.settle();
    h.move_to((84., 68.));
    h.advance(std::time::Duration::from_millis(100));
    shot(&mut h, "file-copy");
    let path = h.click(cpui_test::Role::Button, "Copy path").clipboard;
    assert_eq!(path.as_deref(), Some("/work/parser/src/cache.rs"));
    let text = h
        .click(cpui_test::Role::Button, "Copy file contents")
        .clipboard;
    assert_eq!(text.as_deref(), Some(contents.as_str()));
}

#[test]
fn dragging_selects_the_text_of_changes_and_of_a_file() {
    let mut s = review_sample();
    s.review.writing = None;
    s.review.find.open = false;
    s.layout_review();
    let mut h = window_of(s, 1080., 720.);
    h.settle();
    let line = |name| {
        let r = h.get(cpui_test::Role::Button, name).rect();
        (r.x + 72., r.y + r.h / 2.)
    };
    let from = line("Comment on line 2,  use std::path::Path;");
    let to = line("Comment on removed line 4, -pub fn load_file(path: &Path) -> Vec<u8> {");
    h.drag_at(from, (to.0 + 60., to.1));
    h.settle();
    let copied = h.key(cpui::Key::Copy).clipboard;
    assert_eq!(copied.as_deref(), Some("use std::path::Path;\n\npub fn "));
    assert!(h.app.s.review.writing.is_none());

    let mut h = window_of(file_sample(), 1080., 720.);
    h.settle();
    let fields = h.all(cpui_test::Role::MultilineTextInput);
    let r = fields.last().expect("the file").rect();
    h.drag_at((r.x + 120., r.y + 10.), (r.x + 160., r.y + 60.));
    h.settle();
    let sel = h.app.s.file.doc.sel;
    assert_eq!((sel.anchor.row, sel.caret.row), (0, 3));
}

#[test]
fn a_key_acts_once_in_a_file() {
    let mut s = file_sample();
    s.file.doc.insert("path ", None);
    s.file.search.open = true;
    s.file.search.field = "path".into();
    let mut h = window_of(s, 1080., 720.);
    h.settle();
    let r = h
        .get(cpui_test::Role::MultilineTextInput, "cache.rs")
        .rect();
    h.click_at((r.x + 100., r.y + 60.));
    let mut rows = vec![];
    for _ in 0..3 {
        h.shortcut(cpui::Shortcut::command('g'));
        h.settle();
        rows.push(h.app.s.file.doc.sel.start().row)
    }
    assert_eq!(rows, [4, 5, 1]);
    h.key(cpui::Key::Escape);
    h.settle();
    assert!(!h.app.s.file.search.open);
    assert!(h.app.s.file.open() && !h.app.s.file.closing);
    h.key(cpui::Key::Escape);
    h.settle();
    assert!(h.app.s.file.closing)
}

#[test]
fn terminal_panel_shots() {
    use crate::terminal::{
        ConversationGroup, Terminals,
        tab::{Point, Selection, TabEnd, TermTab, Unit},
    };
    use winc_pty::protocol::Size;
    for (tag, theme, w, height) in [
        ("light", Theme::Light, 1080., 720.),
        ("dark-small", Theme::Dark, 760., 460.),
        ("dark", Theme::Dark, 1080., 720.),
        ("light-small", Theme::Light, 760., 460.),
    ] {
        let mut s = sample();
        s.settings.prefs.theme = theme;
        let id = s.current.unwrap();
        s.terminals.insert(id);
        let id = u128::from(id);
        let mut h = window_of(s, w, height);
        let mut terminals = Terminals::new(std::sync::Arc::new(|| ()));
        let size = Size {
            cols: 60,
            rows: 9,
            ..Size::default()
        };
        let mut tab = TermTab::new(1, size);
        tab.title = "parser".into();
        terminals.groups.insert(
            id,
            ConversationGroup {
                folder: "/work/parser".into(),
                tabs: vec![tab],
                active: 0,
            },
        );
        terminals.open(id, Default::default());
        h.app.scene.terminals = Some(terminals);
        for state in [
            "empty",
            "selection",
            "find",
            "miss",
            "ended",
            "starting",
            "error",
        ] {
            let terms = h.app.scene.terminals.as_mut().unwrap();
            match state {
                "selection" => {
                    let group = terms.groups.get_mut(&id).unwrap();
                    let tab = &mut group.tabs[0];
                    for (line, text) in tab.rows.iter_mut().zip([
                        "$ cargo test",
                        "running 2 tests",
                        "test cache ... ok",
                        "test parser ... ok",
                        "$ ",
                    ]) {
                        line.text = text.into();
                    }
                    tab.cursor.row = 4;
                    tab.cursor.col = 2;
                    tab.selection = Some(Selection {
                        anchor: Point { line: 2, col: 5 },
                        head: Point { line: 2, col: 10 },
                        unit: Unit::Char,
                    });
                    for i in 2..=5 {
                        let mut tab = TermTab::new(i, size);
                        tab.title = format!("Build and test the parser for platform {i}");
                        group.tabs.push(tab);
                    }
                }
                "find" => {
                    terms.active_tab_mut(id).unwrap().selection = None;
                    terms.open_find(id);
                    terms.find.as_mut().unwrap().query = "test".into();
                    terms.find_changed(id);
                }
                "starting" => terms.groups.get_mut(&id).unwrap().tabs.clear(),
                "error" => terms.error = Some("Unable to locate terminal helper executable".into()),
                "ended" => {
                    terms.close_find();
                    terms.active_tab_mut(id).unwrap().ended = Some(TabEnd::Exited(0));
                }
                _ => {}
            }
            terms.bump();
            if state == "miss" {
                h.click(cpui_test::Role::TextInput, "Find in terminal");
                h.type_text("x");
            }
            h.frame();
            h.advance(std::time::Duration::from_millis(300));
            shot(&mut h, &format!("terminal-{state}-{tag}"));
            if state == "selection" {
                let r = h.get(cpui_test::Role::Terminal, "Terminal").rect();
                h.secondary_click_at((r.x + 100., r.y + 60.));
                h.advance(std::time::Duration::from_millis(300));
                shot(&mut h, &format!("terminal-menu-{tag}"));
                let copied = h
                    .click(cpui_test::Role::MenuItem, "Copy terminal output")
                    .clipboard;
                assert_eq!(
                    copied.as_deref(),
                    Some("$ cargo test\nrunning 2 tests\ntest cache ... ok\ntest parser ... ok\n$")
                );
            }
        }
        audit(&mut h);
    }
}
