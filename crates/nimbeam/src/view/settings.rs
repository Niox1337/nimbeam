mod agents;
mod menu;
mod shortcuts;

use super::{
    pictures::background_row,
    settings_sections::*,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Sizing, Ui, accesskit::Role};
use menu::{mode_label, setting_label, setting_menu, theme_label};

/// Sidebar listing settings sections and a button back to the timeline.
pub fn settings_side(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let (back, chosen) = sections(
        ui,
        look,
        s.sidebar_width(),
        sidebar_paper(s, look),
        s.page.section,
    );
    if back {
        s.send(Msg::Settings(false));
    }
    if let Some(section) = chosen {
        s.send(Msg::Preference(Preference::Show(section)));
    }
}

/// Active settings section page with its own scroll position.
pub fn settings(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let section = s.page.section;
    let mut head = ui.row().w_fill().h(52).px(20).items_center().drag_window();
    if let Some(paper) = picture_paper(s, look) {
        head = head.bg(paper);
    }
    head.children(|ui| {
        caption(ui, look, section.label(), 13., Face::Semibold, INK).aria_role(Role::Heading);
        let notice = if s.notice.is_empty() {
            s.page.config.problem.as_str()
        } else {
            s.notice.as_str()
        };
        if !notice.is_empty() {
            ui.row().size(16, 1).children(|_| {});
            ink(ui, look, notice, 12., Face::Regular, FAULT, false).w_fill();
        }
    });
    if section == Section::Archive && !s.page.archive.is_empty() {
        archive_list(ui, s, look);
        return;
    }
    ui.key(section.scroll_name(), |ui| {
        let alpha = arriving(ui);
        let pad = column_pad(ui, look, 12., 24., 520.);
        ui.scroll().fill().opacity(alpha).children(|ui| {
            ui.row()
                .w_fill()
                .justify_center()
                .pl(pad.left)
                .pr(pad.right)
                .pt(pad.top)
                .pb(pad.bottom)
                .children(|ui| {
                    let mut col = ui.column().w_fill().gap(2);
                    if let Some(bg) = picture_paper(s, look) {
                        col = col.bg(bg).rounded(8);
                    }
                    col.children(|ui| match section {
                        Section::General => general_rows(ui, s, look),
                        Section::Appearance => appearance_rows(ui, s, look),
                        Section::Agents => agents::agents_rows(ui, s, look),
                        Section::Notifications => notification_rows(ui, s, look),
                        Section::Shortcuts => shortcuts::shortcut_rows(ui, s, look),
                        Section::Archive => archive_empty(ui, s, look),
                        Section::About => about_rows(ui, s, look),
                    });
                });
        });
    });
}

/// Window-covering dialogs for shortcut recording and confirmations.
pub fn settings_overlay(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if let Some(r) = &s.page.recorder {
        shortcuts::record_popup(ui, s, r, look);
        return;
    }
    let Some(what) = s.page.confirm else {
        return;
    };
    let services = |n: usize| match n {
        0 => String::new(),
        1 => "1 service is still running and will be stopped.".into(),
        n => format!("{n} services are still running and will be stopped."),
    };
    let running = match what {
        Confirmation::Quit => services(s.running_services(None)),
        Confirmation::Archive(id) => services(s.running_services(Some(id))),
        _ => String::new(),
    };
    let working = !s.stage.live.is_empty() || !s.stage.jobs.is_empty();
    let (title, accept, warning) = match what {
        Confirmation::Shortcuts => ("Reset all shortcuts?", "Reset", ""),
        Confirmation::Quit if working => ("Quit and stop running agents?", "Quit", &*running),
        Confirmation::Quit => ("Quit Nimbeam?", "Quit", &*running),
        Confirmation::Archive(_) => ("Archive this thread?", "Archive", &*running),
        Confirmation::Delete(_) => ("Permanently delete this thread?", "Delete", ""),
        Confirmation::ResetAppearance => ("Reset appearance?", "Reset", ""),
        Confirmation::Bypass => (
            "Allow Bypass mode?",
            "Allow",
            "In Bypass mode, agents can run any command and change any file without asking.",
        ),
    };
    if let Some(ok) = confirm_popup(ui, look, title, accept, warning) {
        s.send(if ok {
            Msg::Preference(Preference::Confirm(what))
        } else {
            Msg::Dismiss
        });
    }
}

