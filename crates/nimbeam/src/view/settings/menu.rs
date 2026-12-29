use super::shortcuts;
use crate::view::{
    settings_sections::*,
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Rect, Ui};
use nimbeam_core::{Mode, PROXY_OFF, Theme, proxy_address};

pub(super) fn setting_label(setting: Setting) -> &'static str {
    match setting {
        Setting::Folder => "Default folder",
        Setting::Mode => "New threads",
        Setting::Send => "Send with",
        Setting::Editor => "Open files in",
        Setting::Proxy => "Proxy",
        Setting::Store => "Location",
        Setting::ArchiveAfter => "Archive inactive threads",
        Setting::DeleteAfter => "Delete archived threads",
        Setting::Theme => "Theme",
        Setting::LightTheme => "Light theme",
        Setting::DarkTheme => "Dark theme",
        Setting::Accent => "Accent",
        Setting::InterfaceFont => "Interface font",
        Setting::TextFont => "Conversation font",
        Setting::CodeFont => "Code font",
    }
}

pub(super) fn theme_label(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "System",
        Theme::Light => "Light",
        Theme::Dark => "Dark",
    }
}

pub(super) fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::ReadOnly => "Read only",
        Mode::Ask => "Ask",
        Mode::Auto => "Auto",
        Mode::Bypass => "Bypass",
    }
}

pub(super) fn days_label(days: u64) -> String {
    if days == 0 {
        "Never".into()
    } else {
        format!("After {days} days")
    }
}

/// Anchored option menu for a settings value row.
pub(super) fn setting_menu(ui: &mut Ui<'_>, s: &State, look: &Look, setting: Setting, at: Rect) {
    let wide = matches!(
        setting,
        Setting::Proxy
            | Setting::Accent
            | Setting::InterfaceFont
            | Setting::TextFont
            | Setting::CodeFont
            | Setting::LightTheme
            | Setting::DarkTheme
    );
    let width = if wide { 248. } else { at.w.max(176.) };
    let up = at.y > ui.window_size().1 / 2.;
    let edge = if up { at.y - 4. } else { at.y + at.h + 4. };
    let left = at.x + at.w - width;
    let first = ui.local("options_first", || 0usize);
    beside(ui, s);
    let (_, scroll) = popup(ui, look, left, edge, width, up, |ui| {
        let p = &s.settings.prefs;
        match setting {
            Setting::Folder => {
                let last = option_row(ui, look, "Last used", p.folder.is_empty());
                on(s, last, || Msg::Preference(Preference::LastFolder));
                let choose = option_row(ui, look, "Choose folder…", false);
                on(s, choose, || Msg::Preference(Preference::ChooseFolder));
            }
            Setting::Mode => {
                let current = current_mode(s, true);
                for mode in offered_modes(s, true) {
                    let r = ui.key(mode_label(mode), |ui| {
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
                let default = option_row(ui, look, "System default", p.editor.is_empty());
                on(s, default, || {
                    Msg::Preference(Preference::Editor(String::new()))
                });
                for name in &s.page.editors {
                    let r = ui.key(name, |ui| option_row(ui, look, name, name == &p.editor));
                    on(s, r, || Msg::Preference(Preference::Editor(name.clone())));
                }
            }
            Setting::Proxy => {
                let mut draft = s.design.field.clone();
                let address = proxy_address(&draft);
                let entered = field_row(
                    ui,
                    look,
                    &mut draft,
                    "http://127.0.0.1:7890",
                    "Proxy address",
                    address.is_some(),
                    Some("Use this proxy"),
                );
                if !draft.is_empty() && address.is_none() {
                    ui.row().w_fill().px(8).py(4).children(|ui| {
                        caption(ui, look, "Invalid proxy address", 12., Face::Regular, FAULT);
                    });
                }
                if draft != s.design.field {
                    s.send(Msg::Preference(Preference::Filter(draft)));
                } else if entered && let Some(address) = address {
                    s.send(Msg::Preference(Preference::Proxy(address)));
                }
                let follow = option_row(ui, look, "System", p.proxy.is_empty());
                on(s, follow, || {
                    Msg::Preference(Preference::Proxy(String::new()))
                });
                let off = option_row(ui, look, "Off", p.proxy == PROXY_OFF);
                on(s, off, || {
                    Msg::Preference(Preference::Proxy(PROXY_OFF.into()))
                });
            }
            Setting::Store => {
                let own = s.page.store == s.page.data;
                let default = option_row(ui, look, "Default", own);
                on(s, default, || {
                    Msg::Preference(Preference::Store(String::new()))
                });
                let choose = option_row(ui, look, "Choose folder…", false);
                on(s, choose, || Msg::Preference(Preference::ChooseStore));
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
                    let r = ui.key(theme_label(theme), |ui| {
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
                if let Some(choice) = theme_menu(ui, look, dark, name, &s.design.themes, first) {
                    s.send(Msg::Preference(Preference::Appearance(setting, choice)));
                }
            }
            Setting::Accent | Setting::InterfaceFont | Setting::TextFont | Setting::CodeFont => {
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
                let picked =
                    appearance_menu(ui, look, &mut draft, hex, chosen, &s.design.families, first);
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
    ui.local_mut("options_first", || 0usize, |f| *f = next);
}
