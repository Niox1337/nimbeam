use super::shortcuts;
use crate::view::{
    settings_sections::*,
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Rect, Ui};
use nimbeam_core::{Mode, PROXY_OFF, Theme, proxy_address, relay_address};
use nimbeam_locale::t;

pub(super) fn setting_label(setting: Setting) -> &'static str {
    match setting {
        Setting::Folder => t!("Default folder"),
        Setting::Mode => t!("Default mode"),
        Setting::Send => t!("Send with"),
        Setting::Editor => t!("Editor"),
        Setting::Language => t!("Language"),
        Setting::Proxy => t!("Proxy"),
        Setting::Host(_) => t!("Hosts"),
        Setting::Relay => t!("Relay"),
        Setting::Store => t!("Location"),
        Setting::CompactAfter => t!("Compact the context when idle"),
        Setting::TimeLimit => t!("Time limit for unattended work"),
        Setting::ArchiveAfter => t!("Archive inactive threads"),
        Setting::DeleteAfter => t!("Delete archived threads"),
        Setting::Theme => t!("Theme"),
        Setting::LightTheme => t!("Light theme"),
        Setting::DarkTheme => t!("Dark theme"),
        Setting::Accent => t!("Accent"),
        Setting::InterfaceFont => t!("Interface font"),
        Setting::TextFont => t!("Conversation font"),
        Setting::CodeFont => t!("Code font"),
    }
}

/// The hosts of projects and threads, and those with a choice.
pub(super) fn network_hosts(s: &State) -> Vec<String> {
    let folders = s.settings.visible_projects().map(|p| p.folder.as_str());
    let folders = folders.chain(s.stage.threads.iter().map(|t| t.folder.as_str()));
    let hosts = folders.filter_map(nimbeam_core::host_of);
    let hosts = hosts.map(|host| host.display_name().into_owned());
    let chosen = s.settings.prefs.proxy_hosts.iter().cloned();
    let hosts: std::collections::BTreeSet<_> = hosts.chain(chosen).collect();
    hosts.into_iter().collect()
}

pub(super) fn network_label(near: bool) -> &'static str {
    if near {
        t!("This computer")
    } else {
        t!("Its own network")
    }
}

pub(super) fn theme_label(theme: Theme) -> &'static str {
    match theme {
        Theme::System => t!("System"),
        Theme::Light => t!("Light"),
        Theme::Dark => t!("Dark"),
    }
}

pub(super) fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::ReadOnly => t!("Read only"),
        Mode::Ask => t!("Ask"),
        Mode::Auto => t!("Auto"),
        Mode::Bypass => t!("Bypass"),
    }
}

pub(super) fn days_label(days: u64) -> String {
    if days == 0 {
        t!("Never").into()
    } else {
        t!("After {days} days", days)
    }
}

/// A time in minutes, or `none` for zero.
pub(super) fn minutes_label(minutes: u64, none: &str) -> String {
    match minutes {
        0 => none.into(),
        60 => t!("1 hour").into(),
        _ if minutes.is_multiple_of(60) => t!("{hours} hours", hours = minutes / 60),
        _ => t!("{minutes} minutes", minutes),
    }
}

