//! The changed files in the folder of a thread on another computer.

use crate::view::{
    theme::{Face, Look, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Sizing, Ui};
use nimbeam_link::{
    Action, Found, Place,
    session::{Panel, Session},
};
use nimbeam_locale::t;

pub fn changes(ui: &mut Ui<'_>, look: &Look, session: &mut Session) {
    let Some(open) = &session.open else { return };
    let Some(changes) = &open.changes else { return };
    let centre = |ui: &mut Ui<'_>, text: &str| {
        ui.column().fill().center().children(|ui| {
            caption(ui, look, text, 13., Face::Regular, FAINT);
        })
    };
    if !changes.ready {
        ui.column()
            .fill()
            .center()
            .children(|ui| spinner(ui, look, 16., FAINT, t!("Loading")));
        return;
    }
    if changes.files.is_empty() {
        let none = changes.blocked.is_empty();
        return centre(
            ui,
            if none {
                t!("No changes")
            } else {
                &changes.blocked
            },
        );
    }
    let (mut toggle, mut panel) = (None, None);
    let allowed = changes.blocked.is_empty();
    ui.scroll().fill().px(24).pt(12).pb(24).children(|ui| {
        for file in &changes.files {
            let found = open.files.get(&file.path);
            let loading = session.loading_file(&file.path);
            ui.key(&file.path, |ui| {
                let line = menu_row(ui, look, false);
                let r = line.children(|ui| {
                    let mark = if found.is_some() || loading {
                        "chevron.down"
                    } else {
                        "chevron.right"
                    };
                    menu_mark(ui, look, mark, SOFT);
                    path_text(ui, look, &file.path, 12.5);
                    for (sign, n, tone) in [('+', file.added, DONE), ('-', file.removed, FAULT)] {
                        if n > 0 {
                            caption(ui, look, &format!("{sign}{n}"), 12., Face::Mono, tone);
                        }
                    }
                    action(ui, &file.path, found.is_some(), MENU_H)
                });
                if r.clicked() {
                    toggle = Some(file.path.clone())
                }
                match found {
                    Some(Found::File(places)) => {
                        for (k, place) in places.iter().enumerate() {
                            if ui.key(k, |ui| hunk(ui, look, place, allowed)) {
                                let path = file.path.clone();
                                let seen = changes.seen.clone();
                                panel = Some(Panel::Discard(seen, path, place.id.clone()))
                            }
                        }
                    }
                    Some(Found::Nothing(reason)) => {
                        ui.row().px(28).py(6).children(|ui| {
                            caption(ui, look, reason, 12., Face::Regular, FAINT);
                        });
                    }
                    _ if loading => ui
                        .row()
                        .w_fill()
                        .h(36)
                        .center()
                        .children(|ui| spinner(ui, look, 14., FAINT, t!("Loading"))),
                    _ => {}
                }
            })
        }
    });
    let rule = ui.row().w_fill().h(1).bg(look.color(LINE));
    rule.children(|_| {});
    let foot = ui.row().w_fill().h(44).px(24).gap(8).items_center();
    foot.children(|ui| {
        symbol(ui, look, "arrow.triangle.branch", 12., FAINT);
        let text = if allowed {
            &changes.branch
        } else {
            &changes.blocked
        };
        caption(ui, look, text, 12., Face::Regular, SOFT).w_fill();
        if allowed && main_button(ui, look, t!("Commit"), INK).clicked() {
            panel = Some(Panel::Commit(changes.seen.clone()))
        }
    });
    if let Some(path) = toggle {
        session.toggle_file(path)
    }
    if let Some(panel) = panel {
        session.present(panel)
    }
}

