use crate::{
    Msg, Remote, RemotesMsg, Section, State,
    shots::{audit, sample, shot, window_of},
};
use nimbeam_link::{session::Panel, *};
use std::time::Duration;

const NOW: Duration = Duration::from_millis(1);

fn hear(s: &mut State, i: usize, update: Update) {
    let update = ClientEvent::Update(Box::new(update));
    s.remotes.list[i].session.hear(update, NOW)
}

fn span(text: &str, tone: &str, look: &str) -> Span {
    Span {
        tone: tone.into(),
        look: look.into(),
        ..Span::plain(text)
    }
}

fn blocks() -> Vec<Block> {
    let cells = |kind, cells| Block {
        kind,
        cells,
        ..Block::default()
    };
    let step = |text: &str, running, step| {
        let kind = Kind::Step {
            running,
            failed: false,
            step,
        };
        Block::line(kind, text)
    };
    let code = |first, spans| cells(Kind::Code { first }, vec![spans]);
    let row = |head, a: &str, b: &str| {
        let row = vec![vec![Span::plain(a)], vec![Span::plain(b)]];
        cells(Kind::Table { head }, row)
    };
    vec![
        Block::line(Kind::Prompt, "Why does load read the file twice?"),
        step("Read  src/cache.rs", false, Some(1)),
        step("Run  cargo test", false, Some(2)),
        Block::line(Kind::Heading(2), "The cause"),
        cells(
            Kind::Text,
            vec![vec![
                span("load", "", "c"),
                Span::plain(" reads the file "),
                span("twice", "", "b"),
                Span::plain(" because the first read only checks the size."),
            ]],
        ),
        cells(
            Kind::Item,
            vec![
                vec![Span::plain("1.")],
                vec![Span::plain("Open the file once")],
            ],
        ),
        cells(
            Kind::Item,
            vec![
                vec![Span::plain("2.")],
                vec![Span::plain("Keep the handle")],
            ],
        ),
        code(
            true,
            vec![
                span("fn", "keyword", ""),
                Span::plain(" load(path: &Path) {"),
            ],
        ),
        code(false, vec![Span::plain("    std::fs::read(path)")]),
        code(false, vec![Span::plain("}")]),
        row(true, "Case", "Time"),
        row(false, "Before", "12 ms"),
        row(false, "After", "6 ms"),
        step("Edit  src/cache.rs", true, None),
    ]
}

fn offer() -> Offer {
    let named = |id: &str, name: &str| Named {
        id: id.into(),
        name: name.into(),
    };
    let setup = Setup {
        folder: "/srv/parser".into(),
        agent: "1".into(),
        model: "opus".into(),
        effort: "high".into(),
        ..Setup::default()
    };
    Offer {
        language: String::new(),
        colors: nimbeam_link::Colors::default(),
        projects: vec![Project {
            pinned: false,
            absent: vec![],
            folder: setup.folder.clone(),
            name: "parser".into(),
            copies: true,
            setup,
        }],
        agents: vec![
            nimbeam_link::Agent {
                id: "1".into(),
                name: "Claude".into(),
                logo: "Claude".into(),
                models: vec![
                    nimbeam_link::Model {
                        id: "opus".into(),
                        name: "Opus".into(),
                        efforts: vec![],
                    },
                    nimbeam_link::Model {
                        id: "sonnet".into(),
                        name: "Sonnet".into(),
                        efforts: vec![],
                    },
                ],
                efforts: vec![named("low", "Low"), named("high", "High")],
                modes: vec![Mode::ReadOnly, Mode::Ask, Mode::Auto],
                auto_edit: true,
            },
            nimbeam_link::Agent {
                id: "2".into(),
                name: "Codex".into(),
                logo: "Codex".into(),
                modes: vec![Mode::Ask],
                ..Default::default()
            },
        ],
        workflows: vec!["Build and review".into()],
        spare: Some(vec![nimbeam_link::Agent {
            id: "3".into(),
            name: "OpenCode".into(),
            logo: "OpenCode".into(),
            ..Default::default()
        }]),
    }
}

fn row(id: u64, title: &str, status: Status) -> Row {
    Row {
        id,
        title: title.into(),
        project: "parser".into(),
        agent: "Claude".into(),
        logo: "Claude".into(),
        run: if status == Status::Working { "r" } else { "" }.into(),
        status,
        ..Row::default()
    }
}

fn threads() -> Update {
    Update::Threads {
        now_ms: 1,
        rows: vec![
            row(1, "Speed up the cache", Status::Working),
            row(2, "Move the parser to the new crate", Status::Asks),
            row(3, "Review the docs", Status::Unread),
        ],
    }
}

