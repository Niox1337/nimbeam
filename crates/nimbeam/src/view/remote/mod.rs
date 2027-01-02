//! The page of a thread on another computer.

mod blocks;
mod card;
mod changes;
mod compose;

pub use blocks::state_mark;

use super::{
    menus::{DETAIL_W, WIDE_W},
    settings_sections::confirm_popup,
    theme::{Face, caption},
    welcome::welcome,
    widgets::*,
    window::{bar_menu, bar_title, top_bar},
};
use crate::*;
use cpui::{Color, Ui};
use nimbeam_link::{
    Action, Change, Found, Kind,
    session::{Panel, Piece, Session, pieces},
};
use nimbeam_locale::{t, tr};
use nimbeam_style::logos::PROFILE_LOGOS;
use std::time::Duration;

/// The logo of an agent on another computer by its name.
pub fn logo(ui: &mut Ui<'_>, look: &Look, name: &str, label: &str, size: f32) {
    let at = PROFILE_LOGOS.iter().position(|(n, _)| *n == name);
    let image = look.logos.logo(at.unwrap_or(usize::MAX), None);
    super::logos::agent_mark(ui, image, label, size);
}

/// Draws the page of the computer at `i`.
pub fn page(ui: &mut Ui<'_>, s: &mut State, i: usize, scene: &mut Scene) {
    let now = Duration::from_nanos(now_ns());
    let mut session = std::mem::take(&mut s.remotes.list[i].session);
    if session.new && session.task.setup.folder.is_empty() && !session.offer.projects.is_empty() {
        session.start()
    }
    let name = s.remotes.list[i].name.clone();
    header(ui, s, &scene.look, &name, &mut session, now);
    scene.feed.pick.next_code = None;
    super::common::sheet(ui, s, scene, |ui, s, scene| {
        let look = &scene.look;
        lay_paper(ui, s, look, 0., false);
        ui.stack().fill().children(|ui| {
            let changed = session.open.as_ref().is_some_and(|o| o.changes.is_some());
            if changed {
                ui.column()
                    .fill()
                    .children(|ui| changes::changes(ui, look, &mut session))
            } else {
                conversation(ui, s, look, &mut session, &mut scene.feed.pick)
            }
            let over = ui.column().absolute().left(24).right(24).bottom(10);
            let height = over.items_center().gap(8).children(|ui| {
                note(ui, look, &mut session, now);
                if changed {
                    0.
                } else {
                    card::card(ui, s, look, &mut session, now, &mut scene.feed.pick)
                }
            });
            if ui.local_mut("card", || 0., |card| std::mem::replace(card, height)) != height {
                ui.request_repaint()
            }
        });
        compose::compose(ui, s, look, &mut session, now)
    });
    dialogs(ui, s, &scene.look, &mut session, &mut scene.feed.pick);
    let pick = &mut scene.feed.pick;
    if pick.hovered_code != pick.next_code {
        pick.hovered_code = pick.next_code;
        ui.request_repaint()
    }
    let waits = !session.out.is_empty();
    s.remotes.list[i].session = session;
    if waits {
        s.send(Msg::Tick)
    }
}

