use crate::view::{
    common::digits,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Sizing, Ui, accesskit::Role};
use nimbeam_core::Chord;
use nimbeam_locale::{t, tr};

fn key_names(keys: &[Chord]) -> String {
    keys.iter().map(key_label).collect::<Vec<_>>().join("  ·  ")
}

/// The label of a shortcut in the chosen language.
fn shown_label(label: &str) -> String {
    match label.strip_prefix("Open thread ") {
        Some(n) => t!("Open thread {n}", n),
        None => tr(label).into(),
    }
}

/// Display label for the Send shortcut preset.
pub(super) fn send_label(cmd: bool) -> &'static str {
    match (cmd, cfg!(target_os = "macos")) {
        (false, true) => "Return",
        (true, true) => "Command Return",
        (false, false) => "Enter",
        (true, false) => "Ctrl+Enter",
    }
}

/// Summary value shown in the General section for the Send shortcut.
pub(super) fn send_value(s: &State) -> String {
    if !send_custom(s) {
        return send_label(s.settings.prefs.send_with_cmd).into();
    }
    let label = shortcut(s, "Send");
    if label.is_empty() {
        String::from(t!("Unassigned"))
    } else {
        t!("Custom · {label}", label)
    }
}

/// Shortcut filter bar, grouped bindings and restore buttons.
pub(super) fn shortcut_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    ui.row()
        .w_fill()
        .h(32)
        .items_center()
        .gap(8)
        .children(|ui| {
            ui.row()
                .w_fill()
                .h(28)
                .rounded(look.radius(6.))
                .bg(look.color(MIST))
                .focus_within(|st| st.ring(1, look.color(ACCENT)))
                .px(8)
                .items_center()
                .children(|ui| {
                    field(ui, look, t!("Filter shortcuts"), &s.page.filter, |text| {
                        s.send(Msg::Preference(Preference::Shortcut(BindingEdit::Filter(
                            text,
                        ))))
                    });
                });
            let reset = chip(ui, look, t!("Reset shortcuts"), |_| {});
            on(s, reset, || {
                Msg::Preference(Preference::Ask(Confirmation::Shortcuts))
            });
        });
    let filter = folded_text(s.page.filter.trim());
    let mut group = "";
    let rows = &s.settings.bindings().rows;
    let key_font = look.font(13., Face::Medium, false);
    for (i, row) in rows.iter().enumerate() {
        if tab_command_disabled(s, &row.id) {
            continue;
        }
        let filtered_keys;
        let keys: &[Chord] = if row.id == "new_line" && row.keys == row.defaults {
            filtered_keys = row
                .keys
                .iter()
                .filter(|c| !c.primary && !c.secondary && !(c.shift && c.alt))
                .cloned()
                .collect::<Vec<_>>();
            &filtered_keys
        } else {
            &row.keys
        };
        let label = key_names(keys);
        let title = shown_label(&row.label);
        if !filter.is_empty() {
            let names = row
                .keys
                .iter()
                .map(Chord::text)
                .collect::<Vec<_>>()
                .join(" ");
            let haystack = format!(
                "{} {} {} {} {}",
                title,
                row.id,
                tr(&row.group),
                label,
                names
            );
            if !folded_text(&haystack).contains(&filter) {
                continue;
            }
        }
        if group != row.group {
            if !group.is_empty() {
                menu_rule(ui, look);
            }
            group = &row.group;
            ui.row().w_fill().h(34).items_center().px(8).children(|ui| {
                caption(ui, look, tr(group), 12., Face::Semibold, FAINT).aria_role(Role::Heading);
            });
        }
        ui.key(&row.id, |ui| {
            ui.row()
                .w_fill()
                .min_h(34)
                .gap(2)
                .items_center()
                .px(8)
                .children(|ui| {
                    caption(
                        ui,
                        look,
                        &title,
                        13.,
                        Face::Regular,
                        if row.invalid { FAULT } else { INK },
                    )
                    .w_fill();
                    let text = if label.is_empty() {
                        t!("Set")
                    } else {
                        label.as_str()
                    };
                    let tone = if label.is_empty() { FAINT } else { SOFT };
                    let multi = keys.len() > 1 && ui.font_system().measure(key_font, text) > 172.;
                    let key_h = if multi {
                        (keys.len() as f32 * 20.).max(26.)
                    } else {
                        26.
                    };
                    if row.invalid {
                        symbol(ui, look, "exclamationmark.circle.fill", 14., FAULT);
                    }
                    let record = menu_item(ui, look, false, 8.)
                        .flex_col()
                        .w(Sizing::Fit)
                        .max_w(212)
                        .min_h(26)
                        .justify_center()
                        .items_end()
                        .children(|ui| {
                            if multi {
                                for chord in keys {
                                    digits(ui, look, &key_label(chord), 13., Face::Medium, tone)
                                        .line_height(20);
                                }
                            } else {
                                digits(ui, look, text, 13., Face::Medium, tone).line_height(18);
                            }
                            action(
                                ui,
                                &t!("Record {name}, {text}", name = title, text),
                                false,
                                key_h,
                            )
                        });
                    on(s, record, || {
                        Msg::Preference(Preference::Shortcut(BindingEdit::Record(i, false)))
                    });
                    if row.invalid || row.keys != row.defaults {
                        let restore = text_button(
                            ui,
                            look,
                            "arrow.counterclockwise",
                            &t!("Restore {name}", name = title),
                        );
                        on(s, restore, || {
                            Msg::Preference(Preference::Shortcut(BindingEdit::Restore(i)))
                        });
                    } else {
                        ui.row().size(28, 1).children(|_| {});
                    }
                });
        });
    }
    if group.is_empty() {
        ui.row().w_fill().px(8).py(6).children(|ui| {
            caption(
                ui,
                look,
                t!("No matching shortcuts"),
                13.,
                Face::Regular,
                FAINT,
            );
        });
    }
}

