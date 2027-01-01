use super::{
    code::code_block,
    inline::Files,
    markdown::{MarkdownCache, Reply, Shown, Source, markdown},
    palettes::*,
    reply::{pieces, render_row},
    theme::{AppearanceExt, Look},
    widgets::icon_button,
};
use crate::select::Pick;
use cpui::{App, Key, Ui};
#[cfg(target_os = "macos")]
use cpui::{FontSystem, TextDirection};
use cpui_test::{Harness, Role, Setup};
use nimbeam_core::{Appearance, ReduceMotion};

#[test]
fn theme_contrast_and_per_mode_overrides_survive_a_settings_round_trip() {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let lightness = |value| {
        let c = colour(value);
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b) + 0.05
    };
    for t in THEMES {
        for dark in [true, false] {
            let p = t.mode(dark);
            let bg = lightness(p.rgba[PAPER.slot as usize]);
            for tone in [INK, FAINT] {
                let text = lightness(p.rgba[tone.slot as usize]);
                assert!(bg.max(text) / bg.min(text) >= if tone == INK { 4.5 } else { 3. });
            }
        }
    }
    let own = theme_file(
        "Mine",
        r##"{"base":"Nord","accent":"#00cafe","dark":{"line":"#123456"}}"##,
    )
    .expect("theme");
    assert!(theme_file("Broken", "{").is_none());
    let appearance:Appearance=serde_json::from_str(r##"{"dark_theme":"Mine","colors":{"dark":{"accent":"#1234ab80","text":"#xyzxyz"}},"reduce_motion":false,"line_height":1.2}"##).expect("appearance");
    let saved: Appearance =
        serde_json::from_slice(&serde_json::to_vec(&appearance).expect("encode")).expect("decode");
    assert_eq!(saved, appearance);
    assert_eq!(saved.reduce_motion, ReduceMotion::Off);
    let dark = saved.palette(true, std::slice::from_ref(&own));
    assert_eq!(dark.rgba[LINE.slot as usize], 0x123456ff);
    assert_eq!(dark.rgba[ACCENT.slot as usize], 0x1234ab80);
    assert_eq!(
        dark.rgba[INK.slot as usize],
        palette("Nord", true, &[]).rgba[INK.slot as usize]
    );
    assert_eq!(
        saved.palette(false, &[own]).rgba[ACCENT.slot as usize],
        0x205bd5ff
    )
}

struct Transcript {
    look: Look,
    entries: Vec<Shown>,
    pick: Pick,
    opened: Option<String>,
    offset: f32,
    reveal: bool,
}
impl App for Transcript {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let texts: Vec<_> = (self.entries.iter())
            .map(|shown| shown.text(Source::Kept, 1))
            .collect();
        let mut rows = vec![];
        for (at, &text) in texts.iter().enumerate() {
            let width = ui.available_width();
            pieces(ui, &self.look, text, width, |row, part| {
                rows.push((at, row, part))
            })
        }
        let mut opened = None;
        self.pick.begin(ui);
        let list = ui
            .list(rows.len())
            .estimated_row_height(24)
            .fill()
            .show(|ui, k| {
                let (at, row, part) = rows[k];
                let link = render_row(
                    ui,
                    &self.look,
                    &mut self.pick,
                    at,
                    texts[at].reply(),
                    row,
                    part,
                );
                opened = link.or(opened)
            });
        if std::mem::take(&mut self.reveal) {
            let (node, _) = self.pick.hits[self.pick.current];
            let row = rows
                .iter()
                .position(|r| (r.0, r.1) == (node.entry, node.row));
            ui.scroll_to_row(&list, row.expect("hit"))
        }
        self.pick.finish(ui, &texts, &list);
        self.offset = ui.scroll_offset(&list);
        if let Some(link) = opened {
            self.opened = Some(link.to_owned())
        }
    }
}
fn transcript(entries: Vec<Reply>) -> Harness<Transcript> {
    let look = Look::of(&Appearance::default(), false, 14, &[]);
    let mut h = Harness::with(
        Setup::new()
            .size(760, 620)
            .theme(look.theme())
            .fonts(look.fonts.clone()),
        Transcript {
            look,
            entries: entries.into_iter().map(Shown::new).collect(),
            pick: Pick::default(),
            opened: None,
            offset: 0.,
            reveal: false,
        },
    );
    h.settle();
    h
}
#[test]
fn words_are_chosen_with_the_mouse_and_copied_with_the_keyboard() {
    let text = "Choose these words";
    let mut h = transcript(vec![markdown(7, text, &Files::default())]);
    let r = h.get(Role::Label, text).rect();
    let y = r.y + r.h / 2.;
    h.press_at((r.x + 60., y));
    assert!(h.app.pick.held);
    h.move_to((r.right() - 1., y));
    h.release_at((r.right() - 1., y));
    assert!(!h.app.pick.held);
    let copy = h.key(Key::Copy).clipboard.expect("selected suffix");
    assert!(!copy.is_empty() && copy != text && text.ends_with(&copy));
    let at = (r.x + 2., y);
    h.click_at(at);
    h.click_at(at);
    assert_eq!(h.key(Key::Copy).clipboard.as_deref(), Some("Choose"));
    h.click_at(at);
    assert_eq!(h.key(Key::Copy).clipboard.as_deref(), Some(text));
    h.click_at((r.x + 40., y));
    assert!(h.app.pick.from.is_none())
}

