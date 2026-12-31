use super::{
    import::{ROW, moved_to, query_field, sheet},
    search::{pending_spinner, store},
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Sizing, Ui};
use nimbeam_core::{QuestionKind, own_path, remote_folder};
use nimbeam_locale::{t, tr};

/// Draws the choice of a host and of a folder on it.
pub fn host_dialog(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let m = &s.host;
    if !m.open {
        return;
    }
    sheet(ui, s, look, t!("Close hosts"), |ui, _, room| {
        if let Some(q) = &m.question {
            question(ui, s, look, &q.text, q.kind);
            return;
        }
        query(ui, s, look, room);
        let place = m.target.as_ref().zip(m.folders.as_ref());
        let place = place.map(|(host, f)| remote_folder(host, &f.path));
        let place = place.as_deref().map(own_path).unwrap_or_default();
        let (note, tone) = if !m.problem.is_empty() {
            (m.problem.as_str(), FAULT)
        } else if !m.stage.is_empty() {
            (tr(m.stage), SOFT)
        } else if !m.rows.is_empty() {
            (&*place, SOFT)
        } else if m.folders.is_some() {
            (t!("No matching folders"), SOFT)
        } else {
            (t!("Type user@host"), SOFT)
        };
        ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
        if !note.is_empty() {
            ui.row().w_fill().px(16).py(14).children(|ui| {
                ink(ui, look, note, 13., Face::Regular, tone, false).w_fill();
            });
        }
        if !m.rows.is_empty() {
            let room = if note.is_empty() { room } else { room - 46. };
            rows(ui, s, look, room.max(ROW))
        }
    })
}

fn question(ui: &mut Ui<'_>, s: &State, look: &Look, text: &str, kind: QuestionKind) {
    ui.column()
        .w_fill()
        .p(16)
        .gap(look.spacing(12.))
        .children(|ui| {
            caption(ui, look, "SSH", 14., Face::Semibold, INK)
                .aria_role(cpui::accesskit::Role::Heading);
            ink(ui, look, text.trim(), 13., Face::Regular, INK, false).w_fill();
            if kind == QuestionKind::Secret {
                let mut secret = s.host.secret.clone();
                let r = ui
                    .text_input(&mut secret)
                    .password()
                    .aria_label(text.trim())
                    .w_fill()
                    .response();
                claim(ui, s, &r, Focus::Menu("host"));
                if secret != s.host.secret {
                    s.send(Msg::Host(HostMsg::Secret(secret)))
                }
                if r.submitted() {
                    s.send(Msg::Host(HostMsg::Answer))
                }
            }
            ui.row().w_fill().gap(8).justify_end().children(|ui| {
                let r = chip(ui, look, t!("Cancel"), |_| {});
                on(s, r, || Msg::Dismiss);
                if kind != QuestionKind::Notice {
                    let r = main_button(ui, look, t!("Continue"), INK);
                    on(s, r, || Msg::Host(HostMsg::Answer))
                }
            })
        });
}

fn query(ui: &mut Ui<'_>, s: &State, look: &Look, room: f32) {
    let m = &s.host;
    if let Some(i) = moved_to(ui, s, m.rows.len(), m.selected, room) {
        s.send(Msg::Host(HostMsg::Select(i, true)))
    }
    let line = ui.row().w_fill().h(48).px(14).gap(8).items_center();
    line.children(|ui| {
        ui.row()
            .w(20)
            .center()
            .children(|ui| symbol(ui, look, "server", 15., SOFT));
        let host = m.target.as_ref().map(|t| t.display_name().into_owned());
        let hint = match &host {
            Some(host) => t!("Folder on {host}", host),
            None if cfg!(windows) => t!("Connect over SSH or to WSL").into(),
            None => t!("Connect to a host over SSH").into(),
        };
        let mut query = m.query.clone();
        let r = query_field(ui, look, &hint, &mut query);
        if query != m.query {
            s.send(Msg::Host(HostMsg::Query(query)))
        }
        claim(ui, s, &r, Focus::Menu("host"));
        if r.submitted() {
            s.send(Msg::Host(HostMsg::Choose))
        }
        if pending_spinner(ui, !m.stage.is_empty()) {
            spinner(ui, look, 12., SOFT, tr(m.stage))
        } else {
            ui.row().size(12, 12).children(|_| {});
        }
    });
}

fn rows(ui: &mut Ui<'_>, s: &State, look: &Look, room: f32) {
    let m = &s.host;
    let pointer = ui.pointer();
    let moved = pointer.is_some() && pointer != ui.local("host_pointer", || None::<(f32, f32)>);
    store(ui, "host_pointer", pointer);
    ui.column().w_fill().p(6).children(|ui| {
        let list = ui
            .list(m.rows.len())
            .h((m.rows.len() as f32 * ROW).min(room))
            .row_height(ROW)
            .show(|ui, k| row(ui, s, look, k, moved));
        if ui.local("host_reveal", || 0) != m.reveal {
            ui.scroll_to_row(&list, m.selected);
            store(ui, "host_reveal", m.reveal)
        }
    });
}

fn row(ui: &mut Ui<'_>, s: &State, look: &Look, k: usize, moved: bool) {
    let chosen = s.host.selected == k;
    let hover = look.color(look.chosen());
    let name = match &s.host.rows[k] {
        HostRow::Host(target) => target.display_name(),
        _ => Default::default(),
    };
    let (icon, label) = match &s.host.rows[k] {
        HostRow::Host(_) => ("server", &*name),
        HostRow::Use => ("checkmark", t!("Use this folder")),
        HostRow::Up => ("arrow.up", t!("Parent folder")),
        HostRow::Folder(name) => ("folder", name.as_str()),
        HostRow::Path(path) => ("folder", path.as_str()),
    };
    let (_, area) = ui
        .row()
        .w_fill()
        .h(ROW)
        .px(8)
        .gap(8)
        .items_center()
        .rounded(look.radius(8.))
        .bg(hover.alpha(if chosen { hover.a } else { 0. }))
        .children_with_response(|ui| {
            let r = action(ui, label, chosen, ROW);
            if r.clicked() {
                s.send(Msg::Host(HostMsg::Select(k, false)));
                s.send(Msg::Host(HostMsg::Choose))
            }
            ui.row()
                .w(20)
                .center()
                .children(|ui| symbol(ui, look, icon, 14., SOFT));
            caption(
                ui,
                look,
                label,
                13.,
                if chosen { Face::Medium } else { Face::Regular },
                INK,
            )
            .w(Sizing::FILL);
        });
    if moved && area.hovered() && !chosen {
        s.send(Msg::Host(HostMsg::Select(k, false)))
    }
}
