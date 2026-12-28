use crate::*;
use cpui_test::{Harness, Setup};
use nimbeam_core::{Agent, EntryKind, Thread};

/// A window with some threads, the second one open.
pub fn sample() -> State {
    let mut s = State {
        installed: vec![Agent::Claude, Agent::Codex, Agent::OpenCode],
        ..State::default()
    };
    s.settings.agents = s.installed.clone();
    s.settings.prefs.theme = nimbeam_core::Theme::Light;
    s.setup.folder = "/work/parser".into();
    s.offer();
    s.front = true;
    s.now_ms = 1_798_300_000_000;
    for (id, title) in [
        (3, "Fix the parser"),
        (5, "Write the release notes"),
        (7, "Explain the cache"),
    ] {
        let mut t = Thread::new(id, title, s.setup.clone());
        t.push(
            EntryKind::Prompt,
            Agent::Claude,
            "Why does `load` read the file twice?\nLook at src/cache.rs.",
        );
        t.push(EntryKind::Step, Agent::Claude, "Read  src/cache.rs");
        t.push(EntryKind::Reply, Agent::Claude, "`load` reads the file **twice** because the first read only checks the size.\n\n1. Open the file once\n2. Keep the handle\n\n```rust\nfn load(path: &Path) -> Vec<u8> {\n    std::fs::read(path).unwrap_or_default() // one read\n}\n```\n\n| Case | Time |\n|---|---|\n| Before | 12 ms |\n| After | 6 ms |");
        s.stage.restore(t);
    }
    s.current = Some(5);
    s
}
pub fn window_of(s: State, w: f32, h: f32) -> Harness<Nimbeam> {
    let app = Nimbeam::new(s, None);
    let mut h = Harness::with(Setup::new().size(w, h).scale(2.), app);
    h.frame();
    h.frame();
    h
}
/// Writes the window as target/shots/NAME.png when that folder exists.
pub fn shot(h: &mut Harness<Nimbeam>, name: &str) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/shots");
    if std::path::Path::new(dir).is_dir() {
        write_png(h, &format!("{dir}/{name}.png")).expect("picture")
    }
}
#[test]
fn main_window() {
    for (name, theme, w, h) in [
        ("main", nimbeam_core::Theme::Light, 1080., 720.),
        ("main-dark-small", nimbeam_core::Theme::Dark, 760., 460.),
    ] {
        let mut s = sample();
        s.settings.prefs.theme = theme;
        let mut h = window_of(s, w, h);
        shot(&mut h, name)
    }
}

