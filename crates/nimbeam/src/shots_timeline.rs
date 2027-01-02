use crate::shots::{audit, sample, shot, window_of};
use crate::*;
use nimbeam_core::{
    Agent, Balance, Billing, Category, Context, Cue, EntryKind, Inbox, Limit, News, Place,
    PlanStatus, PlanStep, Prompt, Reading, Repetition, Theme, Thread, Trigger, TurnWait,
};

fn rich_timeline(theme: Theme) -> State {
    let mut s = sample();
    s.still = true;
    s.settings.prefs.theme = theme;
    s.settings.prefs.folded = vec!["/work/docs".into()];
    s.inbox.snoozed = true;
    s.inbox.settled = true;

    let mut setup_api = s.setup.clone();
    setup_api.folder = "/work/api".into();
    let mut setup_docs = s.setup.clone();
    setup_docs.folder = "/work/docs".into();

    let mut pinned = Thread::new(10, "Refactor auth middleware", setup_api.clone());
    pinned.pinned = true;
    s.stage.restore(pinned);

    let mut unread = Thread::new(
        11,
        "Fix streaming timeout in worker loop",
        setup_api.clone(),
    );
    unread.inbox.unread = Some(News::Unread);
    s.unread.insert(11, News::Unread);
    s.stage.restore(unread);

    let mut failed = Thread::new(12, "Investigate flaky snapshot failure", setup_api.clone());
    failed.inbox.unread = Some(News::Failed);
    s.unread.insert(12, News::Failed);
    s.stage.restore(failed);

    let mut docs_t = Thread::new(13, "Update migration guide", setup_docs);
    docs_t.push(EntryKind::Prompt, Agent::Claude, "Update the docs.");
    s.stage.restore(docs_t);

    let mut snoozed = Thread::new(14, "Review quarterly roadmap", setup_api.clone());
    snoozed.inbox = Inbox {
        place: Place::Snoozed(s.now_ms + 3_600_000),
        ..Default::default()
    };
    s.inbox.labels.insert(14, "Tomorrow 9:00".into());
    s.stage.restore(snoozed);

    let mut settled = Thread::new(15, "Clean up old feature flags", setup_api);
    settled.inbox = Inbox {
        place: Place::Settled(s.now_ms - 600_000),
        ..Default::default()
    };
    s.stage.restore(settled);

    s.inbox.undo = Some(Undo {
        id: 15,
        action: PutAway::Settled,
        before: Inbox::default(),
    });
    s
}