fn page(ask: Option<Card>, queue: Vec<Waiting>) -> Update {
    Update::Page {
        thread: 1,
        keep: 0,
        blocks: blocks(),
        more: true,
        queue,
        ask: ask.map(Box::new),
        setup: offer().projects[0].setup.clone(),
        context: Some(42),
        suggestion: String::new(),
    }
}

/// Two other computers, with a thread of the first one open.
pub(super) fn remote_sample(theme: nimbeam_core::Theme) -> State {
    let mut s = sample();
    s.settings.prefs.theme = theme;
    for (computer, name) in [("a", "studio"), ("b", "devbox")] {
        s.remotes.list.push(Remote {
            computer: computer.into(),
            name: name.into(),
            ..Remote::default()
        })
    }
    for i in 0..2 {
        s.remotes.list[i].session.hear(ClientEvent::Connected, NOW);
        hear(&mut s, i, Update::Offer(offer()))
    }
    hear(&mut s, 0, threads());
    let open = RemotesMsg::Open("a".into(), Some(1));
    s.update(Msg::Remotes(open));
    hear(&mut s, 0, page(None, vec![]));
    s
}

fn card() -> Card {
    let line = |text: &str, added, removed| Block::line(Kind::Diff { added, removed }, text);
    let choice = |name: &str, reply, main| Choice {
        name: name.into(),
        reply,
        main,
    };
    Card {
        ask: "q".into(),
        seen: "1".into(),
        agent: "Claude".into(),
        logo: "Claude".into(),
        title: "Edit".into(),
        detail: vec![
            Block::line(Kind::Text, "src/cache.rs"),
            line("-    let size = std::fs::read(path)?.len();", false, true),
            line("+    let file = File::open(path)?;", true, false),
        ],
        choices: vec![
            choice("Deny", Reply::Deny, false),
            choice("Allow", Reply::Allow, true),
        ],
        ..Card::default()
    }
}

#[test]
fn the_pages_of_another_computer_fit() {
    use nimbeam_core::Theme;
    for (tag, theme, w, h) in [
        ("light", Theme::Light, 1080., 720.),
        ("light-small", Theme::Light, 760., 460.),
        ("dark-wide", Theme::Dark, 1080., 720.),
        ("dark-small", Theme::Dark, 760., 460.),
    ] {
        let check = |name: &str, mut s: State| {
            for remote in &mut s.remotes.list {
                remote.session.out.clear()
            }
            let mut window = window_of(s, w, h);
            window.advance(Duration::from_millis(300));
            shot(&mut window, &format!("remote-{name}-{tag}"));
            if name == "queue" {
                for (kind, button) in [("code", "Copy code"), ("table", "Copy table")] {
                    let r = window.get(cpui_test::Role::Button, button).rect();
                    window.move_to((r.x - 120., r.y + 12.));
                    window.frame();
                    shot(&mut window, &format!("remote-{kind}-{tag}"));
                }
            }
            if name == "queue" && tag == "dark-small" {
                window.leave();
                for _ in 0..60 {
                    window.key(cpui::Key::Tab);
                    if window
                        .focused()
                        .is_some_and(|e| e.name() == Some("Save CSV"))
                    {
                        window.advance(Duration::from_millis(200));
                        shot(&mut window, "remote-table-focus-dark-small");
                        break;
                    }
                }
            }
            println!("{name} {tag}");
            if name != "thread" {
                audit(&mut window)
            }
        };
        check("thread", remote_sample(theme));

        let mut s = remote_sample(theme);
        let waiting = Waiting {
            ticket: 4,
            text: "Then write a test for it.".into(),
            files: vec![],
            now: true,
        };
        let idle = |s: &mut State| {
            let rows = vec![row(1, "Speed up the cache", Status::Idle)];
            hear(s, 0, Update::Threads { now_ms: 1, rows });
            let Some(open) = &mut s.remotes.list[0].session.open else {
                return;
            };
            open.blocks.pop();
            open.pieces.pop();
        };
        hear(&mut s, 0, page(None, vec![waiting]));
        idle(&mut s);
        check("queue", s);

        for (name, panel) in [
            ("menu", Panel::Menu),
            ("rename", Panel::Rename),
            ("agents", Panel::Agent),
            ("models", Panel::Model),
            ("workflows", Panel::Workflow),
            ("access", Panel::Access),
        ] {
            let mut s = remote_sample(theme);
            idle(&mut s);
            s.remotes.list[0].session.present(panel);
            check(name, s)
        }

        let mut s = remote_sample(theme);
        s.update(Msg::Remotes(RemotesMsg::Open("a".into(), None)));
        idle(&mut s);
        check("new", s);

        for name in ["folders", "spare", "project", "first"] {
            let mut s = remote_sample(theme);
            s.update(Msg::Remotes(RemotesMsg::Open("a".into(), None)));
            idle(&mut s);
            let session = &mut s.remotes.list[0].session;
            match name {
                "folders" => {
                    session.present(Panel::Folders);
                    let folder = |name: &str| Named {
                        id: format!("/srv/{name}"),
                        name: name.into(),
                    };
                    session.found = Some(nimbeam_link::Found::Folders(nimbeam_link::Folders {
                        path: "/srv/teams/compilers/projects".into(),
                        up: Some("/srv".into()),
                        list: ["cache", "lexer", "parser", "website"].map(folder).into(),
                    }))
                }
                "spare" => session.present(Panel::Spare),
                "project" => session.present(Panel::Project),
                _ => {
                    session.offer.projects.clear();
                    session.offer.agents.clear();
                    session.task = Default::default()
                }
            }
            check(name, s)
        }

        let mut s = remote_sample(theme);
        idle(&mut s);
        let changes = nimbeam_link::Changes {
            thread: 1,
            ready: true,
            seen: "1".into(),
            branch: "cache".into(),
            files: vec![File {
                path: "src/cache.rs".into(),
                added: 4,
                removed: 2,
            }],
            ..Default::default()
        };
        let line = |number, sign: &str, text: &str| Line {
            number,
            sign: sign.into(),
            text: text.into(),
            spans: vec![],
        };
        let place = Place {
            id: "p".into(),
            lines: vec![
                line(9, " ", "fn load(path: &Path) -> Vec<u8> {"),
                line(10, "-", "    let size = std::fs::read(path)?.len();"),
                line(10, "+", "    let file = File::open(path)?;"),
            ],
        };
        if let Some(open) = &mut s.remotes.list[0].session.open {
            open.changes = Some(changes);
            let found = nimbeam_link::Found::File(vec![place]);
            open.files.insert("src/cache.rs".into(), found);
        }
        check("changes", s);

        for (name, section) in [("devices", Section::Phones), ("link", Section::Phones)] {
            let mut s = remote_sample(theme);
            idle(&mut s);
            s.show_section(section);
            if name == "link" {
                s.update(Msg::Remotes(RemotesMsg::Add));
                s.update(Msg::Remotes(RemotesMsg::Link("http://studio".into())));
                s.update(Msg::Remotes(RemotesMsg::Pair))
            }
            check(name, s)
        }
    }
}