/// What to say about a connection that is not there.
fn away(ui: &mut Ui<'_>, session: &Session, now: Duration) -> &'static str {
    if let Some(text) = session.mismatch {
        return tr(text);
    }
    let (text, wait) = session.away(now);
    if let Some(wait) = wait {
        ui.request_repaint_after(wait)
    }
    text
}

fn header(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    name: &str,
    session: &mut Session,
    now: Duration,
) {
    top_bar(ui, s, look, column_pad(look, 0., 0., 0.)).children(|ui| {
        let thread = session.thread();
        let row = thread.and_then(|thread| session.row(thread));
        let title = match (row, thread) {
            (Some(row), _) => row.title.as_str(),
            (None, None) => t!("New thread"),
            _ => "",
        };
        let project = row.map_or("", |row| row.project.as_str());
        bar_title(ui, look, title, &[("desktop", name), ("", project)]);
        if !session.up() {
            let text = away(ui, session, now);
            ui.row().max_w(look.page / 3.).children(|ui| {
                caption(ui, look, text, 13., Face::Medium, WAIT);
            });
        }
        let Some(thread) = thread else { return };
        let pinned = row.is_some_and(|r| r.pinned);
        let open = session.open.as_ref().is_some_and(|o| o.changes.is_some());
        let tone = if open { ACCENT } else { SOFT };
        if toggle(ui, look, "plusminus", t!("Changes"), open, tone).clicked()
            && let Some(o) = &mut session.open
        {
            o.changes = (!open).then(Default::default);
            o.files.clear();
            session.subscribe()
        }
        let menu = session.panel == Some(Panel::Menu);
        let r = toggle(ui, look, "ellipsis", t!("Thread actions"), menu, SOFT);
        if r.clicked() {
            session.present(Panel::Menu)
        }
        if menu {
            let at = r.rect();
            let at = cpui::Rect::new(bar_menu(s, at, 188.), at.y, 188., at.h);
            menu_at(ui, s, look, at, 188., |ui| {
                thread_menu(ui, look, session, thread, pinned)
            })
        }
    });
}

fn thread_menu(ui: &mut Ui<'_>, look: &Look, session: &mut Session, thread: u64, pinned: bool) {
    if menu_line(ui, look, "pencil", t!("Rename"), "").clicked() {
        return session.present(Panel::Rename);
    }
    let (mark, label) = if pinned {
        ("pin.slash", t!("Unpin"))
    } else {
        ("pin", t!("Pin"))
    };
    let mut action = None;
    if menu_line(ui, look, mark, label, "").clicked() {
        action = Some(Action::Pin {
            thread,
            on: !pinned,
        })
    }
    if menu_line(ui, look, "arrow.triangle.branch", t!("Fork"), "").clicked() {
        action = Some(Action::Fork { thread })
    }
    if menu_line(ui, look, "archivebox", t!("Archive"), "").clicked() {
        action = Some(Action::Archive { thread })
    }
    if let Some(action) = action {
        session.close();
        session.act(action);
    }
}

/// What became of the last action, for a few seconds.
fn note(ui: &mut Ui<'_>, look: &Look, session: &mut Session, now: Duration) {
    let Some(note) = &session.note else { return };
    if note.until <= now {
        session.note = None;
        return;
    }
    ui.request_repaint_after(note.until - now);
    if note.good {
        return;
    }
    let area = surface(ui.row(), look, 10., 1.).max_w(480).px(12).py(8);
    area.shadow(12, 3, Color::hex(0).alpha(0.12))
        .children(|ui| {
            let text = ui
                .text(&note.text)
                .text_size(13)
                .text_color(look.color(INK));
            text.aria_role(cpui::accesskit::Role::Status);
        })
}

fn conversation(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    session: &mut Session,
    pick: &mut crate::select::Pick,
) {
    let Some(open) = &mut session.open else {
        welcome(ui, s, look);
        return;
    };
    if !open.loaded {
        ui.column()
            .fill()
            .center()
            .children(|ui| spinner(ui, look, 16., FAINT, t!("Loading")));
        return;
    }
    let first = usize::from(open.more);
    let count = first + open.pieces.len();
    let pad = column_pad(look, 0., 0., 0.);
    let below = 28. + ui.local("card", || 0_f32);
    let (mut earlier, mut fold, mut step, mut link) = (false, None, None, None);
    let list = ui
        .list(count)
        .fill()
        .stick_to_end()
        .estimated_row_height(48.)
        .row_key(|at| match at.checked_sub(first) {
            None => isize::MIN,
            Some(at) => open.pieces[at].start() as isize - open.shift as isize,
        })
        .show(|ui, at| {
            let part = |at: usize| Some(open.pieces[at.checked_sub(first)?]);
            let kind = |part| match part {
                Some(Piece::One(i)) => Some(&open.blocks[i].kind),
                _ => None,
            };
            let (own, before) = (part(at), at.checked_sub(1).and_then(part));
            let steps = |part| matches!(part, Some(Piece::Steps(..)));
            let top = if at == 0 || kind(own) == Some(&Kind::Prompt) {
                24.
            } else if steps(own) || steps(before) {
                8.
            } else if kind(own) == Some(&Kind::Item) && kind(before) == Some(&Kind::Item) {
                4.
            } else {
                12.
            };
            let row = ui.column().w_fill().pl(pad.left).pr(pad.right).pt(top);
            let row = row.when(at + 1 == count, |row| row.pb(below));
            row.children(|ui| {
                let Some(part) = own else {
                    ui.row().w_fill().justify_center().children(|ui| {
                        if open.earlier {
                            spinner(ui, look, 14., FAINT, t!("Loading"))
                        } else {
                            earlier = chip(ui, look, t!("Earlier"), |ui| {
                                symbol(ui, look, "arrow.up", 12., SOFT)
                            })
                            .clicked()
                        }
                    });
                    return;
                };
                let Piece::Steps(from, to) = part else {
                    link = blocks::piece(
                        ui,
                        s,
                        look,
                        &open.blocks,
                        part,
                        pick,
                        blocks::Source::Thread,
                    )
                    .or(link.take());
                    return;
                };
                let name = from as isize - open.shift as isize;
                let run = &open.blocks[from..to];
                let nested = run.len() > 1;
                let shown = !nested || open.unfolded.contains(&name);
                if nested && blocks::steps(ui, look, run, shown) {
                    fold = Some(name)
                }
                for (k, one) in run.iter().enumerate().filter(|_| shown) {
                    if ui.key(k, |ui| blocks::step(ui, look, one, nested))
                        && let Kind::Step { step: id, .. } = one.kind
                    {
                        step = id
                    }
                }
            })
        });
    if open.added > 0 {
        let (row, offset) = ui.top_row(&list);
        ui.set_top_row(&list, row + open.added, offset);
        open.added = 0
    }
    fade_end(ui, s, look, &list, 0.);
    if !ui.is_scrolled_to_end(&list) {
        let place = ui.row().absolute().left(0).right(0).bottom(below - 16.);
        let r = place.justify_center().children(|ui| {
            panel(ui, look, 1.)
                .children(|ui| icon_button(ui, look, "arrow.down", t!("Jump to end")))
        });
        if r.clicked() {
            ui.scroll_to_end(&list)
        }
    }
    if let Some(name) = fold
        && !open.unfolded.remove(&name)
    {
        open.unfolded.insert(name);
    }
    if earlier {
        session.show_earlier()
    }
    if let Some(step) = step {
        session.present(Panel::Step(step))
    }
    if let Some(link) = link {
        s.send(Msg::Read(Read::Open(Destination::Link(link))))
    }
}

/// The dialogs over the page.
fn dialogs(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    session: &mut Session,
    pick: &mut crate::select::Pick,
) {
    let (Some(panel), Some(thread)) = (session.panel.clone(), session.thread()) else {
        return;
    };
    if let Panel::Discard(seen, path, place) = &panel {
        let title = t!("Discard this change?");
        match confirm_popup(ui, look, title, (t!("Discard"), FAULT), path) {
            Some(true) => {
                session.close();
                session.act(Action::Discard {
                    thread,
                    seen: seen.clone(),
                    path: path.clone(),
                    place: place.clone(),
                });
            }
            Some(false) => session.close(),
            None => {}
        }
        return;
    }
    let (title, width) = match &panel {
        Panel::Rename => (t!("Rename"), DETAIL_W),
        Panel::Edit(_) => (t!("Edit prompt"), WIDE_W),
        Panel::Commit(_) => (t!("Commit"), WIDE_W),
        Panel::Step(_) => (t!("Step"), 720.),
        _ => return,
    };
    behind(ui, s, look);
    let (w, h) = ui.window_size();
    let top = (h / 5.).round().max(MENU_TOP);
    popup(ui, look, (w - width) / 2., top, width, false, |ui| {
        ui.column().w_fill().p(12).gap(10).children(|ui| {
            let heading = caption(ui, look, title, 14., Face::Semibold, INK);
            heading.aria_role(cpui::accesskit::Role::Heading);
            match &panel {
                Panel::Commit(seen) => changes::commit(ui, look, session, seen),
                Panel::Step(_) => detail(ui, s, look, session, pick),
                _ => edit(ui, look, session, thread, &panel),
            }
        })
    });
}

fn detail(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    session: &Session,
    pick: &mut crate::select::Pick,
) {
    match &session.found {
        Some(Found::Step(blocks)) => {
            for part in pieces(blocks) {
                let link = ui.key(part.start(), |ui| {
                    blocks::piece(ui, s, look, blocks, part, pick, blocks::Source::Step)
                });
                if let Some(link) = link {
                    s.send(Msg::Read(Read::Open(Destination::Link(link))))
                }
            }
        }
        Some(Found::Nothing(reason)) => {
            caption(ui, look, reason, 13., Face::Regular, FAINT);
        }
        _ => ui
            .row()
            .w_fill()
            .h(48)
            .center()
            .children(|ui| spinner(ui, look, 14., FAINT, t!("Loading"))),
    }
}

fn edit(ui: &mut Ui<'_>, look: &Look, session: &mut Session, thread: u64, panel: &Panel) {
    let (hint, rows) = match panel {
        Panel::Rename => (t!("Title"), 1),
        _ => (t!("Prompt"), 3),
    };
    let mut new = None;
    let r = text_box(ui, look, hint, &session.input, rows, |text| {
        new = Some(text)
    });
    if ui.local_mut("begin", || true, std::mem::take) {
        ui.focus(&r)
    }
    let ready = !session.input.trim().is_empty() && session.pending.is_none() && session.up();
    let clicked = ui.row().w_fill().gap(8).justify_end().children(|ui| {
        if chip(ui, look, t!("Cancel"), |_| {}).clicked() {
            session.close();
            return false;
        }
        main_button(ui, look, t!("Save"), if ready { INK } else { OFF }).clicked()
    });
    if ready && (clicked || rows == 1 && r.submitted()) {
        let input = session.input.clone();
        session.pending = session.act(match panel {
            Panel::Edit(ticket) => Action::Queue {
                thread,
                ticket: *ticket,
                change: Change::Text(input),
            },
            _ => Action::Rename {
                thread,
                title: input,
            },
        })
    }
    if let Some(text) = new {
        session.input = text
    }
}
