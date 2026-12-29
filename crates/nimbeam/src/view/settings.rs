mod agents;
mod custom;
mod menu;
mod phones;
mod prompts;
mod servers;
mod shortcuts;
mod usage;
mod workflows;
pub use workflows::{BAR_W, RANKS_W, level_bar, ranked};

use super::common::digits;
use super::window::top_bar;
use super::{
    pictures::background_row,
    settings_sections::*,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Sizing, Ui, accesskit::Role};
use menu::{days_label, mode_label, setting_label, setting_menu, theme_label};

/// Sidebar listing settings sections and a button back to the timeline.
pub fn settings_side(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let (back, chosen) = sections(ui, look, s.sidebar_width(), s.page.section);
    if back {
        s.send(Msg::Settings(false));
    }
    if let Some(section) = chosen {
        s.send(Msg::Preference(Preference::Show(section)));
    }
}

/// The bar with the name of the section and the last problem.
pub fn settings_head(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let section = s.page.section;
    let pad = if section == Section::Workflows {
        column_pad(look, 0., 0., 0.)
    } else {
        // The text of a row lies 8 points inside its column.
        let pad = column_pad(look, 0., 0., 520.);
        cpui::Edges {
            left: pad.left + 8.,
            ..pad
        }
    };
    top_bar(ui, s, look, pad).children(|ui| {
        caption(ui, look, section.label(), 13., Face::Semibold, INK).aria_role(Role::Heading);
        let notice = if s.notice.is_empty() {
            s.page.config.problem.as_str()
        } else {
            s.notice.as_str()
        };
        if !notice.is_empty() {
            ui.row().size(1, 14).bg(look.color(OFF)).children(|_| {});
            ink(ui, look, notice, 12., Face::Regular, FAULT, false)
                .text_color(look.color(FAULT).mix(look.color(INK), 0.2))
                .w_fill();
        }
    });
}

/// Active settings section page with its own scroll position.
pub fn settings(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let section = s.page.section;
    if section == Section::Archive && !s.page.archive.is_empty() {
        list_page(ui, s, look, |ui| archive_list(ui, s, look));
        return;
    }
    if section == Section::Storage {
        list_page(ui, s, look, |ui| storage_page(ui, s, look));
        return;
    }
    if section == Section::Workflows {
        workflows::workflow_page(ui, s, look);
        return;
    }
    ui.key(section.scroll_name(), |ui| {
        let alpha = arriving(ui);
        let pad = column_pad(look, 12., 24., 520.);
        ui.scroll().fill().opacity(alpha).children(|ui| {
            ui.row()
                .w_fill()
                .justify_center()
                .pl(pad.left)
                .pr(pad.right)
                .pt(pad.top)
                .pb(pad.bottom)
                .children(|ui| {
                    let mut col = ui.column().w_fill().gap(
                        if matches!(section, Section::General | Section::Agents) {
                            0
                        } else {
                            2
                        },
                    );
                    if let Some(bg) = picture_paper(s, look) {
                        col = col.bg(bg).rounded(8);
                    }
                    col.children(|ui| match section {
                        Section::General => general_rows(ui, s, look),
                        Section::Appearance => appearance_rows(ui, s, look),
                        Section::Agents => agents::agents_rows(ui, s, look),
                        Section::Usage => usage::usage_rows(ui, s, look),
                        Section::Routines => super::cue::routine_rows(ui, s, look),
                        Section::Prompts => prompts::prompt_rows(ui, s, look),
                        Section::Servers => servers::server_rows(ui, s, look),
                        Section::Phones => phones::phone_rows(ui, s, look),
                        Section::Notifications => notification_rows(ui, s, look),
                        Section::Shortcuts => shortcuts::shortcut_rows(ui, s, look),
                        Section::Archive => archive_empty(ui, s, look),
                        Section::Storage | Section::Workflows => {}
                        Section::About => about_rows(ui, s, look),
                    });
                });
        });
    });
}