#[test]
fn a_prompt_goes_to_the_open_computer_only() {
    let mut s = remote_sample(nimbeam_core::Theme::Light);
    hear(&mut s, 0, page(Some(card()), vec![]));
    for remote in &mut s.remotes.list {
        remote.session.out.clear()
    }
    let threads = s.stage.threads.len();
    let mut h = window_of(s, 1080., 720.);
    h.advance(Duration::from_millis(300));
    shot(&mut h, "remote-card");
    let field = h.get(cpui_test::Role::MultilineTextInput, "Prompt").rect();
    h.click_at((field.x + 20., field.y + 8.));
    h.type_text("Go on");
    h.key(cpui::Key::Enter);
    h.frame();
    let s = &h.app.s;
    let acts = &s.remotes.list[0].session.acts;
    let send = Action::Send {
        thread: 1,
        text: "Go on".into(),
        files: vec![],
    };
    assert!(matches!(acts.as_slice(), [sent] if sent.action == send));
    assert!(s.remotes.list[1].session.out.is_empty());
    assert_eq!(s.stage.threads.len(), threads);
    assert!(s.composer.field.is_empty())
}

#[test]
fn remote_exports_keep_code_lines_and_table_cells_separate() {
    use cpui_test::Role::Button;
    let mut s = remote_sample(nimbeam_core::Theme::Light);
    let open = s.remotes.list[0].session.open.as_mut().unwrap();
    let last = open
        .blocks
        .iter_mut()
        .rev()
        .find(|b| matches!(b.kind, Kind::Table { .. }))
        .unwrap();
    last.cells[0] = vec![Span::plain("After, "), Span::plain("\"warm\"")];
    last.cells[1] = vec![Span::plain("6\nms")];
    let mut h = window_of(s, 1080., 720.);
    let code = "fn load(path: &Path) {\n    std::fs::read(path)\n}";
    for (copy, save, text, file) in [
        ("Copy code", "Save code", code, code),
        (
            "Copy table",
            "Save CSV",
            "Case\tTime\nBefore\t12 ms\n\"After, \"\"warm\"\"\"\t\"6\nms\"",
            "Case,Time\r\nBefore,12 ms\r\n\"After, \"\"warm\"\"\",\"6\nms\"",
        ),
    ] {
        h.hover(Button, copy);
        h.frame();
        assert_eq!(h.click(Button, copy).clipboard.as_deref(), Some(text));
        h.click(Button, save);
        h.frame();
        assert_eq!(h.app.s.export.take().unwrap().bytes, file.as_bytes());
    }
}
