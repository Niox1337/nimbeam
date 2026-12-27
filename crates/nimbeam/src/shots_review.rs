use crate::shots::{audit, sample, shot, window_of};
use crate::*;
use nimbeam_core::{
    DiffHit, EntryKind, GitReply, Report, Scope, Theme, Worktree, read_diff, reader,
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

fn review_sample() -> State {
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
        s
    });
    check_cases("review-scope", |theme, _, _| {
        let mut s = review_sample();
        s.settings.prefs.theme = theme;
        s.review.menu = true;
        s.review.find.open = false;
        s.review.writing = None;
        s.layout_review();
        s
    });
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

fn file_sample() -> State {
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
