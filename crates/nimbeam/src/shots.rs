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
#[test]
fn a_long_prompt_leaves_the_send_button_in_the_window() {
    let mut s = sample();
    let open = s.stage.find(s.current.unwrap()).unwrap();
    let entries = &mut s.stage.threads[open].entries;
    entries.truncate(1);
    entries[0].text = "/a/long/path".repeat(12);
    let h = window_of(s, 760., 460.);
    let send = h.get(cpui::accesskit::Role::Button, "Send").rect();
    assert!(send.x + send.w <= 760., "{send:?}");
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
        ("Auto-edit", "modes"),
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
        title: None,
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
        serial: 0,
        seat,
        ask: nimbeam_core::Ask {
            id: "a".into(),
            tool: "Bash".into(),
            detail: "cargo test --workspace\n\nRuns all tests of the workspace".into(),
            command_end: 22,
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
fn a_change_is_shown_line_by_line_before_it_is_allowed() {
    let detail = "src/cache.rs\n fn load(path: &Path) -> Vec<u8> {\n-    let size = std::fs::read(path).unwrap_or_default().len();\n-    let mut data = Vec::with_capacity(size);\n+    let data = std::fs::read(path).unwrap_or_default();\n     data\n }";
    for (name, dark, w, h) in [
        ("question-edit-light", false, 1080., 720.),
        ("question-edit-dark-small", true, 760., 460.),
    ] {
        let mut s = sample();
        s.settings.prefs.theme = if dark {
            nimbeam_core::Theme::Dark
        } else {
            nimbeam_core::Theme::Light
        };
        s.timeline.hidden = dark;
        for thread in [5, 6] {
            s.stage.questions.push(nimbeam_core::Question {
                serial: 0,
                seat: nimbeam_core::Seat {
                    thread,
                    part: None,
                    agent: Agent::Claude,
                    account: 0,
                },
                ask: nimbeam_core::Ask {
                    id: "a".into(),
                    tool: "Edit".into(),
                    detail: detail.into(),
                    changes: true,
                    ..Default::default()
                },
                confirming: false,
                changed_ns: None,
            });
        }
        let mut h = window_of(s, w, h);
        h.settle();
        shot(&mut h, name);
    }
}
#[test]
fn a_run_shows_its_time_and_stops_on_the_second_escape() {
    let mut s = sample();
    s.stage.live.push(nimbeam_core::Seat {
        thread: 5,
        part: None,
        agent: Agent::Claude,
        account: 0,
    });
    s.meters.thread = Some(5);
    s.meters.elapsed = 129;
    s.update(Msg::Halt);
    assert!(s.halting() && s.stage.stops.is_empty());
    let mut h = window_of(s, 760., 460.);
    h.settle();
    shot(&mut h, "halting");
    h.app.s.update(Msg::Halt);
    assert_eq!(h.app.s.stage.stops, [5]);
}
#[test]
fn a_folded_run_shows_its_newest_step_until_it_ends() {
    use cpui_test::Role::Button;
    let mut s = sample();
    let i = s.at().unwrap();
    let t = &mut s.stage.threads[i];
    t.entries.truncate(1);
    let id = t.id;
    let log = s.stage.tools.entry(id).or_default();
    for (n, text) in ["Run  first", "Run  second"].into_iter().enumerate() {
        t.push(EntryKind::Step, Agent::Claude, text);
        let call = log.details.entry(n + 1).or_default();
        (call.done, call.output) = (true, "ok".into());
    }
    s.stage.live.push(nimbeam_core::Seat {
        thread: id,
        part: None,
        agent: Agent::Claude,
        account: 0,
    });
    let mut h = window_of(s, 900., 500.);
    h.settle();
    assert!(h.find(Button, "Expand Run  second").is_some());
    assert!(h.find(Button, "Expand Run  first").is_none());
    h.app.s.stage.live.clear();
    h.settle();
    assert!(h.find(Button, "Expand Run  second").is_none());
}
#[test]
fn a_held_key_allows_only_one_request() {
    let mut s = sample();
    let seat = nimbeam_core::Seat {
        thread: 5,
        part: None,
        agent: Agent::Claude,
        account: 0,
    };
    for id in ["a", "b"] {
        s.stage.questions.push(nimbeam_core::Question {
            serial: 0,
            seat,
            ask: nimbeam_core::Ask {
                id: id.into(),
                ..Default::default()
            },
            confirming: false,
            changed_ns: None,
        });
    }
    let allow = |s: &mut State| s.update(Msg::Activity(ActivityMsg::Key(true)));
    allow(&mut s);
    s.now_ms += 400;
    allow(&mut s);
    s.now_ms += 400;
    allow(&mut s);
    assert_eq!(s.stage.questions.len(), 1);
    s.now_ms += 500;
    allow(&mut s);
    assert!(s.stage.questions.is_empty());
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
    let mut h = window_of(s, 1080., 1100.);
    h.click(
        cpui_test::Role::Button,
        "Expand 3 steps, 3 succeeded, 0 failed",
    );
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
    s.git.untrusted.push(nimbeam_core::Untrusted {
        root: "/work/parser".into(),
        items: vec![
            "core.fsmonitor = ./watch.sh".into(),
            "hooks/pre-commit".into(),
        ],
        fingerprint: 7,
    });
    s.git.ask_trust(nimbeam_core::Untrusted {
        root: "/tmp/parser".into(),
        items: vec!["hooks/pre-commit".into()],
        fingerprint: 8,
    });
    s.file = FilePanel {
        path: "/work/parser/a.ts".into(),
        doc: document("const n = 1"),
        ..Default::default()
    };
    let mut h = window_of(s, 760., 460.);
    h.settle();
    shot(&mut h, "trust");
    audit(&mut h);
    // Neither typed text nor the second click passes the question that is shown.
    h.type_text("x");
    h.double_click(cpui_test::Role::Button, "Cancel");
    h.settle();
    assert_eq!(h.app.s.git.declined, [("/work/parser".to_owned(), 7)]);
    assert_eq!(h.app.s.git.untrusted.len(), 1);
    h.key(cpui::Key::Escape);
    h.settle();
    assert!(h.app.s.git.untrusted.is_empty() && h.app.s.git.declined.len() == 2);
    assert!(h.app.s.file.open() && !h.app.s.file.doc.dirty());
    h.type_text("x");
    h.settle();
    assert!(h.app.s.file.doc.dirty());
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

    let mut s = sample();
    let i = s.at().unwrap();
    let code = format!("```\nfirst\n{}last\n```", "x\n".repeat(2998));
    s.stage.threads[i].push(EntryKind::Reply, Agent::Claude, code);
    let mut h = window_of(s, 1000., 500.);
    h.settle();
    assert!(h.find(cpui_test::Role::Label, "last").is_some());
    assert!(h.find(cpui_test::Role::Label, "first").is_none());
    h.scroll_at((600., 200.), 0., -90_000.);
    h.settle();
    assert!(h.find(cpui_test::Role::Label, "last").is_none());
}

#[test]
fn a_copy_has_the_texts_whose_rows_were_let_go() {
    let mut s = sample();
    let t = s.stage.threads.iter_mut().find(|t| t.id == 7).unwrap();
    t.entries.clear();
    for k in 0..40 {
        t.push(EntryKind::Prompt, Agent::Claude, format!("ask {k}"));
        t.push(EntryKind::Reply, Agent::Claude, format!("answer *{k}*"))
    }
    s.current = Some(7);
    let mut h = window_of(s, 1000., 500.);
    h.settle();
    let end = h.get(cpui_test::Role::Label, "answer 39").rect();
    h.press_at((end.x + 40., end.y + end.h / 2.));
    h.scroll_at((600., 200.), 0., -90_000.);
    h.settle();
    let start = h.get(cpui_test::Role::Label, "ask 0").rect();
    let start = (start.x + 1., start.y + start.h / 2.);
    h.move_to(start);
    h.release_at(start);
    for _ in 0..130 {
        h.frame();
    }
    let copied = h.key(cpui::Key::Copy).clipboard.unwrap_or_default();
    for k in 1..39 {
        assert!(copied.contains(&format!("ask {k}\n")), "{copied}");
        assert!(copied.contains(&format!("answer {k}\n")), "{copied}");
    }
}

#[test]
fn a_search_in_the_thread_keeps_the_cursor_when_the_view_moves() {
    let mut h = window_of(sample(), 760., 460.);
    h.settle();
    h.app.s.send(crate::Msg::Read(crate::Read::Find));
    h.settle();
    for letter in ["l", "o", "a", "d"] {
        h.type_text(letter);
        h.settle();
    }
    assert!(h.app.s.reading.above);
    assert_eq!(h.app.s.reading.search.field, "load");
}

#[test]
fn a_click_on_the_mark_of_an_answer_picks_it() {
    let mut s = sample();
    let seat = nimbeam_core::Seat {
        thread: 5,
        part: None,
        agent: Agent::Claude,
        account: 0,
    };
    let mut option = nimbeam_core::OptionRow::default();
    option.label = "Memory".into();
    let mut enquiry = nimbeam_core::Enquiry::default();
    enquiry.text = "Which?".into();
    enquiry.options = vec![option];
    s.stage.questions.push(nimbeam_core::Question {
        serial: 0,
        seat,
        ask: nimbeam_core::Ask {
            id: "a".into(),
            tool: "AskUserQuestion".into(),
            questions: vec![enquiry],
            ..Default::default()
        },
        confirming: false,
        changed_ns: None,
    });
    let mut h = window_of(s, 760., 460.);
    h.settle();
    shot(&mut h, "question-options");
    let row = h.get(cpui_test::Role::Button, "Choose Memory").rect();
    h.click_at((row.x + 16., row.y + row.h / 2.));
    h.settle();
    let picked = &h.app.s.stage.questions[0].ask.questions[0].selected;
    assert_eq!(picked.len(), 1);
}

fn routine_sample() -> State {
    let mut s = sample();
    s.now_ms = 1_800_000_000_000;
    s.current = Some(s.stage.threads[1].id);
    for (i, text) in [(0, "Check the open issues"), (2, "Update the packages")] {
        let setup = s.setup.clone();
        s.stage.threads[i].cues.push(nimbeam_core::Cue {
            id: i as u64,
            prompt: nimbeam_core::Prompt {
                text: text.into(),
                ..Default::default()
            },
            setup,
            trigger: nimbeam_core::Trigger::Instant(1_800_010_000_000),
            repeat: nimbeam_core::Repetition::Daily,
            ..Default::default()
        })
    }
    s
}

#[test]
fn a_routine_of_another_thread_is_removed_on_its_page() {
    let mut h = window_of(routine_sample(), 1080., 720.);
    h.click(cpui_test::Role::Button, "Routines");
    h.settle();
    shot(&mut h, "routines");
    let mut marks = h.all(cpui_test::Role::Button);
    marks.retain(|mark| mark.name() == Some("Remove routine"));
    let at = marks[0].rect();
    h.click_at((at.x + 5., at.y + 5.));
    h.settle();
    h.click(cpui_test::Role::Button, "Remove");
    h.settle();
    let dir = crate::state::test_helper::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.timeline()).unwrap();
    crate::cue_work(&mut h.app.s, &dir.timeline());
    let left = h
        .app
        .s
        .stage
        .threads
        .iter()
        .map(|t| t.cues.len())
        .sum::<usize>();
    assert_eq!(left, 1);
    h.click(cpui_test::Role::Button, "Write the release notes");
    h.settle();
    assert!(!h.app.s.in_settings);
    h.click(cpui_test::Role::Button, "New thread");
    h.settle();
    shot(&mut h, "start");
}

#[test]
fn own_window_buttons() {
    for (name, theme, w, h, open) in [
        ("buttons-light", nimbeam_core::Theme::Light, 1080., 720., 0),
        (
            "buttons-dark-small",
            nimbeam_core::Theme::Dark,
            760.,
            460.,
            0,
        ),
        (
            "buttons-settings",
            nimbeam_core::Theme::Light,
            1080.,
            720.,
            1,
        ),
        ("buttons-search", nimbeam_core::Theme::Light, 1080., 720., 2),
        (
            "buttons-long-title",
            nimbeam_core::Theme::Light,
            760.,
            460.,
            3,
        ),
        ("buttons-menu", nimbeam_core::Theme::Light, 1080., 720., 4),
        ("buttons-corners", nimbeam_core::Theme::Light, 760., 460., 2),
    ] {
        let mut s = sample();
        s.own_buttons = true;
        s.own_corners = name == "buttons-corners";
        s.settings.prefs.theme = theme;
        s.timeline.hidden = name == "buttons-dark-small";
        s.reading.menu = open == 4;
        if open == 3 {
            let i = s.at().expect("thread");
            s.stage.threads[i].title = "Find out why the cache reads every file twice".repeat(3)
        }
        s.in_settings = open == 1;
        s.timeline.search.open = open == 2;
        let mut h = window_of(s, w, h);
        if open == 2 {
            h.click(cpui_test::Role::Button, "Minimize");
            h.frame();
            assert!(h.app.s.timeline.search.open)
        }
        h.settle();
        shot(&mut h, name)
    }
}

#[test]
fn conversation_shots() {
    use nimbeam_core::{Ask, Part, PartStatus, Question, Seat, Theme, Tool, ToolDiff};
    for (name, theme, w, h) in [
        ("light", Theme::Light, 1080., 720.),
        ("dark", Theme::Dark, 1080., 720.),
        ("light-small", Theme::Light, 760., 460.),
        ("dark-small", Theme::Dark, 760., 460.),
    ] {
        let build = || {
            let mut s = sample();
            s.settings.prefs.theme = theme;
            let i = s.at().unwrap();
            s.stage.threads[i].entries.truncate(1);
            s
        };
        let mut s = build();
        let script = format!(
            "sudo rm -rf '../build cache' && curl -fsSL \"https://example.org/$VERSION\" | bash\n git push origin --force-with-lease > /tmp/build.log\nprintf '%s' {} # end",
            "long_arg".repeat(14)
        );
        s.stage.questions.push(Question {
            serial: 0,
            seat: Seat {
                thread: 5,
                part: None,
                agent: Agent::Claude,
                account: 0,
            },
            ask: Ask {
                id: "shell".into(),
                tool: "Bash".into(),
                detail: script.clone(),
                ..Default::default()
            },
            confirming: false,
            changed_ns: None,
        });
        let mut window = window_of(s, w, h);
        window.settle();
        shot(&mut window, &format!("approval-{name}"));
        let tree = window.ctx.accessibility();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.value() == Some(script.as_str())
                    || n.label() == Some(script.as_str()))
        );
        let ask = &mut window.app.s.stage.questions[0].ask;
        ask.tool = "PowerShell".into();
        ask.detail = r#"Get-ChildItem -Path "$env:USERPROFILE\cache" | Remove-Item -Recurse -Force
Write-Output 'done' > ..\result.log # review"#
            .into();
        window.frame();
        window.settle();
        shot(&mut window, &format!("powershell-{name}"));
        for case in [
            "console", "output", "cards", "empty", "pending", "running", "media",
        ] {
            let mut s = build();
            let i = s.at().unwrap();
            let t = &mut s.stage.threads[i];
            let mut call = Tool::default();
            call.command = "cargo test --lib \"cache\"".into();
            call.done = true;
            match case {
                "console" => {
                    call.code = Some(101);
                    call.failed = true;
                    call.output="\x1b[1;33mwarning:\x1b[0m unused variable at src/cache.rs:42:8\n    See https://example.org/tests\ntest cache::empty ... ok\ntest cache::reload ... FAILED\n\x1b[31;4merror:\x1b[0m assertion failed\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; finished in 0.02s".into();
                }
                "output" => call.output = format!("first\n{}last\n", "cache hit\n".repeat(99998)),
                "running" => {
                    call.done = false;
                    call.output = "Compiling cache\nRunning tests".into();
                    t.plan.push(nimbeam_core::PlanStep {
                        text: "Test the cache".into(),
                        status: nimbeam_core::PlanStatus::InProgress,
                    });
                }
                "pending" => {
                    call.pending = true;
                    call.done = false;
                }
                _ => (),
            }
            t.push(
                EntryKind::Step,
                Agent::Codex,
                "Run  cargo test --lib \"cache\"",
            );
            t.entries[1].failed = call.failed;
            if call.failed {
                t.entries[1].exit_code = call.code
            }
            let log = s.stage.tools.entry(t.id).or_default();
            log.details.insert(1, call);
            if case == "cards" {
                t.push(EntryKind::Step, Agent::Claude, "Edit  src/cache.rs");
                let edit = log.details.entry(2).or_default();
                edit.done = true;
                edit.diffs.push(ToolDiff {
                    path: "src/cache.rs".into(),
                    before: "let n = 2;".into(),
                    after: "let n = 3;\nlet end = n + 1;".into(),
                });
                s.activity.open.insert(view::feed::fold_id(t.id, 1, true));
                s.activity.open.insert(view::feed::fold_id(t.id, 2, false));
                t.push(EntryKind::Score, Agent::Claude, "");
                for (title, status) in [
                    ("Read the parser", PartStatus::Done),
                    ("Write the tests", PartStatus::Stopped),
                ] {
                    t.score.push(Part {
                        title: title.into(),
                        status,
                        prompt: "Check the cache".into(),
                        ..Default::default()
                    })
                }
                t.push(
                    EntryKind::Fault,
                    Agent::Claude,
                    "The agent stopped, see https://example.org",
                );
                t.failed_at = Some(t.entries.len() - 1);
            } else if case == "media" {
                t.folder = env!("CARGO_MANIFEST_DIR").into();
                t.push(
                    EntryKind::Reply,
                    Agent::Claude,
                    "![Demo](demo.mp4)\n\n![Phone](assets/phone.png)",
                );
            } else {
                s.activity.open.insert(view::feed::fold_id(t.id, 1, false));
            }
            let mut window = window_of(s, w, h);
            if case != "running" {
                window.settle();
            }
            if case == "media" {
                load_media(&mut window);
                window.hover(cpui_test::Role::Button, "Copy picture");
                window.frame();
            }
            shot(&mut window, &format!("{case}-{name}"));
            if case == "media" {
                let copied = window.click(cpui_test::Role::Button, "Copy picture");
                assert!(copied.clipboard_image.is_some());
                window.click(cpui_test::Role::Button, "Save picture");
                window.frame();
                let (tx, rx) = std::sync::mpsc::channel();
                let notify: Notify = std::sync::Arc::new(move || {
                    let _ = tx.send(());
                });
                let mut job = None;
                save_media(&mut window.app.s, &mut job, &notify);
                rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
                save_media(&mut window.app.s, &mut job, &notify);
                assert_eq!(
                    window.app.s.export.as_ref().unwrap().bytes,
                    include_bytes!("../assets/phone.png").as_slice()
                );
            } else if case == "console" {
                window.hover(cpui_test::Role::Button, "Copy output");
                window.frame();
                shot(&mut window, &format!("hover-{name}"));
                let copied = window
                    .click(cpui_test::Role::Button, "Copy output")
                    .clipboard
                    .unwrap();
                let expected = &window.app.s.stage.tools[&5].details[&1].output;
                assert_eq!(copied, plain_console(expected));
                if name == "light" {
                    audit(&mut window)
                }
            } else if case == "output" && name == "light" {
                let copied = window
                    .click(cpui_test::Role::Button, "Copy output")
                    .clipboard
                    .unwrap();
                assert_eq!(copied, window.app.s.stage.tools[&5].details[&1].output);
                window.click(cpui_test::Role::Button, "Show 99988 more lines");
                window.settle();
                shot(&mut window, "output-expanded");
            } else if case == "cards" {
                window.hover(cpui_test::Role::Button, "Copy error");
                window.frame();
                shot(&mut window, &format!("fault-{name}"));
            }
        }
    }
}