/// A place with changes. Says whether it is to be taken back.
fn hunk(ui: &mut Ui<'_>, look: &Look, place: &Place, allowed: bool) -> bool {
    let font = look.font(look.size - 1., Face::Mono, false);
    let height = look.line_height(ui.font_system(), font);
    let last = place.lines.iter().map(|line| line.number).max();
    let digits = last.unwrap_or_default().to_string().len();
    let gutter = ui.font_system().measure(font, "0") * digits as f32 + 10.;
    let shown = ui.local("over_hunk", || false);
    let area = ui.column().w_fill().pb(8);
    let (discard, area) = area.children_with_response(|ui| {
        let block = ui.column().w_fill().py(6).rounded(look.radius(8.));
        block.bg(look.color(MIST)).children(|ui| {
            for line in &place.lines {
                let ground = match line.sign.as_str() {
                    "+" => ADDED,
                    "-" => REMOVED,
                    _ => MIST,
                };
                let row = ui.row().w_fill().pl(12).pr(36).min_h(height).items_start();
                row.bg(look.color(ground)).children(|ui| {
                    let number = line.number.to_string();
                    let size = look.size - 1.;
                    ink(ui, look, &number, size, Face::Mono, FAINT, false).w(gutter);
                    ink(ui, look, &line.sign, size, Face::Mono, SOFT, false).w(14);
                    if line.spans.is_empty() {
                        let text = ink(ui, look, &line.text, size, Face::Mono, INK, false);
                        text.w(Sizing::FILL).selectable();
                    } else {
                        super::blocks::code_text(ui, look, line.spans.iter())
                            .w(Sizing::FILL)
                            .text_size(font.size)
                            .line_height(height)
                            .selectable();
                    }
                })
            }
        });
        if !allowed || place.id.is_empty() {
            return false;
        }
        block_corner(ui, look, shown, &[("arrow.uturn.backward", t!("Discard"))]).is_some()
    });
    if area.hovered() != shown {
        ui.local_mut("over_hunk", || false, |value| *value = area.hovered());
        ui.request_repaint()
    }
    discard
}

/// The files and the message of a commit.
pub fn commit(ui: &mut Ui<'_>, look: &Look, session: &mut Session, seen: &str) {
    let Some((thread, changes)) = session
        .open
        .as_ref()
        .and_then(|o| Some((o.thread, o.changes.as_ref()?)))
    else {
        return;
    };
    if changes.seen != seen || !changes.blocked.is_empty() {
        let text = if changes.blocked.is_empty() {
            t!("The changes are new. Review them again.")
        } else {
            &changes.blocked
        };
        ink(ui, look, text, 13., Face::Regular, SOFT, false).w_fill();
        return;
    }
    let mut message = None;
    text_box(ui, look, t!("Commit message"), &session.input, 2, |text| {
        message = Some(text)
    });
    for file in &changes.files {
        let on = !session.excluded.contains(&file.path);
        let r = ui.key(&file.path, |ui| {
            menu_row(ui, look, false).children(|ui| {
                let (mark, tone) = if on {
                    ("checkmark.square.fill", ACCENT)
                } else {
                    ("square", FAINT)
                };
                menu_mark(ui, look, mark, tone);
                path_text(ui, look, &file.path, 12.5);
                action(ui, &file.path, on, MENU_H)
            })
        });
        if r.clicked() && !session.excluded.remove(&file.path) {
            session.excluded.insert(file.path.clone());
        }
    }
    let files = changes.files.iter().map(|f| &f.path);
    let paths: Vec<_> = files
        .filter(|path| !session.excluded.contains(*path))
        .cloned()
        .collect();
    let ready = !paths.is_empty()
        && !session.input.trim().is_empty()
        && session.pending.is_none()
        && session.up();
    let clicked = ui.row().w_fill().gap(8).justify_end().children(|ui| {
        if chip(ui, look, t!("Cancel"), |_| {}).clicked() {
            session.close();
            return false;
        }
        let label = t!("Commit {count}", count = paths.len());
        main_button(ui, look, &label, if ready { INK } else { OFF }).clicked()
    });
    if clicked && ready {
        let action = Action::Commit {
            thread,
            seen: seen.into(),
            paths,
            message: session.input.clone(),
        };
        session.pending = session.act(action)
    }
    if let Some(text) = message {
        session.input = text
    }
}
