use super::palettes::*;
use super::theme::{Face, Look, caption};
use super::widgets::*;
use crate::{SECTIONS, Section};
use cpui::{Color, Response, Ui};

pub const VERSION: &str = "0.1.0";
pub fn sections(
    ui: &mut Ui<'_>,
    look: &Look,
    sidebar_width: f32,
    background: Color,
    current: Section,
) -> (bool, Option<Section>) {
    ui.column()
        .w(sidebar_width)
        .h_fill()
        .bg(background)
        .p(10)
        .pt(13)
        .gap(8)
        .children(|ui| {
            let back =
                ui.row().w_fill().justify_end().pr(2).pb(6).children(|ui| {
                    icon_button(ui, look, "chevron.left", "Back to Timeline").clicked()
                });
            let mut chosen = None;
            let alpha = arriving(ui);
            ui.column().w_fill().gap(2).opacity(alpha).children(|ui| {
                for section in SECTIONS {
                    let on = current == section;
                    let h = look.spacing(32.);
                    let r = menu_item(ui, look, on, 8.).h(h).w_fill().children(|ui| {
                        caption(ui, look, section.label(), 13., Face::Regular, INK);
                        action(ui, section.label(), on, h)
                    });
                    if r.clicked() {
                        chosen = Some(section)
                    }
                }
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
    setting_row(ui, look, label, |ui| {
        menu_item(ui, look, open, 8.)
            .size(176, MENU_H)
            .gap(6)
            .children(|ui| {
                if label == "Accent" {
                    dot(ui, look, ACCENT, 12.)
                }
                menu_text(ui, look, value, SOFT, Face::Regular);
                symbol(ui, look, "chevron.down", 10., FAINT);
                action(ui, &format!("{label}, {value}"), open, MENU_H)
            })
    })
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
    let folder = std::path::Path::new(folder)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(folder);
    ui.key(id, |ui| {
        ui.row()
            .w_fill()
            .h(52)
            .items_center()
            .gap(6)
            .px(8)
            .children(|ui| {
                ui.column().w_fill().gap(4).children(|ui| {
                    caption(ui, look, title, 13., Face::Regular, INK)
                        .w_fill()
                        .line_height(17);
                    caption(ui, look, folder, 12., Face::Regular, FAINT)
                        .w_fill()
                        .line_height(15);
                });
                if id <= i64::MAX as u64 / 1_000_000
                    && let Some(epoch) = cpui::Date::new(1970, 1, 1)
                {
                    let date = epoch.add_days((id / 86_400_000) as i64);
                    caption(ui, look, &date.to_string(), 12., Face::Regular, FAINT);
                }
                (
                    icon_button(ui, look, "arrow.uturn.backward", "Restore thread"),
                    icon_button(ui, look, "trash", "Delete thread"),
                )
            })
    })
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
        caption(ui, look, &format!("{size} pt"), 13., Face::Medium, SOFT)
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
            .bg(colour(p.rgba[PAPER.slot]))
            .border(1, look.color(LINE))
            .rounded(look.radius(4.))
            .children(|ui| {
                for tone in [INK, ACCENT, DONE] {
                    ui.row()
                        .size(8, 8)
                        .rounded(4)
                        .bg(colour(p.rgba[tone.slot]))
                        .children(|_| {});
                }
            });
        menu_text(ui, look, &t.name, INK, Face::Regular);
        menu_check(ui, look, on);
        action(ui, &t.name, on, MENU_H)
    })
}

pub fn accent_options(ui: &mut Ui<'_>, look: &Look) -> Option<&'static str> {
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
            let r = menu_item(ui, look, false, 0.)
                .size(24, 26)
                .center()
                .children(|ui| {
                    ui.row()
                        .size(20, 20)
                        .rounded(10)
                        .bg(colour(hex_color(text).unwrap_or_default()))
                        .children(|_| {});
                    action(ui, &format!("Accent {text}"), false, 26.)
                });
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

pub fn appearance_menu(
    ui: &mut Ui<'_>,
    look: &Look,
    field: &mut String,
    hex: bool,
    chosen: &str,
    families: &[String],
    first: usize,
) -> Option<String> {
    let valid = hex_color(field).is_some();
    let theme = cpui::Theme {
        foreground: look.color(if hex && !valid { FAULT } else { INK }),
        ..ui.theme()
    };
    let apply = ui
        .row()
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
                .children(|ui| {
                    ui.with_theme(theme, |ui| {
                        ui.text_input(field)
                            .w_fill()
                            .h(28)
                            .unframed()
                            .placeholder(if hex { "#rrggbb" } else { "Filter fonts" })
                            .aria_label(if hex { "Accent colour" } else { "Filter fonts" })
                            .submitted()
                    })
                });
            hex && valid
                && (icon_button(ui, look, "checkmark", "Apply accent").clicked() || submitted)
        });
    if hex {
        let preset = accent_options(ui, look);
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
    space(ui, count.saturating_sub(end));
    selected
}

pub fn confirm_popup(
    ui: &mut Ui<'_>,
    look: &Look,
    title: &str,
    accept: &str,
    warning: &str,
) -> Option<bool> {
    let (w, h) = ui.window_size();
    let dismiss = outside(ui);
    popup(ui, look, (w - 300.) / 2., h / 2. - 50., 300., false, |ui| {
        ui.row()
            .w_fill()
            .h(48)
            .px(12)
            .items_center()
            .children(|ui| {
                caption(ui, look, title, 14., Face::Semibold, INK)
                    .aria_role(cpui::accesskit::Role::Heading);
            });
        if !warning.is_empty() {
            ui.column().w_fill().px(12).children(|ui| {
                super::theme::ink(ui, look, warning, 13., Face::Regular, SOFT, false).w_fill();
            });
        }
        ui.row().w_fill().justify_end().gap(8).p(6).children(|ui| {
            let cancel = chip(ui, look, "Cancel", |_| {});
            let ok = chip(ui, look, accept, |_| {});
            if dismiss || cancel.clicked() {
                Some(false)
            } else if ok.clicked() {
                Some(true)
            } else {
                None
            }
        })
    })
    .0
}