/// Window-covering dialogs for shortcut recording and confirmations.
pub fn settings_overlay(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if let Some(edit) = &s.library.edit {
        prompts::template_popup(ui, s, look, edit);
        return;
    }
    if let Some(r) = &s.page.recorder {
        shortcuts::record_popup(ui, s, r, look);
        return;
    }
    let Some(what) = s.page.confirm else {
        return;
    };
    let programs = |n: usize| match n {
        0 => String::new(),
        1 => "1 program is still running and will be stopped.".into(),
        n => format!("{n} programs are still running and will be stopped."),
    };
    let running = match what {
        Confirmation::Quit => {
            let mut text = programs(s.running_programs(None));
            if s.cue_waits() {
                text.push_str(" Cues only run while Nimbeam is open.")
            }
            text.trim_start().into()
        }
        Confirmation::Unsaved => match s.unsaved.len() {
            1 => "1 conversation could not be saved.".into(),
            n => format!("{n} conversations could not be saved."),
        },
        Confirmation::Archive(id) => programs(s.running_programs(Some(id))),
        Confirmation::Store => {
            let folder = if s.page.target.is_empty() {
                &s.page.data
            } else {
                &s.page.target
            };
            let mut text = format!("Nimbeam moves them to {folder} and opens again.");
            if !s.stage.live.is_empty() || s.running_programs(None) > 0 {
                text.push_str(" Running agents and programs stop.")
            }
            text
        }
        Confirmation::DeleteAfter(days) => {
            format!("Archived threads are permanently deleted after {days} days.")
        }
        _ => String::new(),
    };
    let working = !s.stage.live.is_empty() || !s.stage.jobs.is_empty();
    let (title, accept, warning) = match what {
        Confirmation::Shortcuts => ("Reset all shortcuts?", "Reset", ""),
        Confirmation::Quit if working => ("Quit and stop running agents?", "Quit", &*running),
        Confirmation::Quit => ("Quit Nimbeam?", "Quit", &*running),
        Confirmation::Unsaved => ("Quit without saving?", "Quit", &*running),
        Confirmation::Store => ("Move conversations?", "Move", &*running),
        Confirmation::DeleteAfter(_) => ("Delete archived threads?", "Delete", &*running),
        Confirmation::Archive(_) => ("Archive this thread?", "Archive", &*running),
        Confirmation::Delete(_) => ("Permanently delete this thread?", "Delete", ""),
        Confirmation::Template => ("Remove this prompt?", "Remove", ""),
        Confirmation::Workflow => ("Remove this workflow?", "Remove", ""),
        Confirmation::ResetAppearance => ("Reset appearance?", "Reset", ""),
        Confirmation::Bypass => (
            "Allow Bypass mode?",
            "Allow",
            "In Bypass mode, agents can run any command and change any file without asking.",
        ),
        Confirmation::Computer => (
            "Turn on computer use?",
            "Turn on",
            "Agents can see and operate the Mac apps you allow. The provider of the model receives what their windows show. This installs Cua Driver (60 MB), and macOS asks for two permissions.",
        ),
    };
    let tone = match what {
        Confirmation::Delete(_)
        | Confirmation::DeleteAfter(_)
        | Confirmation::Template
        | Confirmation::Workflow
        | Confirmation::Unsaved
        | Confirmation::Bypass => FAULT,
        _ => INK,
    };
    if let Some(ok) = confirm_popup(ui, look, title, (accept, tone), warning) {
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
        "Last used".into()
    } else {
        project_name(&s.settings, &p.folder)
    };
    setting_value_row(ui, s, look, Setting::Folder, &folder);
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
    if cfg!(target_os = "macos") {
        computer_rows(ui, s, look)
    }
    menu_rule(ui, look);
    setting_row(ui, look, "Orchestra models", |ui| {
        super::score::policies(ui, s, look, p.orchestra, |policy| {
            Msg::Preference(Preference::Orchestra(policy))
        })
    });
    setting_switch(
        ui,
        s,
        look,
        "Start Orchestra parts automatically",
        p.orchestra_auto,
        || Preference::OrchestraAuto,
    );
    menu_rule(ui, look);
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
    let proxy = match p.proxy.as_str() {
        "" => "System",
        nimbeam_core::PROXY_OFF => "Off",
        address => address,
    };
    setting_value_row(ui, s, look, Setting::Proxy, proxy);
    menu_rule(ui, look);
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
        "Confirm before quitting while agents run or cues wait",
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

/// Whether agents may operate applications, and what is still missing for it.
fn computer_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let on_value = s.settings.prefs.computer;
    setting_switch(ui, s, look, "Computer use", on_value, || {
        if on_value {
            Preference::DisableComputer
        } else {
            Preference::Ask(Confirmation::Computer)
        }
    });
    if !on_value {
        return;
    }
    let c = &s.computer;
    if let Some(level) = c.loading {
        setting_row(ui, look, "Installing Cua Driver", |ui| {
            let level = ui.animate("installing", level);
            level_bar(ui, look, Some(level), ACCENT, BAR_W);
        });
    } else if c.installed == Some(false) {
        let label = if c.problem.is_empty() {
            "Cua Driver is missing"
        } else {
            &c.problem
        };
        setting_row(ui, look, label, |ui| {
            let r = chip(ui, look, "Install", |_| {});
            on(s, r, || {
                Msg::Preference(Preference::Computer(ComputerWork::Install))
            })
        });
    } else if c.installed == Some(true) {
        setting_row(ui, look, "Permissions of macOS", |ui| match c.granted {
            _ if c.asking => spinner(ui, look, 14., SOFT, "Waiting for macOS"),
            Some(true) => {
                caption(ui, look, "Allowed", 13., Face::Regular, SOFT);
            }
            Some(false) => {
                let r = chip(ui, look, "Set up", |_| {});
                on(s, r, || {
                    Msg::Preference(Preference::Computer(ComputerWork::Grant))
                })
            }
            None => {}
        });
    }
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
    menu_rule(ui, look);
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
    menu_rule(ui, look);
    let badge = if cfg!(target_os = "macos") {
        "Dock badge"
    } else {
        "Taskbar badge"
    };
    setting_switch(ui, s, look, badge, p.badge, || Preference::Badge);
}