fn setting_value_row(ui: &mut Ui<'_>, s: &State, look: &Look, setting: Setting, value: &str) {
    let open = s.page.menu == Some(setting);
    let r = value_row(ui, look, setting_label(setting), value, open);
    on(s, r, || Msg::Preference(Preference::Menu(setting)));
    if open {
        setting_menu(ui, s, look, setting, r.rect());
    }
}

fn setting_switch(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    label: &str,
    on_value: bool,
    msg: impl FnOnce() -> Preference,
) {
    if switch_row(ui, look, label, on_value).changed() {
        s.send(Msg::Preference(msg()));
    }
}

fn general_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let p = &s.settings.prefs;
    let folder = if p.folder.is_empty() {
        "Last used"
    } else {
        folder_name(&p.folder)
    };
    setting_value_row(ui, s, look, Setting::Folder, folder);
    setting_value_row(
        ui,
        s,
        look,
        Setting::Mode,
        mode_label(current_mode(s, true)),
    );
    setting_switch(ui, s, look, "Allow Bypass mode", p.allow_bypass, || {
        if p.allow_bypass {
            Preference::DisableBypass
        } else {
            Preference::Ask(Confirmation::Bypass)
        }
    });
    let send = shortcuts::send_value(s);
    setting_value_row(ui, s, look, Setting::Send, &send);
    if cfg!(any(target_os = "macos", windows)) {
        let editor = if p.editor.is_empty() {
            "System default"
        } else {
            &p.editor
        };
        setting_value_row(ui, s, look, Setting::Editor, editor);
    }
    setting_switch(
        ui,
        s,
        look,
        "Confirm before deleting",
        p.confirm_delete,
        || Preference::ConfirmDelete,
    );
    setting_switch(
        ui,
        s,
        look,
        "Confirm before quitting while agents run",
        p.confirm_quit,
        || Preference::ConfirmQuit,
    );
    setting_row(ui, look, "config.json", |ui| {
        if !s.page.config.problem.is_empty() {
            let r = chip(ui, look, "Restore last good", |_| {});
            on(s, r, || Msg::Preference(Preference::RestoreConfig));
        }
        ui.row().w(Sizing::Fit).gap(6).children(|ui| {
            let edit = icon_button(ui, look, "square.and.pencil", "Open in editor");
            on(s, edit, || Msg::Preference(Preference::OpenConfig));
            let reveal = icon_button(ui, look, "folder", crate::REVEAL);
            on(s, reveal, || Msg::Preference(Preference::RevealConfig));
        });
    });
}

fn appearance_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let a = &s.settings.appearance;
    setting_value_row(
        ui,
        s,
        look,
        Setting::Theme,
        theme_label(s.settings.prefs.theme),
    );
    setting_value_row(ui, s, look, Setting::LightTheme, &a.light_theme);
    setting_value_row(ui, s, look, Setting::DarkTheme, &a.dark_theme);
    let accent = accent_hex(s);
    setting_value_row(ui, s, look, Setting::Accent, &accent);
    background_row(ui, s, look);
    font_section(
        ui,
        s,
        look,
        Setting::InterfaceFont,
        &a.interface_font,
        "Interface size",
        a.interface_points() as u64,
    );
    font_section(
        ui,
        s,
        look,
        Setting::TextFont,
        &a.text_font,
        "Conversation text size",
        s.points(),
    );
    font_section(
        ui,
        s,
        look,
        Setting::CodeFont,
        &a.code_font,
        "Code size",
        s.code_points(),
    );
    ui.row()
        .w_fill()
        .h(40)
        .items_center()
        .justify_end()
        .children(|ui| {
            let r = chip(ui, look, "Reset appearance", |_| {});
            on(s, r, || {
                Msg::Preference(Preference::Ask(Confirmation::ResetAppearance))
            });
        });
}