/// Anchored option menu for a settings value row.
pub(super) fn setting_menu(ui: &mut Ui<'_>, s: &State, look: &Look, setting: Setting, at: Rect) {
    let wide = matches!(
        setting,
        Setting::Proxy
            | Setting::Relay
            | Setting::Accent
            | Setting::InterfaceFont
            | Setting::TextFont
            | Setting::CodeFont
            | Setting::LightTheme
            | Setting::DarkTheme
    );
    let width = if setting == Setting::Language {
        at.w.max(352.)
    } else if wide {
        248.
    } else {
        at.w.max(176.)
    };
    let up = at.y > ui.window_size().1 / 2.;
    let edge = if up { at.y - 4. } else { at.y + at.h + 4. };
    let left = at.x + at.w - width;
    // A click beside the menu keeps a valid address that was typed.
    let field = &s.design.field;
    let typed = match setting {
        _ if field.is_empty() => None,
        Setting::Proxy => proxy_address(field).map(Preference::Proxy),
        Setting::Relay => relay_address(field).map(Preference::Relay),
        _ => None,
    };
    if ui.take_key(cpui::Key::Escape) {
        s.send(Msg::Dismiss)
    }
    s.menus.borrow_mut().push(MENU);
    menu_layer(ui, MENU, |ui, closed| {
        if closed {
            s.send(typed.map_or(Msg::Dismiss, Msg::Preference))
        }
        let first = ui.local("options_first", || 0usize);
        let (_, scroll) = popup(ui, look, left, edge, width, up, |ui| {
            let p = &s.settings.prefs;
            match setting {
                Setting::Folder => {
                    let last = option_row(ui, look, t!("Last used"), p.folder.is_empty());
                    on(s, last, || Msg::Preference(Preference::LastFolder));
                    let choose = option_row(ui, look, t!("Choose folder…"), false);
                    on(s, choose, || Msg::Preference(Preference::ChooseFolder));
                }
                Setting::Mode => {
                    let current = current_mode(s, true);
                    for mode in offered_modes(s) {
                        let r = ui.key(mode, |ui| {
                            let (mark, tone) = crate::view::menus::mode_symbol(mode);
                            menu_row(ui, look, false).children(|ui| {
                                menu_mark(ui, look, mark, tone);
                                menu_text(ui, look, mode_label(mode), INK, Face::Regular);
                                menu_check(ui, look, mode == current);
                                action(ui, mode_label(mode), mode == current, MENU_H)
                            })
                        });
                        on(s, r, || Msg::Preference(Preference::Mode(mode)));
                    }
                }
                Setting::Send => {
                    let custom = send_custom(s);
                    let plain = option_row(
                        ui,
                        look,
                        shortcuts::send_label(false),
                        !custom && !p.send_with_cmd,
                    );
                    on(s, plain, || Msg::Preference(Preference::Send(false)));
                    let cmd = option_row(
                        ui,
                        look,
                        shortcuts::send_label(true),
                        !custom && p.send_with_cmd,
                    );
                    on(s, cmd, || Msg::Preference(Preference::Send(true)));
                }
                Setting::Editor => {
                    let default = option_row(ui, look, t!("System default"), p.editor.is_empty());
                    on(s, default, || {
                        Msg::Preference(Preference::Editor(String::new()))
                    });
                    for name in &s.page.editors {
                        let r = ui.key(name, |ui| option_row(ui, look, name, name == &p.editor));
                        on(s, r, || Msg::Preference(Preference::Editor(name.clone())));
                    }
                }
                Setting::Language => {
                    let system = option_row(ui, look, t!("System default"), p.language.is_empty());
                    on(s, system, || {
                        Msg::Preference(Preference::Language(String::new()))
                    });
                    for (id, name) in &s.page.languages {
                        let r = ui.key(id, |ui| option_row(ui, look, name, id == &p.language));
                        on(s, r, || Msg::Preference(Preference::Language(id.clone())));
                    }
                    let add = add_item(ui, look, t!("Add"));
                    on(s, add, || Msg::Preference(Preference::AddLanguage));
                    super::setting_hint(
                        ui,
                        look,
                        t!("Ask in a thread to change the language or add another."),
                    );
                }
                Setting::Proxy => {
                    let mut draft = s.design.field.clone();
                    let address = proxy_address(&draft);
                    let entered = field_row(
                        ui,
                        look,
                        &mut draft,
                        "http://127.0.0.1:7890",
                        t!("Proxy address"),
                        address.is_some(),
                        Some(t!("Use this proxy")),
                    );
                    if !draft.is_empty() && address.is_none() {
                        ui.row().w_fill().px(8).py(4).children(|ui| {
                            caption(
                                ui,
                                look,
                                t!("Invalid proxy address"),
                                12.,
                                Face::Regular,
                                FAULT,
                            );
                        });
                    }
                    if draft != s.design.field {
                        s.send(Msg::Preference(Preference::Filter(draft)));
                    } else if entered && let Some(address) = address {
                        s.send(Msg::Preference(Preference::Proxy(address)));
                    }
                    let follow = option_row(ui, look, t!("System"), p.proxy.is_empty());
                    on(s, follow, || {
                        Msg::Preference(Preference::Proxy(String::new()))
                    });
                    let off = option_row(ui, look, t!("Off"), p.proxy == PROXY_OFF);
                    on(s, off, || {
                        Msg::Preference(Preference::Proxy(PROXY_OFF.into()))
                    });
                }
                Setting::Host(i) => {
                    if let Some(host) = network_hosts(s).get(i) {
                        let current = p.proxy_hosts.contains(host);
                        for near in [false, true] {
                            let r = option_row(ui, look, network_label(near), near == current);
                            on(s, r, || {
                                Msg::Preference(Preference::ProxyHost(host.clone(), near))
                            })
                        }
                    }
                }
                Setting::Relay => {
                    let mut draft = s.design.field.clone();
                    let address = relay_address(&draft);
                    let entered = field_row(
                        ui,
                        look,
                        &mut draft,
                        "https://relay.example.com",
                        t!("Relay address"),
                        address.is_some(),
                        Some(t!("Use this relay")),
                    );
                    if !draft.is_empty() && address.is_none() {
                        ui.row().w_fill().px(8).py(4).children(|ui| {
                            caption(
                                ui,
                                look,
                                t!("Invalid relay address"),
                                12.,
                                Face::Regular,
                                FAULT,
                            );
                        });
                    }
                    if draft != s.design.field {
                        s.send(Msg::Preference(Preference::Filter(draft)));
                    } else if entered && let Some(address) = address {
                        s.send(Msg::Preference(Preference::Relay(address)));
                    }
                    let own = option_row(ui, look, "Nimbeam", p.relay_address.is_empty());
                    on(s, own, || Msg::Preference(Preference::Relay(String::new())));
                }
                Setting::Store => {
                    let own = s.page.store == s.page.data;
                    let default = option_row(ui, look, t!("Default"), own);
                    on(s, default, || {
                        Msg::Preference(Preference::Store(String::new()))
                    });
                    let choose = option_row(ui, look, t!("Choose folder…"), false);
                    on(s, choose, || Msg::Preference(Preference::ChooseStore));
                }
                Setting::CompactAfter | Setting::TimeLimit => {
                    let limit = setting == Setting::TimeLimit;
                    let (chosen, choices, none) = if limit {
                        (p.time_limit, LIMIT_CHOICES, t!("No limit"))
                    } else {
                        (p.compact_after, QUIET_CHOICES, t!("Never"))
                    };
                    for minutes in std::iter::once(0).chain(choices) {
                        let label = minutes_label(minutes, none);
                        let r = ui.key(minutes, |ui| {
                            option_row(ui, look, &label, minutes == chosen)
                        });
                        on(s, r, || {
                            Msg::Preference(if limit {
                                Preference::TimeLimit(minutes)
                            } else {
                                Preference::CompactAfter(minutes)
                            })
                        });
                    }
                }
                Setting::ArchiveAfter | Setting::DeleteAfter => {
                    let delete = setting == Setting::DeleteAfter;
                    let chosen = if delete {
                        p.delete_after
                    } else {
                        p.archive_after
                    };
                    for days in std::iter::once(0).chain(DAY_CHOICES) {
                        let label = days_label(days);
                        let r = ui.key(days, |ui| option_row(ui, look, &label, days == chosen));
                        on(s, r, || {
                            Msg::Preference(match (delete, days) {
                                (false, _) => Preference::ArchiveAfter(days),
                                (true, 0) => Preference::DeleteAfter(0),
                                _ => Preference::Ask(Confirmation::DeleteAfter(days)),
                            })
                        });
                    }
                }
                Setting::Theme => {
                    for theme in [Theme::System, Theme::Light, Theme::Dark] {
                        let r = ui.key(theme, |ui| {
                            option_row(ui, look, theme_label(theme), theme == p.theme)
                        });
                        on(s, r, || Msg::Preference(Preference::Theme(theme)));
                    }
                }
                Setting::LightTheme | Setting::DarkTheme => {
                    let dark = setting == Setting::DarkTheme;
                    let name = if dark {
                        &s.settings.appearance.dark_theme
                    } else {
                        &s.settings.appearance.light_theme
                    };
                    if let Some(choice) = theme_menu(ui, look, dark, name, &s.design.themes, first)
                    {
                        s.send(Msg::Preference(Preference::Appearance(setting, choice)));
                    }
                }
                Setting::Accent
                | Setting::InterfaceFont
                | Setting::TextFont
                | Setting::CodeFont => {
                    let hex = setting == Setting::Accent;
                    let a = &s.settings.appearance;
                    let chosen = match setting {
                        Setting::Accent => {
                            let map = if s.is_dark() {
                                &a.colors.dark
                            } else {
                                &a.colors.light
                            };
                            map.get("accent").map_or("", String::as_str)
                        }
                        Setting::InterfaceFont => &a.interface_font,
                        Setting::TextFont => &a.text_font,
                        _ => &a.code_font,
                    };
                    let mut draft = s.design.field.clone();
                    let picked = appearance_menu(
                        ui,
                        look,
                        &mut draft,
                        hex,
                        chosen,
                        &s.design.families,
                        first,
                    );
                    if draft != s.design.field {
                        s.send(Msg::Preference(Preference::Filter(draft)));
                    }
                    if let Some(choice) = picked {
                        s.send(Msg::Preference(Preference::Appearance(setting, choice)));
                    }
                }
            }
        });
        let next = ((ui.scroll_offset(&scroll).max(0.) / MENU_H) as usize).saturating_sub(4);
        if next != first {
            ui.local_mut("options_first", || 0usize, |f| *f = next);
            ui.request_repaint()
        }
    })
}