/// Centered dialog that records a new shortcut or resolves a conflict.
pub(super) fn record_popup(ui: &mut Ui<'_>, s: &State, r: &Recorder, look: &Look) {
    let Some(row) = s.settings.bindings().rows.get(r.at) else {
        return;
    };
    let title = &shown_label(&row.label);
    let count = row.keys.len();
    behind(ui, s, look);
    if r.conflict.is_empty() && !ui.input().text.is_empty() && ui.input().shortcuts.is_empty() {
        s.send(Msg::Preference(Preference::Shortcut(BindingEdit::Capture(
            None,
        ))));
    }
    let (w, h) = ui.window_size();
    popup(ui, look, (w - 334.) / 2., h / 2. - 58., 334., false, |ui| {
        let capture = ui
            .row()
            .w_fill()
            .h(40)
            .px(12)
            .items_center()
            .children(|ui| {
                caption(ui, look, title, 14., Face::Semibold, INK).aria_role(Role::Heading);
                ui.row().absolute().inset(0).children(|ui| {
                    ui.canvas(Sizing::FILL, 40)
                        .focusable()
                        .aria_role(Role::Region)
                        .aria_label(t!("Shortcut capture"))
                        .paint(|_| {})
                })
            });
        claim(ui, s, &capture, Focus::Menu("capture"));
        let status = if !r.conflict.is_empty() {
            let names: Vec<_> = r.conflict.split(", ").map(shown_label).collect();
            t!(
                "{keys} is used by {names}.",
                keys = key_names(&r.keys),
                names = names.join(", ")
            )
        } else if r.error {
            String::from(t!("Use a modifier or a function key."))
        } else {
            String::from(t!("Press a shortcut"))
        };
        ui.column().w_fill().px(12).py(4).children(|ui| {
            ink(
                ui,
                look,
                &status,
                13.,
                Face::Regular,
                if r.error || !r.conflict.is_empty() {
                    FAULT
                } else {
                    SOFT
                },
                false,
            )
            .w_fill();
        });
        ui.row()
            .w_fill()
            .justify_end()
            .items_center()
            .gap(8)
            .px(12)
            .py(8)
            .children(|ui| {
                if r.conflict.is_empty() && count > 0 {
                    if count < 16 {
                        let tone = if r.adding { ACCENT } else { SOFT };
                        let add = toggle(
                            ui,
                            look,
                            "plus",
                            t!("Keep the present shortcut"),
                            r.adding,
                            tone,
                        );
                        on(s, add, || {
                            Msg::Preference(Preference::Shortcut(BindingEdit::Record(
                                r.at, !r.adding,
                            )))
                        });
                    }
                    let clear = icon_button(ui, look, "trash", t!("Remove shortcut"));
                    on(s, clear, || {
                        Msg::Preference(Preference::Shortcut(BindingEdit::Remove(r.at)))
                    });
                    ui.row().w_fill().h(1).children(|_| {});
                }
                let cancel = chip(ui, look, t!("Cancel"), |_| {});
                on(s, cancel, || Msg::Dismiss);
                if !r.conflict.is_empty() {
                    let replace = main_button(ui, look, t!("Replace"), INK);
                    claim(ui, s, &replace, Focus::Menu("replace"));
                    on(s, replace, || {
                        Msg::Preference(Preference::Shortcut(BindingEdit::Replace))
                    });
                }
            });
    });
}
