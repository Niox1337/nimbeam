use crate::{
    shots::{audit, sample, shot, window_of},
    *,
};
use cpui::Bitmap;
use nimbeam_core::{Agent, Chord, Theme, Thread};

fn settings_sample(section: Section, theme: Theme) -> State {
    let mut s = sample();
    s.settings.prefs.theme = theme;
    s.settings.prefs.folder = "/work/parser".into();
    s.settings.prefs.editor = "Visual Studio Code".into();
    s.page.editors = vec!["Visual Studio Code".into(), "Cursor".into(), "Zed".into()];
    s.page.data = "/Users/alex/Library/Application Support/Nimbeam".into();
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
            s.page.archive.push(Thread::new(id, title, setup));
        }
    }
    s
}

fn sizes_and_themes() -> [(&'static str, Theme, f32, f32); 2] {
    [
        ("light-lg", Theme::Light, 1080., 720.),
        ("dark-sm", Theme::Dark, 760., 460.),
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
fn settings_overlays_shots() {
    for (tag, theme, w, h) in sizes_and_themes() {
        let mut s = settings_sample(Section::General, theme);
        s.page.config.problem = "config.json: theme is not valid".into();
        s.update(Msg::Preference(Preference::Menu(Setting::Mode)));
        check(&format!("settings-menu-mode-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Appearance, theme);
        s.update(Msg::Preference(Preference::Menu(Setting::LightTheme)));
        check(&format!("settings-menu-theme-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Appearance, theme);
        s.update(Msg::Preference(Preference::Menu(Setting::Accent)));
        check(&format!("settings-menu-accent-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Appearance, theme);
        s.update(Msg::Preference(Preference::Menu(Setting::InterfaceFont)));
        check(&format!("settings-menu-font-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Accounts(Agent::Codex));
        check(&format!("settings-accounts-{tag}"), s, w, h);

        let mut s = settings_sample(Section::Agents, theme);
        s.update(Msg::Keys(KeyMsg::Open));
        s.keys.status = KeyStatus::Missing;
        s.update(Msg::Keys(KeyMsg::Type(b"sk-secret-key".to_vec())));
        check(&format!("settings-deepseek-key-{tag}"), s, w, h);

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

        let mut s = settings_sample(Section::General, theme);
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

        let mut s = settings_sample(Section::Archive, theme);
        s.page.archive.clear();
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
