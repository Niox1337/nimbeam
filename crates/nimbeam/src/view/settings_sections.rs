use super::common::digits;
use super::palettes::*;
use super::theme::{Face, Look, caption};
use super::widgets::*;
use crate::{SECTIONS, Section};
use cpui::{Response, Ui};
use nimbeam_core::ThreadSize;

pub const VERSION: &str = "0.1.0";
pub fn sections(
    ui: &mut Ui<'_>,
    look: &Look,
    sidebar_width: f32,
    current: Section,
) -> (bool, Option<Section>) {
    ui.column()
        .w(sidebar_width)
        .h_fill()
        .p(10)
        .pt(0)
        .gap(8)
        .children(|ui| {
            let back = ui
                .row()
                .w_fill()
                .h(45)
                .items_end()
                .justify_end()
                .pr(2)
                .pb(6)
                .drag_window()
                .children(|ui| icon_button(ui, look, "chevron.left", "Back to Timeline").clicked());
            let mut chosen = None;
            let alpha = arriving(ui);
            ui.scroll().fill().opacity(alpha).children(|ui| {
                ui.column().w_fill().gap(2).children(|ui| {
                    for section in SECTIONS.into_iter().filter(|s| !s.is_page()) {
                        let on = current == section;
                        let h = look.spacing(32.);
                        let r = menu_item(ui, look, on, 8.).h(h).w_fill().children(|ui| {
                            caption(
                                ui,
                                look,
                                section.label(),
                                13.,
                                if on { Face::Semibold } else { Face::Regular },
                                INK,
                            );
                            action(ui, section.label(), on, h)
                        });
                        if r.clicked() {
                            chosen = Some(section)
                        }
                    }
                });
            });
            (back, chosen)
        })
}
pub fn setting_row<R>(
    ui: &mut Ui<'_>,
    look: &Look,
    label: &str,
    control: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    ui.row()
        .w_fill()
        .h(look.spacing(40.))
        .items_center()
        .gap(6)
        .px(8)
        .children(|ui| {
            menu_text(ui, look, label, INK, Face::Regular);
            control(ui)
        })
}
pub fn switch_row(ui: &mut Ui<'_>, look: &Look, label: &str, on: bool) -> Response {
    setting_row(ui, look, label, |ui| on_off(ui, look, label, on))
}
pub fn value_row(ui: &mut Ui<'_>, look: &Look, label: &str, value: &str, open: bool) -> Response {
    let r = setting_row(ui, look, label, |ui| {
        menu_item(ui, look, open, 8.)
            .size(176, MENU_H)
            .when(!open, |st| st.bg(look.color(MIST)))
            .focus_within(|st| st.ring(1, look.color(ACCENT)))
            .gap(6)
            .children(|ui| {
                if label == "Accent" {
                    dot(ui, look, ACCENT, 12.)
                }
                caption(ui, look, value, 13., Face::Regular, INK)
                    .tabular_nums(true)
                    .w_fill();
                symbol(ui, look, "chevron.down", 10., FAINT);
                action(ui, &format!("{label}, {value}"), open, MENU_H)
            })
    });
    if !open
        && ui
            .font_system()
            .measure(look.font(13., Face::Regular, false), value)
            > 128.
    {
        hint_label(ui, look, &r, value, "");
    }
    r
}
pub fn option_row(ui: &mut Ui<'_>, look: &Look, label: &str, on: bool) -> Response {
    menu_row(ui, look, false).children(|ui| {
        menu_text(ui, look, label, INK, Face::Regular);
        menu_check(ui, look, on);
        action(ui, label, on, MENU_H)
    })
}
pub fn archived_row(
    ui: &mut Ui<'_>,
    look: &Look,
    id: u64,
    title: &str,
    folder: &str,
) -> (Response, Response) {
    ui.key(id, |ui| {
        ui.row()
            .w_fill()
            .h(52)
            .items_center()
            .gap(6)
            .px(8)
            .children(|ui| {
                ui.column().w_fill().gap(4).children(|ui| {
                    let name = caption(ui, look, title, 13., Face::Regular, INK)
                        .w_fill()
                        .line_height(17)
                        .response();
                    hint_label(ui, look, &name, title, "");
                    caption(ui, look, folder, 12., Face::Regular, FAINT)
                        .w_fill()
                        .line_height(15);
                });
                if id <= i64::MAX as u64 / 1_000_000
                    && let Some(epoch) = cpui::Date::new(1970, 1, 1)
                {
                    let date = epoch.add_days((id / 86_400_000) as i64);
                    digits(ui, look, &date.to_string(), 12., Face::Regular, SOFT);
                }
                (
                    icon_button(ui, look, "arrow.uturn.backward", "Restore thread"),
                    icon_button(ui, look, "trash", "Delete thread"),
                )
            })
    })
}

