use crate::view::{
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Ui, accesskit::Role};
use nimbeam_locale::t;

/// The MCP servers of the user with a row to add one.
pub fn server_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    for (i, server) in s.settings.servers.iter().enumerate() {
        ui.key(i, |ui| {
            let height = look.spacing(52.).max(46.);
            let row = menu_item(ui, look, false, 8.).w_fill().h(height).gap(10);
            row.children(|ui| {
                let r = action(ui, &t!("Edit {name}", name = server.name), false, height);
                on(s, r, || Msg::Server(ServerMsg::Edit(i)));
                let name_tone = if server.off { SOFT } else { INK };
                hint_label(ui, look, &r, &server.name, "");
                let target = if server.url.is_empty() {
                    &server.command
                } else {
                    &server.url
                };
                let tone = if server.usable() { FAINT } else { FAULT };
                ui.column().w_fill().min_w(0).gap(2).children(|ui| {
                    caption(ui, look, &server.name, 13., Face::Medium, name_tone).w_fill();
                    caption(ui, look, target, 12., Face::Regular, tone).w_fill();
                });
                if tone == FAULT {
                    symbol(ui, look, "exclamationmark.circle.fill", 14., FAULT);
                }
                let r = icon_button(ui, look, "trash", &t!("Remove {name}", name = server.name));
                on(s, r, || {
                    let title = t!("Remove {name}?", name = server.name);
                    s.removal(title, Msg::Server(ServerMsg::Remove(server.clone())))
                });
                let r = on_off(ui, look, &t!("Use {name}", name = server.name), !server.off);
                if r.changed() {
                    s.send(Msg::Server(ServerMsg::Switch(i)))
                }
            });
        });
    }
    on(s, add_item(ui, look, t!("Add server")), || {
        Msg::Server(ServerMsg::Add)
    });
    if let Some(edit) = &s.servers.edit {
        server_popup(ui, s, look, edit)
    }
}

fn server_popup(ui: &mut Ui<'_>, s: &State, look: &Look, edit: &ServerEdit) {
    let (w, h) = ui.window_size();
    let width = 420.;
    behind(ui, s, look);
    popup(
        ui,
        look,
        (w - width) / 2.,
        ((h - 320.) / 2.).max(MENU_TOP),
        width,
        false,
        |ui| {
            ui.column().w_fill().p(12).gap(10).children(|ui| {
                let title = edit.title();
                caption(ui, look, title, 14., Face::Semibold, INK).aria_role(Role::Heading);
                let problem = if edit.name.is_empty() {
                    ""
                } else {
                    edit.name_problem(s)
                };
                let label = ("server name", t!("Name"));
                let name = |text| Msg::Server(ServerMsg::Name(text));
                let mut save = entry(ui, s, look, label, &edit.name, problem, name);
                let problem = if edit.target.is_empty() {
                    ""
                } else {
                    edit.target_problem()
                };
                let label = ("server target", t!("Command or address"));
                let target = |text| Msg::Server(ServerMsg::Target(text));
                save |= entry(ui, s, look, label, &edit.target, problem, target);
                let label = if edit.remote() {
                    t!("Variable with the token")
                } else {
                    t!("Environment variables")
                };
                let mut note = edit.names_problem().to_owned();
                if note.is_empty() && !s.finding {
                    let mut missing = edit.variables();
                    missing.retain(|name| s.stage.environment.get(name).is_none());
                    let names = missing.join(", ");
                    match missing.len() {
                        0 => {}
                        1 => note = t!("{names} is not set", names),
                        _ => note = t!("{names} are not set", names),
                    }
                }
                let label = ("server names", label);
                let names = |text| Msg::Server(ServerMsg::Names(text));
                save |= entry(ui, s, look, label, &edit.names, &note, names);
                if save {
                    s.send(Msg::Server(ServerMsg::Save))
                }
                ui.row().w_fill().justify_end().gap(8).children(|ui| {
                    on(s, chip(ui, look, t!("Cancel"), |_| {}), || Msg::Dismiss);
                    on(s, main_button(ui, look, t!("Save"), INK), || {
                        Msg::Server(ServerMsg::Save)
                    });
                });
            });
        },
    );
}

/// A field with a note under it. Tells whether the user confirms the text.
pub(super) fn entry(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    (id, label): (&'static str, &str),
    text: &str,
    note: &str,
    change: impl FnOnce(String) -> Msg,
) -> bool {
    ui.column().w_fill().gap(4).children(|ui| {
        caption(ui, look, label, 12., Face::Medium, SOFT).w_fill();
        let r = ui.key(id, |ui| {
            named_box(ui, look, label, "", text, 1, |text| s.send(change(text)))
        });
        claim(ui, s, &r, Focus::Menu(id));
        if !note.is_empty() {
            ui.row().w_fill().px(8).children(|ui| {
                crate::view::theme::ink(ui, look, note, 12., Face::Regular, WAIT, false).w_fill();
            });
        }
        r.submitted() || r.focused() && pressed(ui, s, "field_confirm")
    })
}