fn font_section(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    setting: Setting,
    family: &str,
    size_label: &str,
    size: u64,
) {
    let open = s.page.menu == Some(setting);
    let (menu, change) = font_rows(
        ui,
        look,
        setting_label(setting),
        family,
        size_label,
        size,
        open,
    );
    on(s, menu, || Msg::Preference(Preference::Menu(setting)));
    if open {
        setting_menu(ui, s, look, setting, menu.rect());
    }
    if let Some(next) = change {
        let pref = if setting == Setting::TextFont {
            Preference::Size(next)
        } else {
            Preference::FontSize(setting, next)
        };
        s.send(Msg::Preference(pref));
    }
}

fn notification_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let p = &s.settings.prefs;
    setting_switch(ui, s, look, "Agent needs an answer", p.notify_asks, || {
        Preference::Asks
    });
    setting_switch(ui, s, look, "Agent finishes", p.notify_ends, || {
        Preference::Ends
    });
    setting_switch(ui, s, look, "Dock badge", p.badge, || Preference::Badge);
}

fn archive_empty(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if s.page.archive.is_empty() && s.page.work.is_none() && s.notice.is_empty() {
        ui.row().w_fill().px(8).py(6).children(|ui| {
            caption(ui, look, "No archived threads", 13., Face::Regular, FAINT);
        });
    }
}

fn archive_list(ui: &mut Ui<'_>, s: &State, look: &Look) {
    ui.key(Section::Archive.scroll_name(), |ui| {
        let alpha = arriving(ui);
        let pad = column_pad(ui, look, 12., 24., 520.);
        ui.row()
            .fill()
            .opacity(alpha)
            .pl(pad.left)
            .pr(pad.right)
            .pt(pad.top)
            .pb(pad.bottom)
            .children(|ui| {
                let mut col = ui.column().fill();
                if let Some(bg) = picture_paper(s, look) {
                    col = col.bg(bg).rounded(8);
                }
                col.children(|ui| {
                    ui.list(s.page.archive.len())
                        .fill()
                        .row_height(54)
                        .row_key(|i| s.page.archive[i].id)
                        .show(|ui, i| {
                            let t = &s.page.archive[i];
                            let (restore, delete) =
                                archived_row(ui, look, t.id, &t.title, &t.folder);
                            on(s, restore, || Msg::Preference(Preference::Restore(t.id)));
                            on(s, delete, || {
                                Msg::Preference(Preference::Ask(Confirmation::Delete(t.id)))
                            });
                        });
                });
            });
    });
}

fn about_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    setting_row(ui, look, NAME, |ui| {
        caption(ui, look, VERSION, 13., Face::Medium, SOFT);
    });
    ui.row().w_fill().px(8).children(|ui| {
        ink(ui, look, TAGLINE, 13., Face::Regular, SOFT, false).w_fill();
    });
    setting_row(ui, look, "Data folder", |ui| {
        let r = icon_button(ui, look, "folder", crate::REVEAL);
        on(s, r, || Msg::Preference(Preference::Reveal));
    });
    ui.row().w_fill().px(8).children(|ui| {
        ink(ui, look, &s.page.data, 12., Face::Regular, SOFT, false).w_fill();
    });
    ui.row().w_fill().h(20).children(|_| {});
    ui.row().w_fill().px(8).children(|ui| {
        ink(
            ui,
            look,
            "Nimbeam collects no data.",
            13.,
            Face::Regular,
            SOFT,
            false,
        )
        .w_fill();
    });
}
