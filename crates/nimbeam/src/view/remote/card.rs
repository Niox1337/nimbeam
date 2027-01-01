//! The request of an agent on another computer.

use super::blocks::piece;
use crate::view::{
    theme::{Face, Look, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Color, Sizing, Ui};
use nimbeam_link::{
    Block, Card, Filled, Item, Kind, Reply,
    session::{Piece, Session, Way, filled, pieces, plain_block},
};
use nimbeam_locale::t;
use std::time::Duration;

/// Shows the request that waits in the open thread. Returns the height of its card.
pub fn card(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    session: &mut Session,
    now: Duration,
    pick: &mut crate::select::Pick,
) -> f32 {
    let up = session.up();
    let Some(open) = &mut session.open else {
        return 0.;
    };
    let Some(card) = &open.ask else { return 0. };
    let sent = session.acts.iter().find_map(|a| match &a.action {
        nimbeam_link::Action::Answer { ask, .. } if *ask == card.ask => Some(a.way),
        _ => None,
    });
    let form = &mut open.form;
    let (reply, area) = ui.key((&card.ask, &card.seen), |ui| {
        let alpha = arriving(ui);
        surface(ui.column(), look, 14., alpha)
            .w_fill()
            .max_w(look.column)
            .shadow(18, 4, Color::hex(0).alpha(0.1))
            .children_with_response(|ui| {
                head(ui, look, card);
                let room = (ui.window_size().1 * 0.35).clamp(64., 320.);
                let body = ui.scroll().w_fill().h(Sizing::Fit).max_h(room);
                body.px(12).py(10).gap(12).children(|ui| {
                    let note = [Block::line(Kind::Text, t!("Answer this on the computer."))];
                    for part in pieces(&card.detail) {
                        let at = part.start();
                        let (blocks, part) = match plain_block(&card.detail[at]).as_str() {
                            "Answer this on the computer." => (&note[..], Piece::One(0)),
                            _ => (&card.detail[..], part),
                        };
                        ui.key(("detail", at), |ui| {
                            piece(
                                ui,
                                s,
                                look,
                                blocks,
                                part,
                                pick,
                                super::blocks::Source::Request,
                            );
                        })
                    }
                    let locked = !up || sent.is_some();
                    for (i, (item, fill)) in card.form.iter().zip(form.iter_mut()).enumerate() {
                        ui.key(i, |ui| question(ui, look, item, fill, locked))
                    }
                });
                foot(ui, look, card, form, sent)
            })
    });
    if let Some(reply) = reply {
        session.answer(reply, now)
    }
    area.rect().h
}

fn rule(ui: &mut Ui<'_>, look: &Look) {
    ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {})
}

fn head(ui: &mut Ui<'_>, look: &Look, card: &Card) {
    let head = ui.row().w_fill().h(42).px(12).gap(8).items_center();
    head.children(|ui| {
        super::logo(ui, look, &card.logo, &card.agent, 18.);
        caption(ui, look, &card.title, 13., Face::Medium, INK);
        halo(ui, look, WAIT);
        if card.changed {
            caption(ui, look, t!("Changed"), 12., Face::Medium, WAIT);
        }
    });
    rule(ui, look)
}

fn foot(
    ui: &mut Ui<'_>,
    look: &Look,
    card: &Card,
    form: &[Filled],
    sent: Option<Way>,
) -> Option<Reply> {
    rule(ui, look);
    let foot = ui.row().w_fill().min_h(44).p(8).gap(6).items_center();
    foot.justify_end().flex_wrap().children(|ui| {
        if let Some(way) = sent {
            let text = match way {
                Way::Going => t!("Sending"),
                Way::Open => t!("Checking"),
                Way::Done => t!("Received"),
            };
            caption(ui, look, text, 12., Face::Regular, SOFT);
            return None;
        }
        let mut reply = None;
        for (i, choice) in card.choices.iter().enumerate() {
            let ready = !matches!(choice.reply, Reply::Send { .. }) || filled(card, form);
            let r = ui.key(i, |ui| {
                if choice.main {
                    main_button(ui, look, &choice.name, if ready { INK } else { OFF })
                } else {
                    chip(ui, look, &choice.name, |_| {})
                }
            });
            if ready && r.clicked() {
                reply = Some(choice.reply.clone())
            }
        }
        reply
    })
}

fn question(ui: &mut Ui<'_>, look: &Look, item: &Item, fill: &mut Filled, locked: bool) {
    let area = ui.column().w_fill().gap(4).disabled(locked);
    area.children(|ui| {
        if !item.header.is_empty() {
            caption(ui, look, &item.header, 12., Face::Medium, FAINT);
        }
        if !item.text.is_empty() {
            ink(ui, look, &item.text, 13., Face::Medium, INK, false).w_fill();
        }
        for (i, pick) in item.options.iter().enumerate() {
            let chosen = fill.selected.contains(&i);
            let two = !pick.description.is_empty();
            let height = if two { 46. } else { MENU_H };
            let r = ui.key(i, |ui| {
                let row = menu_row(ui, look, chosen).h(Sizing::Fit).min_h(height);
                row.gap(8).py(4).children(|ui| {
                    let ground = if chosen { ACCENT } else { HOVER };
                    let tone = if chosen { PAPER } else { SOFT };
                    let corner = if item.multiple { 6. } else { 10. };
                    let mark = ui.row().size(20, 20).center().rounded(look.radius(corner));
                    mark.bg(look.color(ground)).children(|ui| {
                        digits(ui, look, &(i + 1).to_string(), 11., Face::Medium, tone);
                    });
                    ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                        ink(ui, look, &pick.label, 13., Face::Regular, INK, false);
                        for (text, face) in [
                            (&pick.description, Face::Regular),
                            (&pick.preview, Face::Mono),
                        ] {
                            if !text.is_empty() {
                                ink(ui, look, text, 12., face, SOFT, false);
                            }
                        }
                    });
                    menu_check(ui, look, chosen);
                    action(ui, &pick.label, chosen, height)
                })
            });
            if !r.clicked() {
                continue;
            }
            if chosen {
                fill.selected.retain(|at| *at != i);
                continue;
            }
            if !item.multiple {
                fill.selected.clear();
                fill.own.clear()
            }
            fill.selected.push(i);
            fill.selected.sort_unstable()
        }
        if item.custom || item.options.is_empty() {
            let hint = match item.kind.as_str() {
                "integer" => t!("Whole number"),
                "number" => t!("Number"),
                _ => t!("Your answer"),
            };
            let mut new = None;
            let rows = if item.lines { 4 } else { 1 };
            text_box(ui, look, hint, &fill.own, rows, |text| new = Some(text));
            if let Some(text) = new {
                fill.own = text;
                if !item.multiple {
                    fill.selected.clear()
                }
            }
        }
    })
}