pub fn write_png(h: &cpui_test::Harness<impl cpui::App>, path: &str) -> std::io::Result<()> {
    use cpui::{Bitmap, ClipboardImage};
    let image = h.snapshot();
    let rgba: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|p| (p << 8 | 255).to_be_bytes())
        .collect();
    let bitmap = Bitmap::from_rgba(image.width, image.height, rgba).unwrap();
    std::fs::write(path, ClipboardImage::from_bitmap(&bitmap).unwrap().png())
}
pub fn audit(h: &mut cpui_test::Harness<impl cpui::App>) {
    use cpui::accesskit::{Action, ActionRequest, Node, Role::*, TreeId};
    use std::{collections::HashSet, time::Duration};
    let mut errors = Vec::new();
    h.leave();
    let tree = h.ctx.accessibility();
    let scale = tree
        .nodes
        .iter()
        .find_map(|(_, n)| n.transform())
        .unwrap()
        .as_coeffs()[0];
    let (w, height) = (
        h.snapshot().width as f64 / scale,
        h.snapshot().height as f64 / scale,
    );
    if (0..600).all(|_| h.advance(Duration::from_millis(17)).repaint) {
        errors.push(format!("idle repaint Window <root> [0, 0, {w}, {height}]"));
    }
    let clipped = |r: cpui::accesskit::Rect| {
        r.x0 < -0.5
            || r.y0 < -0.5
            || r.x1 > w + 0.5
            || r.y1 > height + 0.5
            || r.x1 <= r.x0
            || r.y1 <= r.y0
    };
    let describe = |n: &Node| {
        format!(
            "{:?} {:?} {:?}",
            n.role(),
            n.label().unwrap_or(""),
            n.bounds().unwrap()
        )
    };
    let mut stops = HashSet::new();
    let mut missed = HashSet::new();
    let mut unnamed = HashSet::new();
    let mut outside = HashSet::new();
    let mut checked = HashSet::new();
    h.ctx.inspect_focus(true);
    for _ in 0..200 {
        let tree = h.ctx.accessibility();
        for (id, n) in tree.nodes {
            let Some(r) = n.bounds() else { continue };
            let control = matches!(
                n.role(),
                Button
                    | CheckBox
                    | RadioButton
                    | Switch
                    | Link
                    | TextInput
                    | MultilineTextInput
                    | PasswordInput
                    | SpinButton
                    | Slider
                    | ComboBox
                    | MenuItem
                    | MenuItemCheckBox
                    | Tab
                    | TreeItem
                    | ListBoxOption
                    | ColumnHeader
            );
            if control && n.label().is_none_or(|s| s.trim().is_empty()) && unnamed.insert(id) {
                errors.push(format!("unnamed {}", describe(&n)));
            }
            if !clipped(r) {
                checked.insert(id);
            } else if id == tree.focus && missed.insert(id) {
                errors.push(format!("clipped focus {}", describe(&n)));
                checked.insert(id);
            } else if control {
                outside.insert(id);
            }
        }
        h.key(cpui::Key::Tab);
        if !stops.insert(h.ctx.focus_history().last().map(|f| f.id)) {
            break;
        }
    }
    h.ctx.inspect_focus(false);
    h.frame();
    for &id in outside.difference(&checked) {
        let request = ActionRequest {
            action: Action::Focus,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        };
        if !h.ctx.accessibility_action(request) {
            continue;
        }
        h.frame();
        if let Some(e) = h
            .focused()
            .filter(|e| e.id == id && clipped(e.node.bounds().unwrap()))
        {
            errors.push(format!("still clipped {}", describe(&e.node)));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
#[test]
fn a_prompt_is_typed_sent_and_queued() {
    let mut h = window_of(sample(), 1080., 720.);
    h.click(cpui_test::Role::MultilineTextInput, "Prompt");
    h.type_text("Fix it");
    h.frame();
    assert_eq!(h.app.s.composer.text(), "Fix it");
    h.key(cpui::Key::Enter);
    h.frame();
    assert_eq!(h.app.s.composer.text(), "");
    let t = &h.app.s.stage.threads[h.app.s.at().expect("thread")];
    assert_eq!(t.entries.last().map(|e| e.text.as_str()), Some("Fix it"));
    h.type_text("Then test it");
    h.key(cpui::Key::Enter);
    h.frame();
    let t = &h.app.s.stage.threads[h.app.s.at().expect("thread")];
    assert_eq!(t.queue.len(), 1);
    h.frame();
    shot(&mut h, "queued")
}
#[test]
fn menus_open_at_their_buttons() {
    for (button, name) in [
        ("Ask", "modes"),
        ("Model and effort", "models"),
        ("Claude", "agents"),
        ("Folder actions", "folder"),
    ] {
        let mut h = window_of(sample(), 1080., 720.);
        h.click(cpui_test::Role::Button, button);
        h.frame();
        h.settle();
        shot(&mut h, name);
        h.key(cpui::Key::Escape);
        h.frame();
        h.settle();
        assert!(
            h.find(cpui_test::Role::Button, "Close menu").is_none(),
            "{name}"
        );
    }
}
#[test]
fn services_are_listed_and_archiving_asks_before_it_stops_them() {
    use crate::terminal::{service::ServiceRow, tab::TabEnd};
    let mut s = sample();
    s.stage.available = vec![s.setup.lead()];
    let row = |id, command: &str, end| ServiceRow {
        thread: 5,
        id,
        command: command.into(),
        end,
    };
    s.services = vec![
        row(1, "npm run dev", None),
        row(
            2,
            "cargo watch -x 'run --bin server -- --port 8080 --verbose'",
            None,
        ),
        row(3, "npm run storybook", Some(TabEnd::Exited(1))),
    ];
    s.update(Msg::Meter(MeterMsg::Open(Meter::Services)));
    let mut h = window_of(s, 1080., 720.);
    audit(&mut h);
    shot(&mut h, "services");
    h.app.s.update(Msg::Archive(5));
    h.frame();
    h.settle();
    shot(&mut h, "services-archive");
    let archive = Confirmation::Archive(5);
    assert_eq!(h.app.s.page.confirm, Some(archive));
    assert!(h.app.s.stage.find(5).is_some());
    h.app
        .s
        .update(Msg::Preference(Preference::Confirm(archive)));
    assert!(h.app.s.stage.find(5).is_none());
}
#[test]
fn a_request_is_answered_over_the_transcript() {
    let mut s = sample();
    let seat = nimbeam_core::Seat {
        thread: 5,
        part: None,
        agent: Agent::Claude,
        account: 0,
    };
    s.stage.questions.push(nimbeam_core::Question {
        seat,
        ask: nimbeam_core::Ask {
            id: "a".into(),
            tool: "Bash".into(),
            detail: "cargo test --workspace\n\nRuns all tests of the workspace".into(),
            rules: "[]".into(),
            scope: "cargo test:*".into(),
            confirmation: "This session: cargo test:*".into(),
            ..Default::default()
        },
        confirming: false,
        changed_ns: None,
    });
    let mut h = window_of(s, 760., 460.);
    h.settle();
    shot(&mut h, "question");
    h.click(cpui_test::Role::Button, "Always allow");
    h.settle();
    shot(&mut h, "question-confirm");
    assert!(h.app.s.stage.questions[0].confirming);
}
#[test]
fn steps_score_and_faults_are_drawn() {
    use nimbeam_core::{Part, PartStatus, Tool, ToolDiff, ToolLog};
    let mut s = sample();
    let i = s.at().expect("thread");
    let t = &mut s.stage.threads[i];
    let mut log = ToolLog::default();
    for (text, command) in [
        ("Bash  cargo test", "cargo test"),
        ("Edit  src/lib.rs", ""),
        ("Grep  load", "rg load"),
    ] {
        let e = t.entries.len();
        t.push(EntryKind::Step, Agent::Claude, text);
        let mut call = Tool::default();
        call.command = command.into();
        call.done = true;
        call.output = "ok\nfinished".into();
        if command.is_empty() {
            call.output.clear();
            call.diffs.push(ToolDiff {
                path: "src/lib.rs".into(),
                before: "let a = 1;\nlet b = 2;\n".into(),
                after: "let a = 1;\nlet b = 3;\nlet c = 4;\n".into(),
            });
        }
        log.details.insert(e, call);
    }
    t.push(EntryKind::Score, Agent::Claude, "");
    for (title, status) in [
        ("Read the parser", PartStatus::Done),
        ("Write the tests", PartStatus::Playing),
        ("Check the result", PartStatus::Waiting),
    ] {
        t.score.push(Part {
            title: title.into(),
            status,
            prompt: "Do **this**".into(),
            activity: "Bash  cargo test".into(),
            cue: vec![0],
            ..Default::default()
        });
    }
    t.push(
        EntryKind::Fault,
        Agent::Claude,
        "The agent stopped, see https://example.org",
    );
    let id = t.id;
    s.stage.tools.insert(id, log);
    let mut h = window_of(s, 1080., 900.);
    h.click(cpui_test::Role::Button, "Expand 3 steps");
    h.frame();
    h.frame();
    h.click(cpui_test::Role::Button, "Expand Edit  src/lib.rs");
    h.frame();
    h.click(cpui_test::Role::Button, "Write the tests");
    h.frame();
    h.frame();
    shot(&mut h, "steps")
}

#[test]
fn a_repository_with_hooks_asks_for_trust() {
    let mut s = sample();
    s.git.untrusted = Some(nimbeam_core::Untrusted {
        root: "/work/parser".into(),
        items: vec![
            "core.fsmonitor = ./watch.sh".into(),
            "hooks/pre-commit".into(),
        ],
        fingerprint: 7,
    });
    let mut h = window_of(s, 760., 460.);
    h.settle();
    shot(&mut h, "trust");
    audit(&mut h);
    h.click(cpui_test::Role::Button, "Cancel");
    h.settle();
    assert!(h.app.s.git.untrusted.is_none());
    assert_eq!(h.app.s.git.declined, [("/work/parser".to_owned(), 7)]);
}

#[test]
fn every_form_of_markdown_is_drawn_and_comes_to_rest() {
    let text = "# Heading one\n\nA paragraph with **bold**, *italic*, ***both***, ~~gone~~ and `inline code` next to a [link](https://example.org) and 中文 **粗体** 混排 `代码` that goes on for long enough to **wrap over the end of the line in bold** and further.\nA second line.[^1]\n\n## Heading two\n\n- First\n  - Nested with `code`\n    1. Deeper\n- Second item\n\n- [x] Finished\n- [ ] Still open\n\n### Heading three\n\n> A quote with **weight**\n> > and one inside\n\n> [!WARNING]\n> Mind the gap\n\n| Left | Centre | Right |\n|:--|:-:|--:|\n| a | b | 12 |\n| `x` | **y** | 1 |\n\n```ts\nconst a = `one ${b}`; // two\nfunction go(x: number): string { return \"a\" }\n```\n\n$$\nx^2 + y^2\n$$\n\n[^1]: The note";
    for (theme, name) in [
        (nimbeam_core::Theme::Light, "md-light"),
        (nimbeam_core::Theme::Dark, "md-dark"),
    ] {
        let mut s = sample();
        s.settings.prefs.theme = theme;
        let t = s.stage.threads.iter_mut().find(|t| t.id == 5).unwrap();
        t.entries.clear();
        t.push(EntryKind::Reply, Agent::Claude, text);
        let mut h = window_of(s, 1000., 1240.);
        h.settle();
        shot(&mut h, name);
        audit(&mut h);
    }
}

#[test]
fn a_result_of_the_search_opens_at_its_entry() {
    for (text, wanted) in [("line 12 of", 12), ("nothing like it", 7)] {
        let mut s = sample();
        let t = s.stage.threads.iter_mut().find(|t| t.id == 7).unwrap();
        t.entries.clear();
        for k in 0..60 {
            let body = format!("line {k} of the talk\n\nline 12 of all");
            t.push(EntryKind::Reply, Agent::Claude, body)
        }
        let mut h = window_of(s, 1000., 500.);
        let msg = crate::SearchMsg::Find(7, wanted, text.into());
        h.app.s.timeline.search.open = true;
        h.app.s.update(crate::Msg::Search(msg));
        h.frame();
        h.settle();
        let name = format!("line {wanted} of the talk");
        assert!(h.find(cpui_test::Role::Label, &name).is_some(), "{text}");
    }
}