fn archive_empty(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if s.page.archive.is_empty() && s.page.work.is_none() && s.notice.is_empty() {
        ui.row().w_fill().px(8).py(6).children(|ui| {
            caption(ui, look, "No archived threads", 13., Face::Regular, FAINT);
        });
    }
}

/// A page whose list scrolls by itself.
fn list_page(ui: &mut Ui<'_>, s: &State, look: &Look, content: impl FnOnce(&mut Ui<'_>)) {
    ui.key(s.page.section.scroll_name(), |ui| {
        let alpha = arriving(ui);
        let pad = column_pad(look, 12., 24., 520.);
        ui.row()
            .fill()
            .opacity(alpha)
            .pl(pad.left)
            .pr(pad.right)
            .pt(pad.top)
            .pb(pad.bottom)
            .children(|ui| {
                let mut col = ui.column().fill().gap(2);
                if let Some(bg) = picture_paper(s, look) {
                    col = col.bg(bg).rounded(8);
                }
                col.children(content);
            });
    });
}

fn archive_list(ui: &mut Ui<'_>, s: &State, look: &Look) {
    ui.list(s.page.archive.len())
        .fill()
        .row_height(54)
        .row_key(|i| s.page.archive[i].id)
        .show(|ui, i| {
            let t = &s.page.archive[i];
            let folder = project_name(&s.settings, t.home());
            let (restore, delete) = archived_row(ui, look, t.id, &t.title, &folder);
            on(s, restore, || Msg::Preference(Preference::Restore(t.id)));
            on(s, delete, || {
                Msg::Preference(Preference::Ask(Confirmation::Delete(t.id)))
            });
        });
}

fn storage_page(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let p = &s.settings.prefs;
    let names = std::path::Path::new(&s.page.store).components().rev();
    let mut names = names.filter_map(|c| c.as_os_str().to_str());
    let place = if s.page.store == s.page.data {
        "Default"
    } else {
        names.find(|name| *name != "Nimbeam").unwrap_or_default()
    };
    setting_value_row(ui, s, look, Setting::Store, place);
    ui.row()
        .w_fill()
        .px(8)
        .gap(6)
        .items_center()
        .children(|ui| {
            ink(ui, look, &s.page.store, 12., Face::Regular, SOFT, false).w_fill();
            let r = icon_button(ui, look, "folder", crate::REVEAL);
            on(s, r, || Msg::Preference(Preference::RevealStore));
        });
    let after = days_label(p.archive_after);
    setting_value_row(ui, s, look, Setting::ArchiveAfter, &after);
    if p.archive_after > 0 {
        let after = days_label(p.delete_after);
        setting_value_row(ui, s, look, Setting::DeleteAfter, &after);
    }
    menu_rule(ui, look);
    let Some(sizes) = &s.page.sizes else {
        setting_row(ui, look, "Total", |ui| {
            caption(ui, look, "Measuring…", 12., Face::Regular, FAINT);
        });
        return;
    };
    setting_row(ui, look, "Total", |ui| {
        let parts = format!(
            "Conversations {}, files {}",
            size_label(sizes.conversations),
            size_label(sizes.files)
        );
        digits(ui, look, &parts, 12., Face::Regular, SOFT);
        let total = size_label(sizes.conversations + sizes.files);
        digits(ui, look, &total, 13., Face::Semibold, INK).w(72);
    });
    if sizes.threads.is_empty() {
        ui.row().w_fill().px(8).py(6).children(|ui| {
            caption(ui, look, "No stored threads", 13., Face::Regular, FAINT);
        });
        return;
    }
    ui.list(sizes.threads.len())
        .fill()
        .row_height(48)
        .row_key(|i| (sizes.threads[i].id, sizes.threads[i].archived))
        .show(|ui, i| {
            let t = &sizes.threads[i];
            let folder = project_name(&s.settings, &t.folder);
            let r = size_row(ui, look, t, &folder);
            on(s, r, || {
                if t.archived {
                    Msg::Preference(Preference::Show(Section::Archive))
                } else {
                    Msg::Open(t.id)
                }
            });
        });
}

fn about_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    setting_row(ui, look, NAME, |ui| {
        digits(ui, look, VERSION, 13., Face::Medium, SOFT);
    });
    ui.row().w_fill().px(8).pb(6).children(|ui| {
        ink(ui, look, TAGLINE, 13., Face::Regular, SOFT, false).w_fill();
    });
    menu_rule(ui, look);
    setting_row(ui, look, "Data folder", |ui| {
        let r = icon_button(ui, look, "folder", crate::REVEAL);
        on(s, r, || Msg::Preference(Preference::Reveal));
    });
    ui.row().w_fill().px(8).pb(6).children(|ui| {
        ink(ui, look, &s.page.data, 12., Face::Regular, SOFT, false).w_fill();
    });
    menu_rule(ui, look);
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