fn meters_state(theme: Theme) -> State {
    let mut s = rich_timeline(theme);
    let m = s.setup.lead();
    let now = s.now_ms;
    if let Some(i) = s.at() {
        let t = &mut s.stage.threads[i];
        t.remember(m.agent, "sess-1", m.account);
        t.contexts.push(Context {
            member: m.key(),
            model: "claude-sonnet-4".into(),
            used: 128_400,
            size: 200_000,
            categories: vec![
                Category {
                    name: "Messages".into(),
                    tokens: 64_200,
                },
                Category {
                    name: "Tool results".into(),
                    tokens: 38_500,
                },
                Category {
                    name: "System prompt".into(),
                    tokens: 18_400,
                },
                Category {
                    name: "Files".into(),
                    tokens: 7_300,
                },
            ],
            tokens: Some(128_400),
            session: "sess-1".into(),
            earlier: 0,
            credits: String::new(),
        });
        t.plan = vec![
            PlanStep {
                text: "Inspect failing parser tests".into(),
                status: PlanStatus::Completed,
            },
            PlanStep {
                text: "Keep open file handle across reads".into(),
                status: PlanStatus::Completed,
            },
            PlanStep {
                text: "Verify cache eviction on large workspaces and long paths".into(),
                status: PlanStatus::InProgress,
            },
            PlanStep {
                text: "Run full regression suite".into(),
                status: PlanStatus::Pending,
            },
        ];
        t.cues = vec![
            Cue {
                id: 901,
                prompt: Prompt {
                    text: "Run the release checklist after CI finishes".into(),
                    ..Default::default()
                },
                setup: s.setup.clone(),
                trigger: Trigger::Local(now + 3_600_000),
                repeat: Repetition::Daily,
                ..Default::default()
            },
            Cue {
                id: 902,
                prompt: Prompt {
                    text: "Summarize failed integration jobs".into(),
                    ..Default::default()
                },
                setup: s.setup.clone(),
                trigger: Trigger::Waiting,
                title: "Build pipeline".into(),
                ..Default::default()
            },
        ];
        s.cue.labels.insert(901, "16:30".into());
    }
    let reset_a = (now / 1000) as i64 + 7200;
    let reset_b = (now / 1000) as i64 + 172_800;
    s.meters.resets.insert(reset_a, "18:00".into());
    s.meters.resets.insert(reset_b, "Mon".into());
    s.meters.quiet = 42;
    s.meters.retry_ms = now + 45_000;
    s.meters.retry_time = "14:35:00".into();
    let id = s.current.unwrap_or(5);
    let mut wait = TurnWait::default();
    wait.retry_ms = now + 45_000;
    wait.error.push_str("HTTP 429 rate limit exceeded for claude-sonnet-4. Retrying automatically after server backoff.");
    s.stage.waits.insert(id, wait);
    s.stage.usage.accounts.insert(
        m.key(),
        nimbeam_core::Allowance {
            at: now - 120_000,
            failed: false,
            data: Reading {
                billing: Billing::Subscription,
                balance: Balance::default(),
                limits: vec![
                    Limit {
                        name: "5 hours".into(),
                        used: 38,
                        reset: reset_a,
                        active: true,
                        ..Default::default()
                    },
                    Limit {
                        name: "Week".into(),
                        used: 81,
                        reset: reset_b,
                        active: true,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        },
    );
    s.composer.show("Draft a changelog entry for 0.2.0");
    s.cue.local = 14 * 3_600_000 + 15 * 60_000;
    s.cue.reset = Some(now + 7_200_000);
    s.cue.labels.insert(now + 7_200_000, "18:00".into());
    s
}

const CASES: [(&str, Theme, f32, f32); 4] = [
    ("light-small", Theme::Light, 760., 460.),
    ("dark-wide", Theme::Dark, 1080., 720.),
    ("light-wide", Theme::Light, 1080., 720.),
    ("dark-small", Theme::Dark, 760., 460.),
];

#[test]
fn timeline_sidebar_shots() {
    for (tag, theme, w, h) in CASES {
        let mut s = rich_timeline(theme);
        if w > 1000. {
            s.settings.appearance.sidebar_width = 200;
            for (id, origin, title) in [
                (16, 7, "Cache hits"),
                (17, 16, "Read once"),
                (18, 17, "Check size"),
                (19, 18, "Test again"),
                (20, 7, "Compare"),
                (21, 20, "Trace calls"),
            ] {
                let mut t = Thread::new(id, title, s.setup.clone());
                t.origin = Some(origin);
                s.stage.restore(t);
            }
        }
        let mut harness = window_of(s, w, h);
        if w > 1000. {
            harness.click(cpui_test::Role::Button, "Collapse forks of Compare");
            harness.leave();
            harness.settle();
        }
        shot(&mut harness, &format!("timeline-sidebar-{tag}"));
        harness.hover(cpui_test::Role::Button, "Refactor auth middleware");
        harness.frame();
        shot(&mut harness, &format!("timeline-hover-{tag}"));
        audit(&mut harness);
    }
}

#[test]
fn double_clicking_delete_does_not_confirm_permanent_deletion() {
    let mut s = rich_timeline(Theme::Light);
    s.timeline.menu = Some(5);
    let mut h = window_of(s, 760., 460.);
    h.double_click(cpui_test::Role::Button, "Delete");
    h.frame();
    assert!(h.app.s.timeline.confirm);
    assert!(h.app.s.timeline.deleting.is_none());
}

#[test]
fn timeline_menu_and_rename_shots() {
    for (tag, theme, w, h) in CASES {
        for (kind, times, confirm) in [
            ("menu", false, false),
            ("snooze", true, false),
            ("confirm", false, true),
        ] {
            let mut s = rich_timeline(theme);
            s.timeline.menu = Some(5);
            s.timeline.times = times;
            s.timeline.confirm = confirm;
            s.cue.local = 10 * 3_600_000;
            let mut harness = window_of(s, w, h);
            shot(&mut harness, &format!("timeline-{kind}-{tag}"));
            audit(&mut harness);
        }
        let mut s = rich_timeline(theme);
        s.timeline.renaming = Some(5);
        s.timeline.field = "Write the release notes".into();
        let mut harness = window_of(s, w, h);
        shot(&mut harness, &format!("timeline-rename-{tag}"));
        audit(&mut harness);
    }
}

#[test]
fn timeline_search_shots() {
    for (tag, theme, w, h) in CASES {
        let mut s = rich_timeline(theme);
        let q = &mut s.timeline.search;
        q.open = true;
        q.field = "cache".into();
        q.query = "cache".into();
        q.now_ms = s.now_ms;
        q.shown = vec![Filter::Running, Filter::Waiting, Filter::Failed];
        q.filters = vec![Filter::Failed];
        q.selected = 1;
        q.hits = vec![
            Hit {
                id: s.now_ms - 18 * 60_000,
                title: "Explain the cache".into(),
                folder: "parser".into(),
                found: Match {
                    start: 12,
                    end: 17,
                    rank: 1,
                },
                agent: Some(Agent::Claude),
                news: Some(News::Unread),
                ..Default::default()
            },
            Hit {
                id: 9001,
                title: "New thread".into(),
                folder: "⌘N".into(),
                mark: "square.and.pencil",
                ..Default::default()
            },
            Hit {
                id: s.now_ms - 3 * 3_600_000,
                title: "Write the release notes".into(),
                folder: "parser".into(),
                found: Match {
                    start: 12,
                    end: 17,
                    rank: 2,
                },
                agent: Some(Agent::Codex),
                news: Some(News::Failed),
                excerpt: "Look at src/cache.rs for the cache loader.".into(),
                entry: 0,
                ..Default::default()
            },
        ];
        let mut harness = window_of(s, w, h);
        shot(&mut harness, &format!("timeline-search-{tag}"));
        audit(&mut harness);
    }
    let mut s = rich_timeline(Theme::Light);
    let q = &mut s.timeline.search;
    q.open = true;
    q.prompts = Some(5);
    q.now_ms = s.now_ms;
    q.hits = (0..12)
        .map(|k| Hit {
            id: k as u64,
            title: format!("Prompt {k}: explain how the cache invalidates entries"),
            prompt: Some(5),
            mark: "arrow.turn.down.right",
            ..Default::default()
        })
        .collect();
    let mut harness = window_of(s, 1080., 720.);
    shot(&mut harness, "timeline-prompts-light-wide");
    audit(&mut harness);
}

#[test]
fn meters_and_popups_shots() {
    for (tag, theme, w, h) in CASES {
        for (kind, meter) in [("context", Meter::Context), ("usage", Meter::Usage)] {
            let mut s = meters_state(theme);
            let m = s.setup.lead();
            s.meters.resets.insert(1, "Jan 12".into());
            let reset = nimbeam_core::Reset {
                id: "one".into(),
                expires: 1,
            };
            let saved = nimbeam_core::Resets {
                count: 1,
                list: vec![reset],
                seen: s.now_ms.saturating_sub(7_200_000),
            };
            s.stage.usage.desktop.insert(m.key(), saved);
            s.meters.open = Some(meter);
            let mut harness = window_of(s, w, h);
            harness.settle();
            shot(&mut harness, &format!("meters-{kind}-{tag}"));
            if kind == "usage" {
                harness.hover(cpui_test::Role::Button, "Refresh usage");
                harness.frame();
                shot(&mut harness, &format!("meters-copy-{tag}"));
            }
            audit(&mut harness);
        }
    }
}

#[test]
fn cue_plan_and_retry_shots() {
    for (tag, theme, w, h) in CASES {
        let mut s = meters_state(theme);
        s.stage.live.push(nimbeam_core::Seat {
            thread: 3,
            part: None,
            agent: Agent::Claude,
            account: 0,
        });
        s.cue.open = true;
        s.cue.field = "17:45".into();
        let mut harness = window_of(s, w, h);
        harness.settle();
        shot(&mut harness, &format!("meters-cue-{tag}"));
        audit(&mut harness);

        for (kind, meter) in [("plan", Meter::Plan), ("retry", Meter::Retry)] {
            let mut s = meters_state(theme);
            s.meters.open = Some(meter);
            s.stage.live.push(nimbeam_core::Seat {
                thread: 5,
                part: None,
                agent: Agent::Claude,
                account: 0,
            });
            let mut harness = window_of(s, w, h);
            harness.settle();
            shot(&mut harness, &format!("meters-{kind}-{tag}"));
            audit(&mut harness);
        }
    }
}

#[test]
fn timeline_large_list_and_deepseek_shots() {
    let mut s = rich_timeline(Theme::Light);
    for id in 100..1300 {
        s.stage.restore(Thread::new(
            id,
            format!("Thread #{id} workspace refactor"),
            s.setup.clone(),
        ));
    }
    let mut harness = window_of(s, 1080., 720.);
    shot(&mut harness, "timeline-large-light-wide");
    audit(&mut harness);

    let mut s = meters_state(Theme::Dark);
    s.installed.push(Agent::DeepSeek);
    s.settings.agents.push(Agent::DeepSeek);
    s.offer();
    s.setup.conductor = Agent::DeepSeek;
    let ds = s.setup.lead();
    s.stage.usage.accounts.insert(
        ds.key(),
        nimbeam_core::Allowance {
            at: s.now_ms - 60_000,
            failed: false,
            data: Reading {
                billing: Billing::Metered,
                balance: Balance {
                    available: true,
                    missing: false,
                    currency: "USD".into(),
                    amounts: vec!["$14.80".into()],
                },
                ..Default::default()
            },
        },
    );
    s.meters.open = Some(Meter::Usage);
    let mut harness = window_of(s, 760., 460.);
    harness.settle();
    shot(&mut harness, "meters-deepseek-dark-small");
    audit(&mut harness);
}

#[test]
fn rewind_and_fork_shots() {
    for (checkpoint, suffix, theme, w, h) in [
        (1, "light", Theme::Light, 1080., 720.),
        (0, "dark-small", Theme::Dark, 760., 460.),
    ] {
        let mut s = sample();
        s.settings.prefs.theme = theme;
        let i = s.at().expect("thread");
        let t = &mut s.stage.threads[i];
        t.title = "Fork of Write the release notes".into();
        t.push(
            nimbeam_core::EntryKind::Prompt,
            nimbeam_core::Agent::Claude,
            "Now read it once",
        );
        t.entries[3].checkpoint = checkpoint;
        t.push(
            nimbeam_core::EntryKind::Reply,
            nimbeam_core::Agent::Claude,
            "Done. The size check is gone.",
        );
        s.update(Msg::Rewind(RewindMsg::Open(3)));
        let mut harness = window_of(s, w, h);
        harness.settle();
        shot(&mut harness, &format!("rewind-{checkpoint}-{suffix}"));
        audit(&mut harness)
    }
}

#[test]
fn workspace_shots() {
    for (tag, theme, w, h) in CASES {
        let base = || {
            let mut s = sample();
            s.still = true;
            s.settings.prefs.theme = theme;
            s
        };
        let check = |kind: &str, s| {
            let mut window = window_of(s, w, h);
            window.settle();
            shot(&mut window, &format!("workspace-{kind}-{tag}"));
            audit(&mut window);
        };

        let mut s = base();
        s.current = None;
        s.stage.threads.clear();
        s.setup.folder.clear();
        check("welcome", s);

        for (button, kind) in [
            ("Claude", "agents"),
            ("Model and effort", "models"),
            ("Auto-edit", "access"),
            ("Orchestra", "orchestra"),
        ] {
            let mut s = base();
            if kind == "access" {
                allow_bypass(&mut s, true);
            }
            let mut window = window_of(s, w, h);
            window.click(cpui_test::Role::Button, button);
            window.settle();
            shot(&mut window, &format!("workspace-{kind}-{tag}"));
            audit(&mut window);
        }
        let mut s = base();
        s.host.open = true;
        s.host.target = nimbeam_core::ssh_target("dev@studio");
        s.host.folders = Some(nimbeam_core::Folders {
            path: "/srv".into(),
            names: vec!["parser".into()],
        });
        s.host.rows = vec![HostRow::Use, HostRow::Up, HostRow::Folder("parser".into())];
        check("host", s);

        let mut s = base();
        s.import.open = true;
        s.import.list = Some(vec![nimbeam_core::Conversation {
            member: s.setup.lead(),
            session: "one".into(),
            title: "Fix cache invalidation".into(),
            folder: s.setup.folder.clone(),
            at_ms: s.now_ms - 60_000,
            path: Default::default(),
        }]);
        s.import.hits = vec![0];
        check("import", s);

        let mut s = base();
        s.update(Msg::Project(ProjectMsg::Open(s.setup.folder.clone())));
        check("project", s);

        let mut s = base();
        s.composer.show("Check @src");
        s.composer.files = vec![
            "/work/parser/Cargo.toml".into(),
            "/work/parser/tests/cache.rs".into(),
        ];
        let m = &mut s.composer.mentions;
        m.start = Some(6);
        m.files = vec!["src/cache.rs".into(), "src/lib.rs".into()];
        m.matches = vec![0, 1];
        check("mentions", s);

        let mut s = base();
        s.composer.show("/");
        s.composer.mentions.commands = vec![
            nimbeam_core::Slash {
                name: "review".into(),
                hint: "[file]".into(),
                description: "Review the changes".into(),
            },
            nimbeam_core::Slash {
                name: "compact".into(),
                description: "Compact the context".into(),
                ..Default::default()
            },
        ];
        check("commands", s);

        let mut s = meters_state(theme);
        let i = s.at().unwrap();
        s.stage.threads[i].pull = Some(nimbeam_core::PullWatch {
            repo: "github.com/acme/parser".into(),
            number: 128,
            checks: vec![nimbeam_core::PullCheck::default()],
            comments: vec![nimbeam_core::PullComment::default(); 3],
            ..Default::default()
        });
        check("pull-news", s);

        let mut s = meters_state(theme);
        let note = |question: &str, answer: &str, state| nimbeam_core::SideNote {
            question: question.into(),
            answer: answer.into(),
            state,
        };
        let notes = vec![
            note(
                "Which file holds the cache?",
                "It is in `src/cache.rs`. Two callers use it:\n\n- `Parser::open`\n- `Parser::reload`",
                nimbeam_core::SideState::Done,
            ),
            note(
                "Is it safe to rename it?",
                "",
                nimbeam_core::SideState::Running,
            ),
        ];
        s.sides.insert(s.current.unwrap(), notes);
        check("aside", s);

        let mut s = meters_state(theme);
        s.show_section(Section::Routines);
        check("routines", s);

        let mut s = meters_state(theme);
        s.show_section(Section::Usage);
        let mut window = window_of(s, w, h);
        window.settle();
        window.hover(cpui_test::Role::Button, "Refresh Claude");
        window.frame();
        shot(&mut window, &format!("workspace-usage-{tag}"));
        audit(&mut window);
    }
}

#[test]
fn dragging_pinned_threads_shots() {
    use cpui_test::Role::Button;
    for (tag, theme, w, h) in CASES {
        let mut s = rich_timeline(theme);
        let mut other = Thread::new(16, "Check release notes", s.setup.clone());
        other.pinned = true;
        s.stage.restore(other);
        let mut window = window_of(s, w, h);
        let from = window.get(Button, "Check release notes").rect();
        let to = window.get(Button, "Refactor auth middleware").rect();
        window.press_at((from.x + 60., from.y + 12.));
        window.move_to((to.x + 50., to.y + 16.));
        let y = if from.y > to.y {
            to.y + 2.
        } else {
            to.bottom() - 2.
        };
        window.move_to((to.x + 48., y));
        window.frame();
        shot(&mut window, &format!("timeline-drag-{tag}"));
        window.release();
        audit(&mut window);
    }
}

#[test]
fn spending_shots() {
    let dir = crate::state::test_helper::TempDir::new().unwrap();
    std::fs::create_dir(dir.timeline()).unwrap();
    let charge = |day, thread, micros| {
        serde_json::json!({
            "agent": Agent::Claude, "account": 0, "thread": thread,
            "day": day, "session": "one", "micros": micros
        })
    };
    let ledger = [
        charge("2026-12-28", 3, 14_800_000),
        charge("2026-12-29", 3, 1_200_000),
        charge("2026-12-29", 5, 840_000),
    ];
    std::fs::write(
        format!("{}/usage.json", dir.0),
        serde_json::to_vec(&ledger).unwrap(),
    )
    .unwrap();
    for (tag, theme, w, h) in CASES {
        for page in [false, true] {
            let mut s = sample();
            s.still = true;
            s.settings.prefs.theme = theme;
            let m = s.setup.lead();
            s.stage.usage.day = "2026-12-29".into();
            s.stage.usage.restore(&dir.timeline(), &[]);
            s.stage
                .usage
                .accounts
                .entry(m.key())
                .or_default()
                .data
                .billing = Billing::Metered;
            let kind = if page {
                s.show_section(Section::Usage);
                "page"
            } else {
                s.meters.open = Some(Meter::Usage);
                "popup"
            };
            let mut window = window_of(s, w, h);
            window.settle();
            shot(&mut window, &format!("spending-{kind}-{tag}"));
            audit(&mut window);
        }
    }
}

#[test]
fn the_view_stops_at_the_start_of_a_long_reply() {
    use cpui_test::Role;
    for hold in [true, false] {
        let mut s = sample();
        s.settings.prefs.hold_replies = hold;
        let i = s.at().unwrap();
        let t = &mut s.stage.threads[i];
        t.push(EntryKind::Prompt, Agent::Claude, "Explain every step");
        let mut h = window_of(s, 1000., 600.);
        h.settle();
        for n in 0..40 {
            h.app.s.stage.threads[i].stream(Agent::Claude, &format!("Line {n} of it.\n\n"));
            h.advance(std::time::Duration::from_millis(100));
            h.frame();
        }
        for _ in 0..60 {
            h.advance(std::time::Duration::from_millis(100));
            h.frame();
        }
        h.settle();
        let first = h.find(Role::Label, "Line 0 of it.");
        assert_eq!(first.is_some(), hold);
        let question = h.find(Role::Button, "Go to Explain every step");
        assert_eq!(question.is_some(), hold);
        shot(&mut h, if hold { "hold" } else { "follow" });
        if !hold {
            continue;
        }
        assert!(first.unwrap().rect().y < 160.);
        h.scroll_at((600., 300.), 0., 400.);
        h.settle();
        assert!(h.find(Role::Label, "Line 0 of it.").is_none());
        shot(&mut h, "hold-read");
        h.click(Role::Button, "Go to Explain every step");
        h.settle();
        assert!(h.find(Role::Button, "Go to Explain every step").is_none());
        h.app.s.send(Msg::Read(Read::End));
        h.settle();
        h.app.s.stage.threads[i].stream(Agent::Claude, "The end.");
        for _ in 0..10 {
            h.advance(std::time::Duration::from_millis(100));
            h.frame();
        }
        assert!(h.find(Role::Label, "The end.").is_some());
    }
}

#[test]
fn the_arrow_keys_move_between_the_rows_of_the_sidebar() {
    use cpui::Key;
    let mut h = window_of(sample(), 1080., 720.);
    let mut press = |key| {
        h.key(key);
        h.settle();
        let row = h.focused().expect("focus");
        row.name().unwrap_or_default().to_owned()
    };
    assert!((0..20).any(|_| press(Key::Tab) == "Explain the cache"));
    assert_eq!(press(Key::Down), "Write the release notes");
    assert_eq!(press(Key::Down), "Fix the parser");
    assert_eq!(press(Key::Up), "Write the release notes");
}
