use super::*;
use nimbeam_core::{Appearance, Pictures, ReduceMotion, Settings};
fn lightness(rgba: u32) -> f32 {
    let [r, g, b, _] = rgba.to_be_bytes().map(|x| {
        let v = x as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
}
#[test]
fn theme_contrast_and_per_mode_overrides_survive_a_settings_round_trip() -> serde_json::Result<()> {
    for t in THEMES.iter() {
        for dark in [true, false] {
            let p = t.mode(dark);
            let bg = lightness(p.rgba[0]);
            for (tone, ratio) in [(5, 4.5), (8, 3.)] {
                let text = lightness(p.rgba[tone]);
                assert!(bg.max(text) / bg.min(text) >= ratio);
            }
        }
    }
    let mut s = State::default();
    let dir = TempDir::new();
    fs::write(
        dir.path("Mine.json"),
        r##"{"base":"Nord","accent":"#00cafe","dark":{"line":"#123456"}}"##,
    )
    .expect("theme");
    fs::write(dir.path("Broken.json"), "{").expect("invalid theme");
    let result = collect_design(dir.root(), false, None);
    assert_eq!(result.themes.len(), 1);
    s.design.themes = result.themes;
    s.settings = serde_json::from_str(
        r##"{"prefs":{"theme":"System"},"appearance":{"dark_theme":"Mine","colors":{"dark":{"accent":"#1234ab80","text":"#xyzxyz"}},"reduce_motion":false,"line_height":1.2}}"##,
    )?;
    let saved: Settings = serde_json::from_slice(&serde_json::to_vec(&s.settings)?)?;
    assert!(
        saved.appearance == s.settings.appearance
            && saved.appearance.reduce_motion == ReduceMotion::Off
    );
    let dark = s.palette(true);
    assert_eq!(dark.rgba[3], 0x123456ff);
    assert_eq!(dark.rgba[9], 0x1234ab80);
    assert_eq!(dark.rgba[5], palette("Nord", true, &[]).rgba[5]);
    assert_eq!(s.palette(false).rgba[9], 0x205bd5ff);
    Ok(())
}
#[test]
fn appearance_choices_and_confirmed_reset_at_the_smallest_window_leave_other_preferences_alone() {
    let mut s = sample();
    s.settings.prefs.confirm_quit = false;
    s.settings.appearance.sidebar_width = 9999;
    s.settings.appearance.interface_size = 9999;
    s.show_section(Section::Appearance);
    s.design.families = vec!["Avenir Next".into(), "Menlo".into()];
    s.update(Msg::Preference(Preference::Appearance(
        Setting::LightTheme,
        "Paper".into(),
    )));
    assert!(
        s.settings.appearance.light_theme == "Paper"
            && s.settings.appearance.dark_theme == "Nimbeam"
    );
    s.update(Msg::Preference(Preference::Appearance(
        Setting::Accent,
        "#7140b6".into(),
    )));
    assert_eq!(accent_hex(&s), "#7140b6");
    s.update(Msg::Preference(Preference::Filter("men".into())));
    s.update(Msg::Preference(Preference::Appearance(
        Setting::InterfaceFont,
        "Menlo".into(),
    )));
    assert_eq!(s.settings.appearance.interface_font, "Menlo");
    s.update(Msg::Preference(Preference::Ask(
        Confirmation::ResetAppearance,
    )));
    assert!(
        s.page.confirm == Some(Confirmation::ResetAppearance)
            && s.settings.appearance.light_theme == "Paper"
    );
    s.update(Msg::Preference(Preference::Confirm(
        Confirmation::ResetAppearance,
    )));
    assert!(
        s.settings.appearance == Appearance::default()
            && !s.settings.prefs.confirm_quit
            && s.save_settings
    );
}
#[test]
#[cfg(target_os = "macos")]
fn a_registered_face_keeps_selection_boxes_and_prompt_offsets_aligned_across_chinese_fallback() {
    use cpui::{Font, FontSet, FontSpec, FontSystem, TextDirection};
    let mut set = FontSet::default();
    let face = FontSpec::Name("Avenir Next".into());
    assert!(face.check().is_ok());
    set.ui.insert(0, face);
    let fonts = FontSystem::new(&set).expect("registered font");
    let text = "Hello 你好!";
    let font = Font::ui(16.);
    let xs = file_metrics(&fonts, text, font, 0.);
    let mut boxes = Vec::new();
    fonts.selection_spans(font, text, TextDirection::Ltr, 6..12, |l, r| {
        boxes.push((l, r))
    });
    assert_eq!(xs.len(), text.len() + 1);
    assert_eq!(boxes.len(), 1);
    assert!((boxes[0].0 - xs[6]).abs() < 0.1 && (boxes[0].1 - xs[12]).abs() < 0.1);
    assert_eq!(fonts.index_at(font, text, TextDirection::Ltr, xs[9]), 9);
}
#[test]
fn picture_settings_round_trip_sparse_json_and_bound_the_render_size() -> serde_json::Result<()> {
    #[cfg(unix)]
    {
        assert_eq!(
            PathBuf::from(picture_path("/data", "~/photo.jpg")),
            std::env::home_dir().expect("home").join("photo.jpg")
        );
        assert_eq!(
            picture_path("/data", "pictures/file.png"),
            "/data/pictures/file.png"
        );
        assert_eq!(picture_path("/data", "/image.png"), "/image.png");
    }
    let defaults: Settings = serde_json::from_str("{}")?;
    assert!(defaults.pictures.background.is_empty() && defaults.pictures.opacity() == 0.12);
    let mut s = State {
        settings: serde_json::from_str(
            r#"{"pictures":{"background":"a.jpg","background_dark":"b.png","agents":{"Codex":"c.webp"},"background_blur":1e100,"background_opacity":-3}}"#,
        )?,
        ..Default::default()
    };
    let p: Pictures = serde_json::from_slice(&serde_json::to_vec(&s.settings.pictures)?)?;
    assert!(p.backdrop(false) == "a.jpg" && p.backdrop(true) == "b.png" && p.opacity() == 0.);
    s.pictures.size = (5120., 2880.);
    let wanted = wanted_pictures(&s, 2.);
    assert!(
        wanted.len() == 2
            && wanted[1].use_for == PictureUse::Agent(Agent::Codex)
            && wanted[1].path == "c.webp"
    );
    assert!(wanted[0].w == 2560 && wanted[0].h == 1440 && wanted[0].blur == 50);
    Ok(())
}
#[test]
fn an_imported_picture_survives_moving_the_original_and_a_broken_replacement() {
    let dir = TempDir::new();
    let png = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 123, 64, 232, 221, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 0, 4, 255,
        1, 7, 0, 1, 255, 226, 35, 158, 89, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let path = dir.path("photo.png");
    fs::write(&path, png).expect("photo");
    let request = PictureWork {
        spec: PictureSpec {
            use_for: PictureUse::Background(false),
            path: path.clone(),
            w: 4,
            h: 2,
            fit: 2,
            scale: 1.,
            blur: 0,
            dark: false,
        },
        data: dir.path("nimbeam"),
        source: path.clone(),
        original: Some(String::new()),
        pixels: vec![],
    };
    let saved = read_picture(request.clone());
    assert!(saved.spec.path.starts_with("pictures/") && saved.pixels.len() == 32);
    assert!(saved.pixels[0] == 255 && saved.pixels[6] == 255 && saved.pixels[16] == 255);
    fs::remove_file(&path).expect("remove");
    fs::write(&path, "broken picture").expect("replace");
    assert!(read_picture(request).pixels.is_empty());
    let source = picture_path(&saved.data, &saved.spec.path);
    assert_eq!(fs::read(&source).expect("saved image"), png);
    let blurred = read_picture(PictureWork {
        spec: PictureSpec {
            blur: 1,
            ..saved.spec
        },
        data: saved.data,
        source,
        original: None,
        pixels: vec![],
    });
    assert!(blurred.pixels[0] < 255 && blurred.pixels[0] > 0);
}
#[test]
fn an_svg_icon_is_whole_and_follows_the_theme() {
    let dir = TempDir::new();
    let path = dir.path("icon.svg");
    let text = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 1"><path d="M0 0h2v1H0z"/></svg>"#;
    fs::write(&path, text).expect("icon");
    let draw = |use_for, dark| {
        read_picture(PictureWork {
            spec: PictureSpec {
                use_for,
                path: path.clone(),
                w: 4,
                h: 4,
                fit: 1,
                scale: 1.,
                blur: 0,
                dark,
            },
            data: dir.path("nimbeam"),
            source: path.clone(),
            original: Some(String::new()),
            pixels: vec![],
        })
    };
    let light = draw(PictureUse::Icon, false);
    assert!(light.spec.path.ends_with(".svg"));
    assert_eq!(light.pixels[..4], [0; 4]);
    assert_eq!(light.pixels[16..20], [0x15, 0x17, 0x1c, 255]);
    assert_eq!(
        draw(PictureUse::Icon, true).pixels[16..20],
        [0xe6, 0xe8, 0xec, 255]
    );
    assert!(draw(PictureUse::Background(false), false).pixels.is_empty());
}
#[test]
fn the_background_popup_edits_settings_and_escape_returns_to_appearance() {
    let mut s = State::default();
    s.settings.pictures.background = "wall.png".into();
    s.pictures.size = (527., 460.);
    s.pictures.loaded.push(LoadedPicture {
        spec: wanted_pictures(&s, 1.)[0].clone(),
        image: None,
    });
    s.show_section(Section::Appearance);
    s.update(Msg::Picture(PictureAction::Open));
    assert_eq!(s.pictures.edit, Some(false));
    s.update(Msg::Picture(PictureAction::Opacity(
        s.settings.pictures.opacity() + 0.05,
    )));
    assert_eq!((s.settings.pictures.opacity() * 100.).round(), 17.);
    s.update(Msg::Picture(PictureAction::Fit("tile".into())));
    s.update(Msg::Picture(PictureAction::Area("window".into())));
    assert!(
        s.save_settings
            && s.settings.pictures.background_fit == "tile"
            && s.settings.pictures.background_area == "window"
    );
    assert_eq!(s.picture_place(900., 700.).w, 900.);
    escape(&mut s);
    assert!(s.in_settings && s.pictures.edit.is_none());
    escape(&mut s);
    s.settings.pictures.background_area = "conversation".into();
    assert_eq!(s.picture_place(900., 700.).w, 644.);
}