#[test]
fn dragging_the_scrollbar_scrolls_without_selecting_text() {
    let mut h = transcript(vec![markdown(7, &"line\n".repeat(80), &Files::default())]);
    let thumb = (755., 14.);
    h.move_to(thumb);
    h.settle();
    h.press_at(thumb);
    assert!(!h.app.pick.held);
    h.move_to((680., 180.));
    h.release_at((680., 180.));
    assert!(h.app.offset > 0.);
    assert!(h.app.pick.from.is_none());
}

#[test]
fn find_crosses_colours_and_dragging_a_link_selects_without_opening() {
    let mut cache = MarkdownCache::default();
    let files = Files::default();
    cache.update(7, 1, "Visit [exa", &files);
    let middle = "line\n".repeat(40);
    let rest = format!("mple](https://example.org) now\n{middle}```python\nprint('example')\n```");
    let reply = cache.update(7, 2, &format!("Visit [exa{rest}"), &files);
    let reply = reply.text(Source::Kept, 1);
    let mut h = transcript(vec![markdown(7, &format!("Visit [exa{rest}"), &files)]);
    h.app.pick.find(&[reply], "visit example");
    assert_eq!(h.app.pick.hits.len(), 1);
    h.resize(760, 460);
    h.app.pick.find(&[reply], "example");
    h.app.reveal = true;
    h.settle();
    let r = h.get(Role::Link, "example").rect();
    let y = r.y + r.h / 2.;
    h.click(Role::Link, "example");
    assert_eq!(h.app.opened.take().as_deref(), Some("https://example.org"));
    h.drag_at((r.x + 1., y), (r.right() - 1., y));
    assert!(h.app.opened.is_none());
    assert_eq!(h.key(Key::Copy).clipboard.as_deref(), Some("example"));
    assert_eq!(h.app.pick.hits.len(), 2);
    h.app.pick.current = 1;
    h.app.reveal = true;
    h.settle();
    assert!(h.app.offset > 0.);
}
#[test]
fn tool_output_uses_selectable_web_links_without_making_commands_clickable() {
    let output = "URL=https://example.org/test.";
    let source = format!("https://command.org\n{output}");
    let mut h = transcript(vec![code_block(1, "shell", &source, output)]);
    assert!(h.find(Role::Link, "https://command.org").is_none());
    h.click(Role::Link, "https://example.org/test");
    assert_eq!(h.app.opened.as_deref(), Some("https://example.org/test"))
}
#[test]
fn a_button_without_text_shows_its_name_once_the_pointer_rests_on_it() {
    struct Button(Look);
    impl App for Button {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            icon_button(ui, &self.0, "plus", "Claude");
        }
    }
    let look = Look::of(&Appearance::default(), false, 14, &[]);
    let mut h = Harness::with(
        Setup::new()
            .size(300, 120)
            .theme(look.theme())
            .motion(false),
        Button(look),
    );
    h.hover(Role::Button, "Claude");
    h.advance(std::time::Duration::from_nanos(449999999));
    assert!(h.all(Role::Tooltip).is_empty());
    h.advance(std::time::Duration::from_nanos(1));
    assert_eq!(h.all(Role::Tooltip).len(), 1);
    h.hover(Role::Button, "Claude");
    h.settle();
    assert_eq!(h.all(Role::Tooltip).len(), 1);
    h.leave();
    h.settle();
    assert!(h.all(Role::Tooltip).is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_registered_face_keeps_selection_boxes_and_prompt_offsets_aligned_across_chinese_fallback() {
    let appearance = Appearance {
        text_font: "Avenir Next".into(),
        ..Default::default()
    };
    let look = Look::of(&appearance, false, 16, &[]);
    let plain = Look::of(&Appearance::default(), false, 16, &[]);
    assert_ne!(look.fonts, plain.fonts);
    let font = look.font(16., super::theme::Face::Regular, true);
    let fonts = FontSystem::new(&look.fonts).expect("fonts");
    let text = "Hello 你好!";
    let dir = TextDirection::of(text);
    let x = |at| fonts.caret_x(font, text, dir, at);
    let mut boxes = Vec::new();
    fonts.selection_spans(font, text, dir, 6..12, |a, b| boxes.push((a, b)));
    assert_eq!(boxes.len(), 1);
    assert!((boxes[0].0 - x(6)).abs() < 0.1 && (boxes[0].1 - x(12)).abs() < 0.1);
    assert_eq!(fonts.index_at(font, text, dir, x(9)), 9);
}

#[test]
fn appearance_choices_and_confirmed_reset_at_the_smallest_window_leave_other_preferences_alone() {
    use super::{settings_sections::*, widgets::*};
    struct Page {
        a: Appearance,
        menu: Option<&'static str>,
        field: String,
        families: Vec<String>,
    }
    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let l = &Look::of(&self.a, false, 14, &[]);
            ui.column().w(440).children(|ui| {
                for (label, value) in [
                    ("Light theme", self.a.light_theme.as_str()),
                    ("Accent", &l.accent_hex()),
                    (
                        "Interface font",
                        if self.a.interface_font.is_empty() {
                            "System"
                        } else {
                            &self.a.interface_font
                        },
                    ),
                ] {
                    if value_row(ui, l, label, value, self.menu == Some(label)).clicked() {
                        self.menu = Some(label);
                        self.field.clear();
                    }
                }
                if chip(ui, l, "Reset appearance", |_| {}).clicked() {
                    self.menu = Some("Reset appearance")
                }
            });
            let Some(menu) = self.menu else { return };
            if menu == "Reset appearance" {
                if let Some(ok) = confirm_popup(ui, l, "Reset appearance?", ("Reset", INK), "") {
                    if ok {
                        self.a = Appearance::default()
                    }
                    self.menu = None;
                }
                return;
            }
            let value = menu_layer(ui, "menu", |ui, closed| {
                if closed {
                    self.menu = None
                }
                popup(ui, l, 192., 124., 248., false, |ui| {
                    if menu == "Light theme" {
                        theme_menu(ui, l, false, &self.a.light_theme, &[], 0)
                    } else {
                        appearance_menu(
                            ui,
                            l,
                            &mut self.field,
                            menu == "Accent",
                            &self.a.interface_font,
                            &self.families,
                            0,
                        )
                    }
                })
                .0
            });
            if let Some(value) = value {
                match menu {
                    "Light theme" => self.a.light_theme = value,
                    "Accent" => {
                        self.a.colors.light.insert("accent".into(), value);
                    }
                    _ => self.a.interface_font = value,
                }
                self.menu = None
            }
        }
    }
    let a = Appearance {
        sidebar_width: 9999,
        interface_size: 9999,
        ..Default::default()
    };
    let theme = Look::of(&a, false, 14, &[]).theme();
    let mut h = Harness::with(
        Setup::new().size(760, 460).motion(false).theme(theme),
        Page {
            a,
            menu: None,
            field: String::new(),
            families: vec!["Avenir Next".into(), "Menlo".into()],
        },
    );
    h.settle();
    h.click(Role::Button, "Light theme, Nimbeam");
    h.settle();
    h.click(Role::Button, "Paper");
    h.settle();
    assert_eq!(h.app.a.light_theme, "Paper");
    assert_eq!(h.app.a.dark_theme, "Nimbeam");
    let accent = Look::of(&h.app.a, false, 14, &[]).accent_hex();
    h.click(Role::Button, &format!("Accent, {accent}"));
    h.settle();
    h.click(Role::Button, "Accent #7140b6");
    h.settle();
    assert_eq!(Look::of(&h.app.a, false, 14, &[]).accent_hex(), "#7140b6");
    h.click(Role::Button, "Interface font, System");
    h.settle();
    h.click(Role::TextInput, "Filter fonts");
    h.type_text("men");
    h.settle();
    assert!(h.find(Role::Button, "Avenir Next").is_none());
    h.click(Role::Button, "Menlo");
    h.settle();
    assert_eq!(h.app.a.interface_font, "Menlo");
    h.click(Role::Button, "Reset appearance");
    h.settle();
    assert_eq!(h.app.a.light_theme, "Paper");
    h.click(Role::Button, "Reset");
    assert_eq!(h.app.a, Appearance::default());
}