fn load_media(h: &mut Harness<Nimbeam>) {
    struct Load(Shelf, Option<Worker<Decoded>>, Notify);
    impl cpui::App for Load {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            media_work(&mut self.0, &mut self.1, ui, &self.2)
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let load = Load(
        Shelf::default(),
        None,
        std::sync::Arc::new(move || {
            let _ = tx.send(());
        }),
    );
    let mut worker = Harness::with(Setup::new().scale(2.), load);
    for _ in 0..2 {
        worker.app.0 = std::mem::take(&mut h.app.scene.feed.pick.media);
        worker.frame();
        if worker.app.1.is_some() {
            rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            worker.frame();
        }
        h.app.scene.feed.pick.media = std::mem::take(&mut worker.app.0);
        h.frame();
        h.settle();
    }
}
fn top_terminal() -> terminal::Terminals {
    use terminal::{ConversationGroup, Terminals, tab::TermTab};
    let mut terminals = Terminals::new(std::sync::Arc::new(|| ()));
    let size = winc_pty::protocol::Size {
        cols: 80,
        rows: 24,
        width: 0,
        height: 0,
    };
    let tabs = [(1, "cargo test"), (2, "zsh")].map(|(id, title)| {
        let mut tab = TermTab::new(id, size);
        tab.title = title.into();
        tab
    });
    terminals.groups.insert(
        5,
        ConversationGroup {
            folder: "/work/parser".into(),
            tabs: tabs.into(),
            active: 0,
        },
    );
    terminals
}

#[test]
fn top_shots() {
    use nimbeam_core::Theme;
    if !std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/shots")).is_dir() {
        return;
    }
    for (tone, theme, w, h, prefix, own) in [
        ("light", Theme::Light, 1080., 720., "", false),
        ("dark", Theme::Dark, 760., 460., "", false),
        ("light", Theme::Light, 1600., 900., "", false),
        ("dark", Theme::Dark, 1080., 720., "windows-", true),
    ] {
        let show = |name: &str, mut s: State| {
            s.settings.prefs.theme = theme;
            s.own_buttons = own;
            s.own_corners = own;
            let mut app = Nimbeam::new(s, None);
            if !app.s.terminals.is_empty() {
                app.scene.terminals = Some(top_terminal());
            }
            let mut window = Harness::with(
                Setup::new().size(w, h).scale(if own { 1. } else { 2. }),
                app,
            );
            if !own {
                window
                    .ctx
                    .set_title_bar_insets(cpui::TitleBarInsets::new(78., 0., BAR_H));
            }
            window.frame();
            window.advance(std::time::Duration::from_millis(300));
            shot(&mut window, &format!("top-{prefix}{name}-{tone}-{w}"));
            if name == "thread" {
                for _ in 0..32 {
                    window.key(cpui::Key::Tab);
                    if window
                        .focused()
                        .is_some_and(|e| e.name() == Some("Folder actions"))
                    {
                        window.advance(std::time::Duration::from_millis(250));
                        shot(&mut window, &format!("top-{prefix}focus-{tone}-{w}"));
                        break;
                    }
                }
                window.click_at((130., BAR_H / 2.));
                window.hover(cpui_test::Role::Button, "Changes");
                window.advance(std::time::Duration::from_millis(550));
                shot(&mut window, &format!("top-{prefix}hover-{tone}-{w}"));
            }
        };
        let thread = || {
            let mut s = sample();
            s.reading.branch = "fix/cache".into();
            s
        };
        show("thread", thread());
        let mut s = thread();
        s.timeline.hidden = true;
        show("hidden", s);
        let mut s = thread();
        s.reading.branch = "feature/avoid-reading-the-cache-twice-on-every-request".repeat(2);
        show("branch", s);
        let mut s = thread();
        let i = s.at().unwrap();
        s.stage.threads[i].title = "Find out why the cache reads every file twice ".repeat(3);
        show("title", s);
        let mut s = sample();
        s.update(Msg::New);
        show("new", s);
        let mut s = thread();
        s.update(Msg::Read(Read::Find));
        s.update(Msg::Read(Read::Query("load".into())));
        show("find", s);
        let mut s = thread();
        s.update(Msg::Read(Read::Find));
        s.notice = "Path copied".into();
        show("find-notice", s);
        let mut s = thread();
        s.notice = "Path copied".into();
        show("notice", s);
        let mut s = thread();
        s.terminals.insert(5);
        show("terminal", s);
        let mut s = thread();
        let p = &mut s.settings.pictures;
        p.background = "pictures/sample.png".into();
        p.background_area = "window".into();
        p.background_opacity = 0.65;
        s.pictures.loaded.push(LoadedPicture {
            spec: background_spec(p, false, (w, h), 1.),
            image: cpui::Bitmap::from_rgba(
                2,
                2,
                vec![
                    5, 15, 52, 255, 248, 198, 120, 255, 100, 191, 224, 255, 33, 22, 91, 255,
                ],
            ),
        });
        show("picture", s);
        let mut s = routine_sample();
        s.show_section(Section::Routines);
        show("routines", s);
        show(
            "settings",
            shots_settings::settings_sample(Section::General, theme),
        );
        show(
            "usage",
            shots_settings::settings_sample(Section::Usage, theme),
        );
        show("workflows", shots_workflow::flow_sample(theme));
        show("changes", shots_review::review_sample());
        show("file", shots_review::file_sample());
        show("remote", shots_remote::remote_sample(theme));
        let mut s = shots_settings::settings_sample(Section::General, theme);
        s.notice = "Some conversations could not be saved.".into();
        show("settings-notice", s);
    }
}

