use super::*;
#[cfg(unix)]
use std::os::unix::fs::{PermissionsExt, symlink};

#[test]
#[cfg(unix)]
fn file_save_checks_the_symlink_target_and_preserves_disk_edits_until_a_choice() {
    let dir = TempDir::new();
    let path = dir.path("run.sh");
    fs::write(&path, "\u{feff}echo\r\nok").expect("script");
    symlink(&path, dir.path("link")).expect("link");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("executable");
    let mut f = FilePanel::default();
    assert!(open_file(&mut f, dir.root(), "link:2"));
    assert_eq!(f.page.mark, Some(1));
    f.doc.insert("#", None);
    fs::write(&path, "changed").expect("disk edit");
    assert!(!save_file(&mut f) && f.other.as_deref() == Some("changed") && f.doc.dirty());
    assert_eq!(fs::read_to_string(&path).expect("unchanged"), "changed");
    let mut s = State {
        file: f,
        ..Default::default()
    };
    s.update(Msg::File(FileMsg::Keep));
    assert!(save_file(&mut s.file) && !s.file.doc.dirty());
    assert_eq!(
        fs::read_to_string(&path).expect("saved"),
        "\u{feff}echo\r\n#ok"
    );
    assert_eq!(
        fs::metadata(&path).expect("file").permissions().mode() & 4095,
        493
    );
    assert_eq!(
        fs::read_link(dir.path("link")).expect("symlink"),
        PathBuf::from(path)
    );
}
#[test]
fn text_undone_during_a_save_is_not_taken_for_the_saved_one() {
    let dir = TempDir::new();
    fs::write(dir.path("a.txt"), "one").expect("file");
    let mut s = State::default();
    assert!(open_file(&mut s.file, dir.root(), "a.txt"));
    s.file.doc.insert("no ", None);
    let revision = s.file.doc.current;
    let job = file_io::begin_save(&mut s.file);
    s.file.doc.history(false);
    s.update(Msg::File(FileMsg::Close));
    assert!(s.file.open() && s.file.closing);
    assert!(file_io::complete(
        &mut s.file,
        job.perform(),
        true,
        false,
        revision
    ));
    assert!(s.file.doc.dirty() && save_file(&mut s.file) && !s.file.doc.dirty());
    assert_eq!(fs::read_to_string(dir.path("a.txt")).expect("saved"), "one");
}
#[test]
fn file_undo_restores_mixed_endings_and_a_selection_across_lines() {
    let mut d = document("a\r\n  中\nc\r\n");
    d.go(Position { row: 1, col: 2 }, false);
    d.go(Position { row: 2, col: 1 }, true);
    d.insert("x\ny\nz", None);
    assert_eq!(d.text(), "a\r\n  x\r\ny\r\nz\r\n");
    d.history(false);
    assert_eq!(d.text(), "a\r\n  中\nc\r\n");
    assert!(!d.dirty());
    d.history(true);
    d.edit_lines(LineEdit::Enter, "");
    assert_eq!(d.text(), "a\r\n  x\r\ny\r\nz\r\n\r\n");
}
use cpui_test::{Harness, Role};
struct EditorWindow(State, u64);
impl cpui::App for EditorWindow {
    fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
        self.1 += 1;
        let s = &mut self.0;
        view::window::keys(s, ui, false);
        let area = file_body(s, ui, 0, self.1);
        s.settle();
        if prepare_file(s, file_rect(area.rect()), ui.font_system(), self.1) {
            ui.request_repaint()
        }
    }
    fn paint(&mut self, tag: u32, frame: &mut cpui::Frame<'_>, rect: Rect) {
        let _ = tag;
        paint_file(&self.0, frame, rect)
    }
}
fn window(s: State) -> Harness<EditorWindow> {
    let mut h = Harness::with(cpui_test::Setup::new().size(760, 460), EditorWindow(s, 0));
    h.frame();
    h.frame();
    h
}
#[test]
fn file_shortcuts_stay_in_the_popup_and_escape_protects_unsaved_text() {
    let mut s = sample();
    s.file = FilePanel {
        path: "/work/a.ts".into(),
        language: "typescript".into(),
        doc: document("const n = 1234"),
        ..Default::default()
    };
    let mut h = window(s);
    let r = h.get(Role::MultilineTextInput, "a.ts").rect();
    assert!(r.w > 560. && r.h > 300.);
    h.click_at((r.x + 72., r.y + 8.));
    h.compose("zhong");
    assert_eq!(h.app.0.file.page.marked, "zhong");
    h.type_text("中");
    h.shortcut(Shortcut::command('s'));
    let s = &h.app.0;
    assert!(s.file.save && s.file.doc.lines[0].contains("中") && s.composer.text().is_empty());
    h.shortcut(Shortcut::command('f'));
    let mut s = h.app.0;
    assert!(s.file.search.open);
    s.update(Msg::File(FileMsg::Query("1234".into())));
    let d = &s.file.doc;
    assert_eq!(d.range(d.sel.start(), d.sel.end()), "1234");
    escape(&mut s);
    escape(&mut s);
    assert!(s.file.closing && s.file.doc.dirty() && s.stage.stops.is_empty());
    escape(&mut s);
    assert!(!s.file.closing && s.file.doc.dirty());
    s.update(Msg::File(FileMsg::Quit));
    assert!(s.file.quitting && s.file.closing);
}
#[test]
#[cfg(unix)]
fn links_stay_inside_the_folder_through_parent_components_and_symlinks() {
    let dir = TempDir::new();
    let root = dir.path("work");
    fs::create_dir(&root).expect("work");
    fs::write(dir.path("work/a"), "a").expect("file");
    fs::write(dir.path("outside"), "b").expect("outside");
    symlink(dir.path("outside"), dir.path("work/alias")).expect("symlink");
    assert_eq!(local_file(&root, "a:12"), Some(dir.path("work/a")));
    for path in [
        "../outside",
        "alias",
        &dir.path("outside"),
        "file:///work/a",
        "missing",
        "a:",
        "a:bad",
    ] {
        assert!(local_file(&root, path).is_none() && !web(path))
    }
    assert!(web("https://example.org") && !web("javascript:alert(1)"));
}
#[test]
fn default_app_opens_only_saved_documents_and_refuses_runnable_files() {
    let dir = TempDir::new();
    fs::create_dir(dir.path("Example.app")).expect("app");
    assert_eq!(
        local_file(dir.root(), "Example.app"),
        Some(dir.path("Example.app"))
    );
    for suffix in [
        "app", "command", "sh", "EXE", "bat", "cmd", "msi", "pkg", "dmg", "ps1", "lnk", "desktop",
        "js",
    ] {
        let path = dir.path(&format!("test.{suffix}"));
        fs::write(&path, "test").expect("file");
        assert!(reveal_only(&path))
    }
    fs::write(dir.path("script.png"), "#!/bin/sh").expect("script");
    let path = dir.path("page.html");
    fs::write(&path, "<html>").expect("page");
    assert!(reveal_only(&dir.path("script.png")) && !reveal_only(&path));
    let mut s = sample();
    assert!(open_file(&mut s.file, dir.root(), "page.html:1"));
    s.file.doc.insert("a", None);
    s.update(Msg::File(FileMsg::DefaultApp));
    assert!(!s.notice.is_empty() && s.file.external.is_none() && !s.reading.pending);
    s.file.doc.history(false);
    s.update(Msg::File(FileMsg::DefaultApp));
    assert!(
        matches!(s.file.external,Some(Destination::DefaultApp(ref p)) if p=="page.html:1")
            && s.reading.pending
    );
    #[cfg(unix)]
    {
        let path = dir.path("image.png");
        fs::write(&path, []).expect("image");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o601)).expect("executable");
        assert!(reveal_only(&path));
    }
}
