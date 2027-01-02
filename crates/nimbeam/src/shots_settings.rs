use crate::{
    shots::{audit, sample, shot, window_of},
    *,
};
use cpui::Bitmap;
use nimbeam_core::{Agent, Chord, Theme, Thread};

pub(super) fn settings_sample(section: Section, theme: Theme) -> State {
    let mut s = sample();
    s.settings.prefs.theme = theme;
    s.settings.prefs.folder = "/work/parser".into();
    s.settings.prefs.editor = "Visual Studio Code".into();
    s.page.editors = vec!["Visual Studio Code".into(), "Cursor".into(), "Zed".into()];
    s.page.data = "/Users/alex/Library/Application Support/Nimbeam".into();
    s.page.store.clone_from(&s.page.data);
    s.design.families = vec!["Avenir Next".into(), "Menlo".into(), "SF Pro".into()];
    s.installed = vec![
        Agent::Claude,
        Agent::Codex,
        Agent::OpenCode,
        Agent::DeepSeek,
    ];
    s.settings.agents = vec![Agent::Claude, Agent::Codex, Agent::DeepSeek];
    let second = s.settings.add_account(Agent::Codex, 2);
    for a in &mut s.settings.accounts {
        if a.id == second {
            a.name = "Work".into();
        }
    }
    let m0 = nimbeam_core::Member {
        agent: Agent::Claude,
        account: 0,
    };
    let m1 = nimbeam_core::Member {
        agent: Agent::Codex,
        account: 0,
    };
    let m2 = nimbeam_core::Member {
        agent: Agent::Codex,
        account: second,
    };
    let m3 = nimbeam_core::Member {
        agent: Agent::OpenCode,
        account: 0,
    };
    s.stage.signed.insert(m0.key(), true);
    s.stage.signed.insert(m1.key(), true);
    s.stage.signed.insert(m2.key(), false);
    s.stage.signed.insert(m3.key(), false);
    s.show_section(section);
    s.page.work = None;
    if section == Section::Agents {
        for (id, name, command) in [
            (7, "Goose", "goose acp"),
            (
                8,
                "Review bot",
                "npx -y review-bot --acp --root /work/parser/with/a/long/path",
            ),
        ] {
            s.settings.custom_agents.push(nimbeam_core::CustomAgent {
                id,
                name: name.into(),
                command: command.into(),
                icon: String::new(),
            });
        }
        s.installed.push(Agent::Custom(7));
        s.app_only = vec![Agent::Antigravity];
        s.settings.turn(Agent::Custom(7), true);
        s.offer()
    }
    if section == Section::Network {
        s.settings.prefs.proxy_hosts = ["testhost", "a-long-user-name@build-server.example.com"]
            .map(Into::into)
            .into()
    }
    if section == Section::Phones {
        let phone = |key: &str, name: &str, kind: &str| PairedPhone {
            key: key.into(),
            name: name.into(),
            kind: kind.into(),
            ..PairedPhone::default()
        };
        s.settings.prefs.phones = true;
        s.settings.prefs.relay = true;
        s.settings.prefs.phones_choose = true;
        s.phones.list = vec![
            phone("a", "Pixel 9", "android"),
            phone("b", "iPhone Safari", "web"),
        ];
        s.phones.online.insert("a".into());
    }
    if section == Section::Servers {
        for (name, command, url, off) in [
            ("github", "", "https://api.example.com/mcp", false),
            (
                "files",
                "npx -y files-server --root /work/parser/with/a/long/path/that/does/not/fit/in/the/row",
                "",
                false,
            ),
            (
                "a-long-server-name-that-does-not-fit",
                "uvx database",
                "",
                true,
            ),
        ] {
            s.settings.servers.push(nimbeam_core::Server {
                name: name.into(),
                command: command.into(),
                url: url.into(),
                off,
                ..Default::default()
            });
        }
    }
    if section == Section::Usage {
        s.offer();
        s.now_ms = 1_798_500_000_000;
        for n in 0..24u64 {
            let day = local_date(s.now_ms - n * nimbeam_core::DAY_MS);
            for (agent, turns, tokens) in [
                (Agent::Claude, n * 7 % 23, n * 41_000),
                (Agent::Codex, n * 5 % 11, n * 90_000),
                (Agent::Antigravity, n % 4, 0),
            ] {
                s.stage.usage.activity.push(nimbeam_core::DayUse {
                    day: day.clone(),
                    agent,
                    turns,
                    tokens,
                })
            }
        }
        s.stage.usage.now_ms = s.now_ms;
        let limit = |name: &str, used, reset| nimbeam_core::Limit {
            name: name.into(),
            used,
            reset,
            ..Default::default()
        };
        let saved = |list: &[i64]| nimbeam_core::Resets {
            count: list.len() as u64,
            list: list
                .iter()
                .map(|&expires| nimbeam_core::Reset {
                    id: expires.to_string(),
                    expires,
                })
                .collect(),
            ..Default::default()
        };
        let later = 1_801_100_000;
        for (at, label) in [(1, "18:00"), (2, "Thu"), (3, "Jan 12"), (later, "Jan 28")] {
            s.meters.resets.insert(at, label.into());
        }
        for (m, limits, resets) in [
            (
                m0,
                vec![limit("5 hours", 22, 1), limit("Week", 53, 2)],
                None,
            ),
            (m1, vec![limit("Week", 81, 2)], Some(saved(&[3, later]))),
            (m2, vec![limit("Week", 4, 2)], Some(saved(&[later]))),
        ] {
            let mut a = nimbeam_core::Allowance {
                at: s.now_ms - 120_000,
                ..Default::default()
            };
            a.data.billing = nimbeam_core::Billing::Subscription;
            a.data.limits = limits;
            a.data.resets = resets;
            s.stage.usage.accounts.insert(m.key(), a);
        }
        let mut go = nimbeam_core::Allowance {
            at: s.now_ms - 120_000,
            ..Default::default()
        };
        go.data.limits = vec![
            limit("5 hours", 30, 1),
            limit("Week", 58, 2),
            limit("Month", 65, 3),
        ];
        let go_key = nimbeam_core::GO_USAGE.key();
        s.stage.usage.accounts.insert(go_key, go);
        let mut seen = saved(&[later, later]);
        seen.seen = s.now_ms - 7_200_000;
        s.stage.usage.desktop.insert(m0.key(), seen);
    }
    if section == Section::Storage {
        s.page.store = "/Volumes/Work/Agents/Nimbeam".into();
        let mut sizes = nimbeam_core::Sizes {
            conversations: 12_400_000,
            files: 36_100_000,
            ..Default::default()
        };
        for (id, title, archived, bytes) in [
            (1, "Record the demo video", false, 31_200_000),
            (
                2,
                "Long archived conversation title that should truncate cleanly instead of widening the row",
                true,
                4_800_000,
            ),
            (3, "Fix the parser", false, 640),
        ] {
            sizes.threads.push(nimbeam_core::ThreadSize {
                id,
                title: title.into(),
                folder: "/work/parser".into(),
                archived,
                bytes,
            });
        }
        s.page.sizes = Some(sizes);
    }
    if section == Section::Archive {
        for (id, title, folder) in [
            (1_798_100_000_000, "Refactor the tokenizer", "/work/parser"),
            (
                1_798_200_000_000,
                "Long archived conversation title that should truncate cleanly instead of widening the row",
                "/work/long-workspace-folder-name",
            ),
        ] {
            let mut setup = s.setup.clone();
            setup.folder = folder.into();
            s.page
                .archive
                .get_or_insert_default()
                .push(Thread::new(id, title, setup));
        }
    }
    s
}