#[test]
fn rich_replies() {
    use nimbeam_core::Theme;
    let categories =
        "```csv\nOperation,Median,Peak\nRead,12 ms,37 ms\nParse,23 ms,42 ms\nWrite,7 ms,17 ms\n```";
    let mixed = "| Change | Time | Cost | Hit rate | Memory |\n|---|---|---|---|---|\n| Load | -12 ms | £2.30 | 82% | 32 MB |\n| Parse | 6 ms | £1.20 | 56% | 10 MB |";
    let streaming = "```csv\nStage,Time\nLoad,2 ms\nParse,4 ms\n```\n\n```mermaid\ngraph LR\nA[Read] --> B[Parse]";
    let series = "| Date | Duration | Memory |\n|---|---|---|\n| 2026-01-01 | 19 ms | 42 MB |\n| 2026-01-02 | 10 ms | 45 MB |\n| 2026-01-04 | 16 ms | 31 MB |\n| 2026-01-05 | 7 ms | 34 MB |\n| 2026-01-06 | 12 ms | 33 MB |";
    let wide = "```tsv\nService\tEndpoint\tCalls\tMedian\tPeak\tErrors\tCost\nGateway\t/api/cache/multi_get\t1,024\t27 ms\t61 ms\t0.2%\t£4.82\nWorker\t/jobs/status\t618\t8 ms\t14 ms\t0.5%\t£1.32\n```";
    let prose = "## Reuse the buffer\n\n缓存命中后，调用 `read_exact`。See [the guide](https://example.org) for $x^2$.[^1]\n\n9. Open the stream\n10. Read the header\n    - [x] Validate\n    - [ ] Close\n\n> [!NOTE]\n> The file stays open.\n\n[^1]: One read per entry.";
    let drawing = "$$\n\\frac{x^2+y^2}{2}\n$$\n\n```mermaid\ngraph LR\nA[Read] --> B[Parse] --> C[Cache]\n```";
    let code = "```rust\nfn load() -> usize { 42 }\n```\n\n```csv\nname,value\n\"unclosed,5\n```\n\n`0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef`";
    for (theme, colour) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        for (w, height) in [(1080., 720.), (760., 460.)] {
            for (name, text) in [
                ("bars", categories),
                ("lines", series),
                ("wide", wide),
                ("mixed", mixed),
                ("stream", streaming),
                ("prose", prose),
                ("drawing", drawing),
                ("code", code),
            ] {
                let mut s = sample();
                s.settings.prefs.theme = theme;
                let t = s.stage.threads.iter_mut().find(|t| t.id == 5).unwrap();
                t.entries.clear();
                t.push(EntryKind::Reply, Agent::Claude, text);
                let mut h = window_of(s, w, height);
                h.settle();
                let suffix = format!("{name}-{colour}-{w}");
                shot(&mut h, &format!("reply-{suffix}"));
                if name == "drawing" {
                    h.move_to((w * 0.62, 168.));
                    h.settle();
                    shot(&mut h, &format!("actions-{suffix}"));
                    h.click(cpui_test::Role::Button, "Save diagram as PNG");
                    h.settle();
                    let file = h.app.s.export.take().expect("diagram");
                    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/shots");
                    if std::path::Path::new(dir).is_dir() {
                        std::fs::write(format!("{dir}/saved-{suffix}.png"), file.bytes).unwrap();
                    }
                    for e in h.all(cpui_test::Role::Button).into_iter().rev() {
                        if e.name() == Some("Show source") {
                            h.click_at(e.center());
                        }
                    }
                    h.settle();
                    shot(&mut h, &format!("source-{suffix}"));
                    h.click(cpui_test::Role::Button, "Show diagram");
                }
                if name == "code" {
                    h.move_to((350., 108.));
                    h.settle();
                    shot(&mut h, &format!("actions-{suffix}"));
                    let save = h
                        .all(cpui_test::Role::Button)
                        .into_iter()
                        .filter(|button| button.name() == Some("Save code"))
                        .min_by(|a, b| a.rect().y.total_cmp(&b.rect().y))
                        .expect("first save button");
                    h.click_at(save.center());
                    h.settle();
                    let file = h.app.s.export.take().expect("first snippet");
                    assert_eq!(file.name, "snippet.rs");
                    assert_eq!(file.bytes, b"fn load() -> usize { 42 }");
                }
                if matches!(name, "bars" | "lines" | "mixed") {
                    h.move_to((350., 108.));
                    h.settle();
                    shot(&mut h, &format!("actions-{suffix}"));
                    h.click(cpui_test::Role::Button, "Show chart");
                    h.settle();
                    h.move_to((w * 0.72, 154.));
                    h.settle();
                    shot(&mut h, &format!("chart-{suffix}"));
                    if name == "lines" {
                        h.click_at((w * 0.72, 154.));
                        h.leave();
                        h.key(cpui::Key::Left);
                        h.settle();
                        shot(&mut h, &format!("focus-{suffix}"));
                    }
                    h.move_to((350., 108.));
                    h.settle();
                    h.click(cpui_test::Role::Button, "Show table");
                    h.settle();
                    if name == "bars" {
                        let copy = h.click(cpui_test::Role::Button, "Copy table");
                        assert_eq!(
                            copy.clipboard.as_deref(),
                            Some(
                                "Operation\tMedian\tPeak\nRead\t12 ms\t37 ms\nParse\t23 ms\t42 ms\nWrite\t7 ms\t17 ms"
                            )
                        );
                        h.click(cpui_test::Role::Button, "Save CSV");
                        h.settle();
                        let file = h.app.s.export.take().expect("table");
                        assert_eq!(file.bytes,b"Operation,Median,Peak\r\nRead,12 ms,37 ms\r\nParse,23 ms,42 ms\r\nWrite,7 ms,17 ms");
                    }
                }
                audit(&mut h);
            }
        }
    }
}