pub fn size_label(bytes: u64) -> String {
    match bytes {
        0 => "0 KB".into(),
        1..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// A thread in the list of sizes. A click opens it.
pub fn size_row(ui: &mut Ui<'_>, look: &Look, t: &ThreadSize, folder: &str) -> Response {
    let size = size_label(t.bytes);
    let r = menu_item(ui, look, false, 8.)
        .w_fill()
        .h(46)
        .gap(8)
        .children(|ui| {
            ui.column().w_fill().gap(2).children(|ui| {
                caption(ui, look, &t.title, 13., Face::Regular, INK)
                    .w_fill()
                    .line_height(17);
                caption(ui, look, folder, 12., Face::Regular, FAINT)
                    .w_fill()
                    .line_height(15);
            });
            if t.archived {
                symbol(ui, look, "archivebox", 13., FAINT)
            }
            digits(ui, look, &size, 12., Face::Regular, SOFT).w(72);
            let state = if t.archived { ", archived" } else { "" };
            action(ui, &format!("{}, {size}{state}", t.title), false, 46.)
        });
    hint_label(ui, look, &r, &t.title, "");
    r
}

pub fn font_rows(
    ui: &mut Ui<'_>,
    look: &Look,
    setting: &str,
    family: &str,
    label: &str,
    size: u64,
    open: bool,
) -> (Response, Option<u64>) {
    let family = if family.is_empty() { "System" } else { family };
    let menu = value_row(ui, look, setting, family, open);
    let change = setting_row(ui, look, label, |ui| {
        let name = label.to_ascii_lowercase();
        let smaller = icon_button(ui, look, "minus", &format!("Decrease {name}"));
        digits(ui, look, &format!("{size} pt"), 13., Face::Medium, SOFT)
            .text_align(cpui::Align::Center)
            .w(42)
            .line_height(18);
        let larger = icon_button(ui, look, "plus", &format!("Increase {name}"));
        if smaller.clicked() {
            size.checked_sub(1)
        } else if larger.clicked() {
            size.checked_add(1)
        } else {
            None
        }
    });
    (menu, change)
}

pub fn theme_option(ui: &mut Ui<'_>, look: &Look, dark: bool, t: &Swatch, on: bool) -> Response {
    let p = t.mode(dark);
    menu_row(ui, look, false).children(|ui| {
        ui.row()
            .size(46, 20)
            .center()
            .gap(3)
            .bg(colour(p.rgba[PAPER.slot as usize]))
            .border(1, look.color(LINE))
            .rounded(look.radius(4.))
            .children(|ui| {
                for tone in [INK, ACCENT, DONE] {
                    ui.row()
                        .size(8, 8)
                        .rounded(4)
                        .bg(colour(p.rgba[tone.slot as usize]))
                        .children(|_| {});
                }
            });
        menu_text(ui, look, &t.name, INK, Face::Regular);
        menu_check(ui, look, on);
        action(ui, &t.name, on, MENU_H)
    })
}

fn accent_options(ui: &mut Ui<'_>, look: &Look, chosen: &str) -> Option<&'static str> {
    let choices = if look.dark {
        [
            "#6d9bff", "#b799ff", "#f290c2", "#ff867c", "#f9a35d", "#dbc55e", "#5ac68b", "#54c7cc",
        ]
    } else {
        [
            "#205bd5", "#7140b6", "#ae3471", "#b73432", "#ad4c10", "#826600", "#19744c", "#08727b",
        ]
    };
    ui.row().w_fill().h(34).gap(4).center().children(|ui| {
        let mut selected = None;
        for text in choices {
            let on = text.eq_ignore_ascii_case(chosen);
            let r = menu_item(ui, look, false, 0.)
                .size(24, 26)
                .when(on, |st| st.ring(1, look.color(INK)))
                .center()
                .children(|ui| {
                    ui.row()
                        .size(20, 20)
                        .rounded(10)
                        .bg(colour(hex_color(text).unwrap_or_default()))
                        .children(|_| {});
                    action(ui, &format!("Accent {text}"), on, 26.)
                });
            hint_label(ui, look, &r, text, "");
            if r.clicked() {
                selected = Some(text)
            }
        }
        selected
    })
}

pub fn theme_menu(
    ui: &mut Ui<'_>,
    look: &Look,
    dark: bool,
    name: &str,
    own: &[Swatch],
    first: usize,
) -> Option<String> {
    let count = THEMES.len() + own.len();
    let start = first.min(count);
    let end = (start + (ui.window_size().1 / MENU_H) as usize + 8).min(count);
    let mut selected = None;
    space(ui, start);
    for t in THEMES.iter().chain(own).take(end).skip(start) {
        if ui
            .key(t.name.as_ref(), |ui| {
                theme_option(ui, look, dark, t, t.name == name)
            })
            .clicked()
        {
            selected = Some(t.name.to_string())
        }
    }
    space(ui, count - end);
    selected
}

fn space(ui: &mut Ui<'_>, count: usize) {
    if count > 0 {
        ui.row().w_fill().h(count as f32 * MENU_H).children(|_| {});
    }
}

/// The field at the top of a menu. True once its valid text is entered.
pub fn field_row(
    ui: &mut Ui<'_>,
    look: &Look,
    field: &mut String,
    hint: &str,
    label: &str,
    valid: bool,
    apply: Option<&str>,
) -> bool {
    let theme = cpui::Theme {
        foreground: look.color(if valid { INK } else { FAULT }),
        ..ui.theme()
    };
    ui.row()
        .w_fill()
        .h(36)
        .px(4)
        .gap(4)
        .items_center()
        .children(|ui| {
            let submitted = ui
                .row()
                .w_fill()
                .h(28)
                .rounded(look.radius(6.))
                .px(8)
                .bg(look.color(MIST))
                .focus_within(|st| st.ring(1, look.color(ACCENT)))
                .children(|ui| {
                    ui.with_theme(theme, |ui| {
                        ui.text_input(field)
                            .w_fill()
                            .h(28)
                            .unframed()
                            .placeholder(hint)
                            .aria_label(label)
                            .submitted()
                    })
                });
            valid
                && apply
                    .is_some_and(|a| icon_button(ui, look, "checkmark", a).clicked() || submitted)
        })
}

pub fn appearance_menu(
    ui: &mut Ui<'_>,
    look: &Look,
    field: &mut String,
    hex: bool,
    chosen: &str,
    families: &[String],
    first: usize,
) -> Option<String> {
    let apply = if hex {
        let valid = hex_color(field).is_some();
        let label = "Accent colour";
        field_row(
            ui,
            look,
            field,
            "#rrggbb",
            label,
            valid,
            Some("Apply accent"),
        )
    } else {
        field_row(ui, look, field, "Filter fonts", "Filter fonts", true, None)
    };
    if hex {
        if !field.is_empty() && hex_color(field).is_none() {
            ui.row().w_fill().px(8).py(4).children(|ui| {
                caption(
                    ui,
                    look,
                    "Use a hex colour such as #205bd5",
                    12.,
                    Face::Regular,
                    FAULT,
                );
            });
        }
        let preset = accent_options(ui, look, chosen);
        let default = option_row(ui, look, "Theme default", chosen.is_empty());
        if default.clicked() {
            return Some(String::new());
        }
        if apply && hex_color(field).is_some() {
            return Some(field.clone());
        }
        return preset.map(str::to_owned);
    }
    let mut selected = option_row(ui, look, "System", chosen.is_empty())
        .clicked()
        .then(String::new);
    let filter = field.to_ascii_lowercase();
    let end = first.saturating_add((ui.window_size().1 / MENU_H) as usize + 8);
    let mut count = 0;
    for name in families {
        if !filter.is_empty() && !name.to_ascii_lowercase().contains(&filter) {
            continue;
        }
        if count == first {
            space(ui, first)
        }
        if (first..end).contains(&count)
            && ui
                .key(name, |ui| option_row(ui, look, name, name == chosen))
                .clicked()
        {
            selected = Some(name.clone());
        }
        count += 1;
    }
    if count == 0 && !filter.is_empty() {
        ui.row()
            .w_fill()
            .px(8)
            .h(MENU_H)
            .items_center()
            .children(|ui| {
                caption(ui, look, "No matching fonts", 12., Face::Regular, SOFT);
            });
    }
    space(ui, count.saturating_sub(end));
    selected
}

pub fn confirm_popup(
    ui: &mut Ui<'_>,
    look: &Look,
    title: &str,
    (accept, tone): (&str, Tone),
    warning: &str,
) -> Option<bool> {
    let (w, h) = ui.window_size();
    let dismiss = outside_dialog(ui, look);
    let width = 344.;
    let top = (h - if warning.is_empty() { 104. } else { 158. }) / 2.;
    popup(ui, look, (w - width) / 2., top, width, false, |ui| {
        ui.row()
            .w_fill()
            .h(48)
            .px(12)
            .items_center()
            .children(|ui| {
                super::theme::ink(ui, look, title, 14., Face::Semibold, INK, false)
                    .w_fill()
                    .aria_role(cpui::accesskit::Role::Heading);
            });
        if !warning.is_empty() {
            ui.column().w_fill().px(12).children(|ui| {
                super::theme::ink(ui, look, warning, 13., Face::Regular, SOFT, false).w_fill();
            });
        }
        ui.row()
            .w_fill()
            .justify_end()
            .gap(8)
            .px(12)
            .pt(12)
            .pb(8)
            .children(|ui| {
                let cancel = chip(ui, look, "Cancel", |_| {});
                let ok = main_button(ui, look, accept, tone);
                if dismiss || cancel.clicked() {
                    Some(false)
                } else if ok.clicks() == 1 {
                    Some(true)
                } else {
                    None
                }
            })
    })
    .0
}