#[test]
fn a_reply_written_in_pieces_has_the_rows_of_the_whole_text() {
    let text = "# One\n\nSome **bold *both*** and `co**de` ~~gone~~ [site](https://a.org) [^1]\nnext line\n\n- a\n  - b **c**\n  1. d\n- [x] done\n- [ ] open\n\n> quote\n> > inner\n\n```rust\n/* a\nb */\nfn f() {}\n```\n\n| a | b |\n|:-:|--:|\n| 1 | `2` |\n\n    indented\n\n你好 **世界**\n\n$$\nx^2\n$$\n\nIt costs $5 and $10 in $HOME/$USER, but $x + y + z + a + b$ and $n$th\n\n```mermaid\ngraph LR\n  A --> B\n```\n\n> [!WARNING]\n> careful\n\n[^1]: note\n\n~~~js\nlet a = `x\n";
    let files = Files::default();
    let fonts = cpui::FontSystem::new(&cpui::FontSet::default()).expect("fonts");
    let font = cpui::Font::new(cpui::FontKind::Ui, 14.);
    let rows = |reply: &Reply| -> Vec<String> {
        let show = |b: &super::markdown::Block| {
            let cells = b.cells.iter().map(|c| {
                let runs = c.runs.iter();
                let runs: Vec<_> = runs
                    .map(|r| format!("{:?}{}{:?}{}", r.range, r.style.slot, r.marks, r.link))
                    .collect();
                let lines = c.layout(&fonts, font, 120., 0);
                format!("{:?} {runs:?} {lines:?}", c.text)
            });
            let kind = match b.kind {
                super::markdown::Kind::Code { first } => first,
                super::markdown::Kind::Formula => 1000,
                super::markdown::Kind::Diagram(_) => 1001,
                _ => 0,
            };
            format!(
                "{kind} {} {} {:?}",
                b.quotes,
                b.inset,
                cells.collect::<Vec<_>>()
            )
        };
        reply.blocks.iter().map(show).collect()
    };
    for size in [1, 3, 7, 50] {
        let mut cache = MarkdownCache::default();
        cache.update(1, 0, "", &files);
        let mut end = 0;
        while end < text.len() {
            end = text.ceil_char_boundary((end + size).min(text.len()));
            if end % 5 == 0 {
                cache.settle(1)
            }
            let part = cache.update(1, end as u64, &text[..end], &files);
            assert_eq!(
                rows(part.text(Source::Kept, 1).reply()),
                rows(&markdown(1, &text[..end], &files)),
                "{size} {:?}",
                &text[..end]
            )
        }
    }
    let start = "```mermaid\ngraph LR\n  A --> B\n  B -->";
    let ended = format!("{start} C\n```\n\n```bash\ncargo test --quiet\ncargo run\n```");
    let mut cache = MarkdownCache::default();
    for (revision, text) in ["", start, &ended].into_iter().enumerate() {
        cache.update(1, revision as u64, text, &files);
    }
    let shown = cache.get(1).expect("reply").text(Source::Kept, 1);
    assert_eq!(rows(shown.reply()), rows(&markdown(1, &ended, &files)));
    let whole = markdown(1, text, &files);
    let runs = whole.blocks.iter().flat_map(|b| &b.cells[..]);
    let runs = runs.flat_map(|c| {
        c.runs
            .iter()
            .map(|r| (r.marks.math, &c.text[r.range.clone()]))
    });
    let formulas: Vec<_> = runs.filter(|(math, _)| *math).map(|(_, s)| s).collect();
    assert_eq!(formulas, ["$x + y + z + a + b$", "$n$"]);
    let drawn = |b: &super::markdown::Block| matches!(b.kind, super::markdown::Kind::Diagram(_));
    assert_eq!(whole.blocks.iter().filter(|b| drawn(b)).count(), 1);
}

#[test]
fn a_double_click_does_not_answer_the_question_that_follows() {
    use super::{palettes::INK, settings_sections::confirm_popup};
    struct Page(u8);
    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let l = &Look::of(&Appearance::default(), false, 14, &[]);
            if confirm_popup(ui, l, "Quit?", ("Quit", INK), "") == Some(true) {
                self.0 += 1
            }
        }
    }
    let mut h = Harness::new(Page(0));
    h.double_click(Role::Button, "Quit");
    assert_eq!(h.app.0, 1);
}