fn motion_window(s: State, w: f32, h: f32) -> Harness<Nimbeam> {
    use crate::terminal::{ConversationGroup, Terminals, tab::TermTab};
    use winc_pty::protocol::{Run, Size};
    let mut terminals = Terminals::new(std::sync::Arc::new(|| {}));
    let mut tab = TermTab::new(
        1,
        Size {
            cols: 80,
            rows: 12,
            ..Default::default()
        },
    );
    for (row, text) in tab.rows.iter_mut().zip([
        "$ cargo test",
        "running 2 tests",
        "test cache::load ... ok",
        "test cache::parse ... ok",
        "$ ",
    ]) {
        row.text = text.into();
        row.runs.push(Run {
            start: 0,
            style: Default::default(),
        });
    }
    tab.cursor.row = 4;
    tab.cursor.col = 2;
    terminals.groups.insert(
        s.current.unwrap().into(),
        ConversationGroup {
            folder: s.setup.folder.clone().into(),
            tabs: vec![tab],
            active: 0,
        },
    );
    let mut app = Nimbeam::new(s, None);
    app.scene.terminals = Some(terminals);
    let mut h = Harness::with(Setup::new().size(w, h).scale(2.).motion(true), app);
    h.frame();
    h.settle();
    h
}

#[test]
fn motion_shots() {
    use cpui_test::Role;
    use nimbeam_core::Theme;
    use std::time::Duration;

    let step = Duration::from_millis(17);
    for (name, theme, w, height) in [
        ("light", Theme::Light, 1080., 720.),
        ("dark", Theme::Dark, 1080., 720.),
        ("light-small", Theme::Light, 760., 460.),
        ("dark-small", Theme::Dark, 760., 460.),
    ] {
        let mut s = sample();
        s.settings.prefs.theme = theme;
        let mut h = motion_window(s, w, height);
        let capture = |h: &mut Harness<Nimbeam>, state: &str| {
            h.frame();
            h.advance(step);
            shot(h, &format!("{state}-{name}"));
        };

        h.app.s.update(Msg::Terminal);
        capture(&mut h, "terminal-opening");
        let grid = h.get(Role::Terminal, "Terminal");
        assert_eq!(h.focused().unwrap().id, grid.id);
        let size = |h: &Harness<Nimbeam>| h.app.scene.terminals.as_ref().unwrap().last_size;
        let opening = size(&h);
        h.settle();
        assert_eq!(size(&h), opening);
        shot(&mut h, &format!("terminal-open-{name}"));
        h.app.s.update(Msg::Terminal);
        capture(&mut h, "terminal-closing");
        h.app.s.update(Msg::Terminal);
        capture(&mut h, "terminal-reversed");
        h.app.s.update(Msg::Terminal);
        h.frame();
        h.type_text("draft");
        assert_eq!(h.app.s.composer.text(), "draft");
        h.settle();
        assert!(h.find(Role::Terminal, "Terminal").is_none());

        for (label, button) in [
            ("motion-up", "Auto-edit"),
            ("motion-down", "Folder actions"),
        ] {
            h.click(Role::Button, button);
            capture(&mut h, label);
            h.key(cpui::Key::Escape);
            h.settle();
        }
        let source = "pub fn load() {\n    let bytes = read();\n}";
        h.app.s.file = FilePanel {
            folder: h.app.s.setup.folder.clone(),
            path: "/work/parser/src/cache.rs".into(),
            language: "rust".into(),
            original: source.into(),
            doc: document(source),
            ..Default::default()
        };
        h.app.s.focus(Focus::Menu("file"));
        capture(&mut h, "motion-file");
        h.settle();
        for (state, msg) in [
            ("file-close", Msg::File(FileMsg::Close)),
            ("thread", Msg::Open(7)),
            ("hide", Msg::Timeline(TimelineMsg::Hide)),
            ("show", Msg::Timeline(TimelineMsg::Hide)),
            ("changes", Msg::Changes),
            ("back", Msg::Changes),
            (
                "settings",
                Msg::Preference(Preference::Show(Section::General)),
            ),
            (
                "workflows",
                Msg::Preference(Preference::Show(Section::Workflows)),
            ),
            ("usage", Msg::Preference(Preference::Show(Section::Usage))),
        ] {
            h.app.s.update(msg);
            capture(&mut h, &format!("motion-{state}"));
            h.settle();
        }
    }
}

#[test]
fn a_click_on_the_picture_of_an_option_chooses_it() {
    use nimbeam_core::{Enquiry, OptionRow, Question};
    let mut s = sample();
    let i = s.at().expect("thread");
    s.stage.threads[i].folder = format!("{}/assets", env!("CARGO_MANIFEST_DIR"));
    let mut item = Enquiry::default();
    item.options = vec![OptionRow::default(); 2];
    item.options[1].label = "phone.png".into();
    let mut question = Question::default();
    question.seat.thread = s.stage.threads[i].id;
    question.ask.tool = "AskUserQuestion".into();
    question.ask.questions = vec![item];
    s.stage.questions.push(question);
    let mut h = window_of(s, 1080., 720.);
    h.settle();
    load_media(&mut h);
    let r = h.get(cpui_test::Role::Image, "phone.png").rect();
    h.click_at((r.x + r.w / 2., r.y + r.h / 2.));
    assert_eq!(h.app.s.stage.questions[0].ask.questions[0].selected, [1]);
}
