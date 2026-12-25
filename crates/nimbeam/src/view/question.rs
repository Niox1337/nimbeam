use super::{
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Sizing, Ui};
use nimbeam_core::{Answer, FormAction, Question};

/// The oldest request of the open thread that waits for an answer. Returns the height of its card.
pub fn question(ui: &mut Ui<'_>, s: &State, thread: u64, look: &Look) -> f32 {
    let Some(at) = s.stage.question(thread) else {
        return 0.;
    };
    let q = &s.stage.questions[at];
    let form = q.ask.form || !q.ask.questions.is_empty();
    let (_, card) = ui.key(question_key(q), |ui| {
        let alpha = arriving(ui);
        ui.column()
            .w_fill()
            .max_w(look.column)
            .p(12)
            .gap(if form { 8 } else { 10 })
            .rounded(look.radius(14.))
            .border(1, look.color(if alpha < 1. { LINE } else { WAIT }))
            .bg(look.color(PAPER))
            .opacity(alpha)
            .children_with_response(|ui| {
                if form {
                    enquiries(ui, s, q, look)
                } else {
                    approval(ui, s, q, look)
                }
            })
    });
    card.rect().h
}

fn approval(ui: &mut Ui<'_>, s: &State, q: &Question, look: &Look) {
    let waiting = s
        .stage
        .questions
        .iter()
        .filter(|other| other.seat.thread == q.seat.thread)
        .count();
    let small = |ui: &mut Ui<'_>, text: &str| {
        caption(ui, look, text, 12., Face::Regular, FAINT);
    };
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        face(ui, s, look, q.seat.agent, 18.);
        caption(ui, look, &q.ask.tool, 13., Face::Medium, INK);
        if q.changed_ns.is_some() {
            caption(ui, look, "Changed", 12., Face::Medium, WAIT);
        }
        ui.row()
            .w(Sizing::FILL)
            .children(|ui| small(ui, &q.ask.child));
        if waiting > 1 {
            small(ui, &format!("1/{waiting}"))
        }
    });
    let block = ui
        .scroll()
        .w_fill()
        .max_h(180)
        .rounded(look.radius(8.))
        .bg(look.color(MIST))
        .px(10)
        .py(8);
    // A preview that arrives later must not move the buttons below the pointer.
    let block = if q.ask.patch.is_some() {
        block.h(180)
    } else {
        block
    };
    block.children(|ui| {
        ui.key(q.changed_ns, |ui| {
            ink(ui, look, &q.ask.detail, 12.5, Face::Mono, INK, false).selectable();
        })
    });
    if !q.ask.scope.is_empty() {
        let (scope, confirmation) = (&q.ask.scope, &q.ask.confirmation);
        let text = if q.confirming && !confirmation.is_empty() {
            confirmation.clone()
        } else if confirmation == scope {
            scope.clone()
        } else {
            format!("Always: {scope}")
        };
        let tone = if q.confirming { INK } else { FAINT };
        ui.scroll().w_fill().max_h(54).children(|ui| {
            ink(ui, look, &text, 12., Face::Regular, tone, false);
        })
    }
    let answer = |answer| Msg::Answer {
        seat: q.seat,
        id: q.ask.id.clone(),
        answer,
    };
    let confirm = |on| Msg::ConfirmAlways(q.seat, q.ask.id.clone(), on);
    let row = ui.row().w_fill().gap(8).items_center().justify_end();
    row.children(|ui| {
        if q.confirming {
            if q.ask.confirmation.is_empty() {
                let text = "The agent did not say how long this lasts";
                caption(ui, look, text, 12., Face::Regular, INK).w_fill();
            }
            let r = answer_button(ui, look, "", "Always allow", false);
            on(s, r, || answer(Answer::Always));
            let r = answer_button(ui, look, "", "Back", false);
            on(s, r, || confirm(false));
            return;
        }
        let r = answer_button(ui, look, "xmark", "Deny", false);
        on(s, r, || answer(Answer::Deny));
        if !q.ask.rules.is_empty() {
            let r = answer_button(ui, look, "", "Always allow", false);
            on(s, r, || confirm(true))
        }
        let r = answer_button(ui, look, "checkmark", "Allow", true);
        on(s, r, || answer(Answer::Allow))
    })
}

