use super::{
    search::{pending_spinner, store, thread_age},
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Color, Key, Place, Ui};
use nimbeam_core::Conversation;
use nimbeam_locale::t;

pub const ROW: f32 = MENU_H;

pub(super) fn query_field(
    ui: &mut Ui<'_>,
    look: &Look,
    hint: &str,
    text: &mut String,
) -> cpui::Response {
    let theme = cpui::Theme {
        font_size: look.font(15., Face::Regular, false).size,
        control_height: 32.,
        ..ui.theme()
    };
    ui.with_theme(theme, |ui| {
        ui.text_input(text)
            .unframed()
            .placeholder(hint)
            .aria_label(hint)
            .w_fill()
            .response()
    })
}

/// Draws a panel in front of the window. The body gets the height its list may take.
pub fn sheet(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    close: &str,
    body: impl FnOnce(&mut Ui<'_>, f32, f32),
) {
    let (win_w, win_h) = ui.window_size();
    let width = 600f32.min(win_w - 48.).max(200.);
    let top = (win_h / 5.).round();
    let room = (420f32.min(win_h - top - 24.) - 61.).max(46.);
    if veil(ui, look, close).clicked() || ui.take_key(Key::Escape) {
        s.send(Msg::Dismiss)
    }
    let left = ((win_w - width) / 2.).round().max(12.);
    let alpha = arriving(ui);
    ui.overlay(Place::At(left, top)).w(width).children(|ui| {
        surface(ui.column(), look, 14., alpha)
            .w_fill()
            .shadow(32, 8, Color::hex(0).alpha(0.16))
            .children(|ui| {
                ui.scroll()
                    .w_fill()
                    .h(cpui::Sizing::Fit)
                    .max_h(room + 61.)
                    .children(|ui| body(ui, width, room))
            });
    });
}

/// The row that the arrow keys move to in a list of `n` rows.
pub fn moved_to(ui: &mut Ui<'_>, s: &State, n: usize, selected: usize, room: f32) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let i = selected.min(n - 1);
    let page = (room / ROW) as usize;
    let mut hit = |id, key| pressed(ui, s, id) || ui.take_key(key);
    if hit("menu_up", Key::Up) {
        Some(if i == 0 { n - 1 } else { i - 1 })
    } else if hit("menu_down", Key::Down) {
        Some((i + 1) % n)
    } else if hit("menu_page_up", Key::PageUp) {
        Some(i.saturating_sub(page))
    } else if hit("menu_page_down", Key::PageDown) {
        Some((i + page).min(n - 1))
    } else {
        None
    }
}

/// Draws the list of conversations that were started in a terminal.
pub fn import_dialog(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let m = &s.import;
    if !m.open {
        return;
    }
    sheet(ui, s, look, t!("Close import"), |ui, _, room| {
        query(ui, s, look, room);
        let note = if !m.problem.is_empty() {
            &m.problem
        } else if m.list.is_none() {
            t!("Reading conversations")
        } else if !m.hits.is_empty() {
            ""
        } else if m.query.trim().is_empty() {
            t!("No conversations to import")
        } else {
            t!("No matching conversations")
        };
        ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
        if !note.is_empty() {
            let tone = if m.problem.is_empty() { SOFT } else { FAULT };
            ui.row().w_fill().px(16).py(14).children(|ui| {
                ink(ui, look, note, 13., Face::Regular, tone, false).w_fill();
            });
        }
        if !m.hits.is_empty() {
            let room = if note.is_empty() { room } else { room - 46. };
            results(ui, s, look, room.max(ROW))
        }
    })
}

fn query(ui: &mut Ui<'_>, s: &State, look: &Look, room: f32) {
    let m = &s.import;
    if let Some(i) = moved_to(ui, s, m.hits.len(), m.selected, room) {
        s.send(Msg::Import(ImportMsg::Select(i, true)))
    }
    let line = ui.row().w_fill().h(48).px(14).gap(8).items_center();
    line.children(|ui| {
        ui.row()
            .w(20)
            .center()
            .children(|ui| symbol(ui, look, "magnifyingglass", 15., SOFT));
        let mut query = m.query.clone();
        let r = query_field(ui, look, t!("Import a conversation"), &mut query);
        if query != m.query {
            s.send(Msg::Import(ImportMsg::Query(query)))
        }
        claim(ui, s, &r, Focus::Menu("import_query"));
        if r.submitted() {
            s.send(Msg::Import(ImportMsg::Choose))
        }
        if pending_spinner(ui, m.list.is_none() || m.chosen.is_some()) {
            spinner(ui, look, 12., SOFT, t!("Reading"))
        } else {
            ui.row().size(12, 12).children(|_| {});
        }
    });
}

fn results(ui: &mut Ui<'_>, s: &State, look: &Look, room: f32) {
    let m = &s.import;
    let Some(all) = &m.list else { return };
    let pointer = ui.pointer();
    let moved = pointer.is_some() && pointer != ui.local("import_pointer", || None::<(f32, f32)>);
    store(ui, "import_pointer", pointer);
    ui.column().w_fill().p(6).children(|ui| {
        let list = ui
            .list(m.hits.len())
            .h((m.hits.len() as f32 * ROW).min(room))
            .row_height(ROW)
            .row_key(|k| m.hits[k])
            .show(|ui, k| row(ui, s, look, &all[m.hits[k]], k, moved));
        if ui.local("import_reveal", || 0) != m.reveal {
            ui.scroll_to_row(&list, m.selected);
            store(ui, "import_reveal", m.reveal)
        }
    });
}

fn row(ui: &mut Ui<'_>, s: &State, look: &Look, c: &Conversation, k: usize, moved: bool) {
    let chosen = s.import.selected == k;
    let hover = look.color(look.chosen());
    let ago = thread_age(s.now_ms, c.at_ms);
    let agent = s.settings.label(c.member);
    let folder = folder_name(&c.folder);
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
            ui.row().w(20).center().children(|ui| {
                face(ui, s, look, c.member.agent, 16.);
            });
            let label = format!("{}, {}, {agent}, {ago}", c.title, c.folder);
            let r = action(ui, &label, chosen, ROW);
            if r.clicked() {
                s.send(Msg::Import(ImportMsg::Select(k, false)));
                s.send(Msg::Import(ImportMsg::Choose))
            }
            caption(
                ui,
                look,
                &c.title,
                13.,
                if chosen { Face::Medium } else { Face::Regular },
                INK,
            )
            .w_fill();
            ui.row()
                .max_w(160)
                .children(|ui| caption(ui, look, folder, 12., Face::Regular, SOFT).response());
            digits(ui, look, &ago, 12., Face::Regular, SOFT);
        });
    if moved && area.hovered() && !chosen {
        s.send(Msg::Import(ImportMsg::Select(k, false)))
    }
}