fn sizes_and_themes() -> [(&'static str, Theme, f32, f32); 4] {
    [
        ("light-lg", Theme::Light, 1080., 720.),
        ("dark-sm", Theme::Dark, 760., 460.),
        ("dark-lg", Theme::Dark, 1080., 720.),
        ("light-sm", Theme::Light, 760., 460.),
    ]
}

fn check(name: &str, s: State, w: f32, h: f32) {
    let mut harness = window_of(s, w, h);
    harness.advance(std::time::Duration::from_millis(200));
    shot(&mut harness, name);
    audit(&mut harness);
}

#[test]
fn settings_sections_shots() {
    for section in SECTIONS {
        let slug = section.label().to_ascii_lowercase();
        for (tag, theme, w, h) in sizes_and_themes() {
            let s = settings_sample(section, theme);
            check(&format!("settings-{slug}-{tag}"), s, w, h);
        }
    }
}

#[test]
fn default_bypass_shots() {
    for (tag, theme) in [("light", Theme::Light), ("dark", Theme::Dark)] {
        let mut s = settings_sample(Section::Threads, theme);
        s.still = true;
        allow_bypass(&mut s, true);
        s.update(Msg::Preference(Preference::Menu(Setting::Mode)));
        let mut h = window_of(s, 1080., 720.);
        h.click(cpui_test::Role::Button, "Bypass");
        h.app
            .s
            .update(Msg::Preference(Preference::Menu(Setting::Mode)));
        h.leave();
        h.settle();
        shot(&mut h, &format!("default-bypass-{tag}"));
        h.app.s.update(Msg::New);
        h.settle();
        assert_eq!(h.app.s.setup.mode, nimbeam_core::Mode::Bypass);
        h.get(cpui_test::Role::Button, "Bypass");
        shot(&mut h, &format!("default-bypass-thread-{tag}"));
    }
}

#[test]
fn settings_overlays_shots() {
    for (tag, theme, w, h) in sizes_and_themes() {
        let mut s = settings_sample(Section::Threads, theme);
        s.page.config.problem = "config.json: theme is not valid".into();
        s.update(Msg::Preference(Preference::Menu(Setting::Mode)));
        check(&format!("settings-menu-mode-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Servers, theme);
        s.update(Msg::Server(ServerMsg::Edit(0)));
        s.update(Msg::Server(ServerMsg::Names("NIMBEAM_TEST_UNSET".into())));
        check(&format!("settings-server-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Servers, theme);
        s.update(Msg::Server(ServerMsg::Add));
        s.update(Msg::Server(ServerMsg::Name("files".into())));
        s.update(Msg::Server(ServerMsg::Target("npx \"files".into())));
        s.update(Msg::Server(ServerMsg::Names("TOKEN=1".into())));
        check(&format!("settings-server-problems-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Phones, theme);
        s.update(Msg::Phones(PhonesMsg::Add));
        let keys = "0123456789abcdef".repeat(6);
        s.phones.link =
            format!("http://192.168.1.20:47823/#{keys},10.0.0.2:47823,Studio.local:47823");
        check(&format!("settings-phones-add-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Custom(CustomMsg::Edit(8)));
        check(&format!("settings-agent-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Custom(CustomMsg::Add));
        s.update(Msg::Custom(CustomMsg::Name("kimi".into())));
        s.update(Msg::Custom(CustomMsg::Command("goose \"acp".into())));
        check(&format!("settings-agent-problems-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Appearance, theme);
        s.update(Msg::Preference(Preference::Menu(Setting::LightTheme)));
        check(&format!("settings-menu-theme-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Appearance, theme);
        s.update(Msg::Preference(Preference::Menu(Setting::Accent)));
        check(&format!("settings-menu-accent-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Appearance, theme);
        s.update(Msg::Preference(Preference::Menu(Setting::InterfaceFont)));
        check(&format!("settings-menu-font-{tag}"), s, w, h);

        for (name, section, menu, draft) in [
            (
                "invalid-accent",
                Section::Appearance,
                Setting::Accent,
                "#12gg",
            ),
            (
                "font-empty",
                Section::Appearance,
                Setting::InterfaceFont,
                "No such family",
            ),
            ("invalid-proxy", Section::Network, Setting::Proxy, "http://"),
            (
                "relay",
                Section::Phones,
                Setting::Relay,
                "https://relay.example.com",
            ),
        ] {
            let mut s = settings_sample(section, theme);
            s.update(Msg::Preference(Preference::Menu(menu)));
            s.design.field = draft.into();
            check(&format!("settings-{name}-{tag}"), s, w, h);
        }

        for (name, section, menu) in [
            ("store", Section::Storage, Setting::Store),
            ("delete", Section::Archive, Setting::DeleteAfter),
            ("host", Section::Network, Setting::Host(0)),
        ] {
            let mut s = settings_sample(section, theme);
            s.settings.prefs.archive_after = 30;
            s.update(Msg::Preference(Preference::Menu(menu)));
            check(&format!("settings-menu-{name}-{tag}"), s, w, h);
        }
        let mut s = settings_sample(Section::Storage, theme);
        let folder = String::from("/work/files/Nimbeam");
        s.update(Msg::Preference(Preference::Store(folder)));
        check(&format!("settings-store-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Accounts(Agent::Codex));
        check(&format!("settings-accounts-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Keys(KeyMsg::Open));
        s.keys.status = KeyStatus::Missing;
        s.update(Msg::Keys(KeyMsg::Type(b"sk-secret-key".to_vec())));
        check(&format!("settings-deepseek-key-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Accounts(Agent::OpenCode));
        s.keys.status = KeyStatus::Missing;
        check(&format!("settings-go-key-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Keys(KeyMsg::Open));
        s.keys.status = KeyStatus::Stored;
        s.keys.confirming = true;
        check(&format!("settings-deepseek-confirm-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Shortcuts, theme);
        let at = s.settings.bindings().index["new_thread"];
        s.update(Msg::Preference(Preference::Shortcut(BindingEdit::Record(
            at, false,
        ))));
        check(&format!("settings-recorder-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Shortcuts, theme);
        let at = s.settings.bindings().index["new_thread"];
        s.page.recorder = Some(Recorder {
            at,
            adding: false,
            error: false,
            keys: vec![Chord::parse("mod+k").expect("chord")],
            conflict: "Search threads".into(),
        });
        check(&format!("settings-recorder-conflict-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Threads, theme);
        s.update(Msg::Preference(Preference::Ask(Confirmation::Bypass)));
        check(&format!("settings-confirm-bypass-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Accounts(Agent::Codex));
        if let Some(a) = s.settings.accounts.first() {
            let id = a.id;
            s.update(Msg::Rename(Some(id)));
        }
        check(&format!("settings-accounts-rename-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Shortcuts, theme);
        let at = s.settings.bindings().index["new_thread"];
        s.settings
            .rebind(at, &[Chord::parse("mod+shift+n").expect("chord")]);
        s.update(Msg::Preference(Preference::Shortcut(BindingEdit::Filter(
            "new".into(),
        ))));
        check(&format!("settings-shortcuts-filtered-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Shortcuts, theme);
        s.page.filter = "No such command".into();
        check(&format!("settings-shortcuts-empty-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Storage, theme);
        s.page.sizes = Some(Default::default());
        check(&format!("settings-storage-empty-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Archive, theme);
        s.page.archive = Some(vec![]);
        check(&format!("settings-archive-empty-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Appearance, theme);
        s.update(Msg::Picture(PictureAction::Open));
        check(&format!("settings-picture-empty-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Appearance, theme);
        s.settings.pictures.background = "pictures/sample.png".into();
        s.settings.pictures.background_opacity = 0.25;
        s.settings.pictures.background_blur = 8.;
        s.pictures.size = (640., 400.);
        let mut pixels = Vec::with_capacity(64 * 40 * 4);
        for y in 0..40u8 {
            for x in 0..64u8 {
                pixels.extend_from_slice(&[40 + x * 3, 90 + y * 3, 180, 255]);
            }
        }
        let spec = background_spec(&s.settings.pictures, false, s.pictures.size, 1.);
        s.pictures.loaded.push(LoadedPicture {
            spec,
            image: Bitmap::from_rgba(64, 40, pixels),
        });
        s.update(Msg::Picture(PictureAction::Open));
        check(&format!("settings-picture-{tag}"), s, w, h);
    }
}

#[test]
#[cfg(target_os = "macos")]
fn a_chosen_font_shows_in_the_open_window() {
    let mut h = window_of(settings_sample(Section::General, Theme::Light), 1080., 720.);
    let mut look = |font: &str, theme| {
        h.app.s.settings.appearance.interface_font = font.into();
        h.app.s.settings.prefs.theme = theme;
        h.app.s.design.revision += 1;
        h.advance(std::time::Duration::from_millis(500));
        h.snapshot().pixels.clone()
    };
    let mut before = look("", Theme::Light);
    for font in ["Helvetica Neue", "Courier New", "Arial"] {
        let shown = look(font, Theme::Light);
        assert!(before != shown, "{font}");
        look(font, Theme::Dark);
        assert!(shown == look(font, Theme::Light), "{font}");
        before = shown
    }
}

#[test]
fn a_long_font_menu_shows_its_options_at_every_scroll_position() {
    use cpui::accesskit::Role;
    let mut s = settings_sample(Section::Appearance, Theme::Light);
    s.design.families = (0..200).map(|i| format!("Family {i:03}")).collect();
    s.update(Msg::Preference(Preference::Menu(Setting::InterfaceFont)));
    let mut h = window_of(s, 1080., 720.);
    h.settle();
    let at = h.get(Role::Button, "Family 005").rect();
    let at = (at.x + 20., at.y + 10.);
    h.scroll_at(at, 0., 100. * 28.);
    h.settle();
    shot(&mut h, "font-middle");
    assert!(h.find(Role::Button, "Family 100").is_some());
    h.scroll_at(at, 0., 1e5);
    h.settle();
    shot(&mut h, "font-end");
    h.type_text("family 1");
    h.settle();
    shot(&mut h, "font-filter");
    h.scroll_at(at, 0., 1e5);
    h.settle();
    h.click(Role::Button, "Family 199");
    h.settle();
    assert_eq!(h.app.s.settings.appearance.interface_font, "Family 199");
}