/// Shows the symbol `mark`, or the label when there is none.
fn answer_button(
    ui: &mut Ui<'_>,
    look: &Look,
    mark: &str,
    label: &str,
    main: bool,
) -> cpui::Response {
    let (rest, over, down, tone) = if main {
        (INK, INK_HOVER, SOFT, PAPER)
    } else {
        (HOVER, LINE, MIST, INK)
    };
    let r = ui
        .row()
        .h(28)
        .px(12)
        .items_center()
        .rounded(look.radius(7.))
        .bg(look.color(rest))
        .hover(|s| s.bg(look.color(over)))
        .active(|s| s.bg(look.color(down)))
        .children(|ui| {
            if mark.is_empty() {
                caption(ui, look, label, 12., Face::Medium, tone);
            } else {
                symbol(ui, look, mark, 15., tone)
            }
            action(ui, label, false, 28.)
        });
    if !mark.is_empty() {
        hint_label(ui, look, &r, label, "");
    }
    r
}

fn enquiries(ui: &mut Ui<'_>, s: &State, q: &Question, look: &Look) {
    let room = (ui.window_size().1 - 420.).clamp(64., 216.);
    ui.scroll().w_fill().max_h(room).gap(14).children(|ui| {
        if q.ask.form {
            ink(ui, look, &q.ask.detail, 13., Face::Medium, INK, false);
        }
        for i in 0..q.ask.questions.len() {
            ui.key(i, |ui| {
                ui.column()
                    .w_fill()
                    .gap(4)
                    .children(|ui| enquiry(ui, s, q, i, look))
            })
        }
    });
    ui.row().w_fill().gap(6).items_center().children(|ui| {
        face(ui, s, look, q.seat.agent, 18.);
        ui.spacer();
        let send = |action| Msg::Activity(ActivityMsg::Send(q.seat, q.ask.id.clone(), action));
        if q.ask.form {
            let r = answer_button(ui, look, "", "Decline", false);
            on(s, r, || send(FormAction::Decline));
            let r = answer_button(ui, look, "", "Cancel", false);
            on(s, r, || send(FormAction::Cancel))
        }
        let ready = q.ask.questions.iter().all(|item| item.ready());
        let r = answer_button(ui, look, "", "Send", ready);
        on(s, r, || send(FormAction::Accept))
    })
}

fn enquiry(ui: &mut Ui<'_>, s: &State, q: &Question, i: usize, look: &Look) {
    let item = &q.ask.questions[i];
    ink(ui, look, &item.text, 13., Face::Medium, INK, false);
    for (k, option) in item.options.iter().enumerate() {
        let chosen = item.selected.contains(&k);
        let mark = match (item.multiple, chosen) {
            (true, true) => "checkmark.square.fill",
            (true, false) => "square",
            (false, true) => "checkmark.circle.fill",
            (false, false) => "circle",
        };
        let verb = if item.multiple { "Toggle" } else { "Choose" };
        let height = if option.description.is_empty() {
            28.
        } else {
            46.
        };
        let r = ui.key(k, |ui| {
            let row = menu_item(ui, look, chosen, 6.).w_fill().gap(6).py(4);
            row.children(|ui| {
                let label = format!("{verb} {} {}", option.label, option.description);
                let r = action(ui, label.trim_end(), chosen, height);
                ui.row().size(20, 20).center().children(|ui| {
                    symbol(ui, look, mark, 15., if chosen { ACCENT } else { FAINT })
                });
                ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                    ink(ui, look, &option.label, 13., Face::Regular, INK, false);
                    if !option.description.is_empty() {
                        ink(
                            ui,
                            look,
                            &option.description,
                            12.,
                            Face::Regular,
                            SOFT,
                            false,
                        );
                    }
                });
                r
            })
        });
        on(s, r, || {
            Msg::Activity(ActivityMsg::Choose(q.seat, q.ask.id.clone(), i, k))
        })
    }
    if !item.custom {
        return;
    }
    let hint = match item.kind.as_str() {
        "integer" => "Whole number",
        "number" => "Number",
        _ => "Your answer",
    };
    let line = ui.row().w_fill().h(30).px(4).items_center();
    line.rounded(look.radius(7.))
        .bg(look.color(MIST))
        .children(|ui| {
            field(ui, look, hint, &item.own, |text| {
                s.send(Msg::Activity(ActivityMsg::Write(
                    q.seat,
                    q.ask.id.clone(),
                    i,
                    text,
                )))
            })
        });
}
