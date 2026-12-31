use super::{
    theme::{Face, caption, ink},
    usage::{METER_W, right_aligned},
    widgets::*,
};
use crate::*;
use cpui::{Key, Ui};
use nimbeam_core::{
    Cue, CueChoice, DAY_MS, HOUR_MS, PlanStatus, PlanStep, Repetition, Skipped, Trigger, cue_day,
    cue_time, headline,
};
use nimbeam_locale::t;

/// Draws the cue clock button in the composer bar and the cue schedule popup.
pub fn cue_button(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let ready = s.ready() && s.git.first.is_none();
    let at = if ready {
        let r = toggle(ui, look, "clock", t!("Cue"), s.cue.open, SOFT);
        on(s, r, || Msg::Cue(CueMsg::Open));
        r.rect()
    } else {
        let r = ui
            .row()
            .disabled(true)
            .children(|ui| toggle(ui, look, "clock", t!("Cue"), false, OFF));
        r.rect()
    };
    if s.cue.open {
        let at = right_aligned(at, METER_W);
        menu_at(ui, s, look, at, METER_W, |ui| cue_popup(ui, s, look));
    }
}

fn cue_option(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    label: &str,
    choice: CueChoice,
    detail: &str,
) {
    let click_label = if detail.is_empty() {
        label.to_owned()
    } else {
        format!("{label} {detail}")
    };
    let r = menu_row(ui, look, false).children(|ui| {
        let icon = match choice {
            CueChoice::After(_) => "arrow.turn.down.right",
            CueChoice::Reset(_) => "arrow.clockwise",
            _ => "clock",
        };
        menu_mark(ui, look, icon, SOFT);
        menu_text(ui, look, label, INK, Face::Regular);
        if !detail.is_empty() {
            caption(ui, look, detail, 12., Face::Regular, SOFT);
        }
        action(ui, &click_label, false, MENU_H)
    });
    on(s, r, || Msg::Cue(CueMsg::Choose(choice)));
}

fn custom_time(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let at = cue_time(&s.cue.field, s.cue.local);
    let tone = if s.cue.field.is_empty() {
        FAINT
    } else if at.is_some() {
        INK
    } else {
        FAULT
    };
    ui.row()
        .w_fill()
        .h(34)
        .px(8)
        .gap(8)
        .items_center()
        .children(|ui| {
            menu_mark(ui, look, "pencil", SOFT);
            let mut own = s.cue.field.clone();
            let f = look.font(13., Face::Regular, false);
            let theme = cpui::Theme {
                foreground: look.color(tone),
                font_size: f.size,
                control_height: 26.,
                ..ui.theme()
            };
            let r = ui
                .row()
                .w(74)
                .h(26)
                .px(8)
                .items_center()
                .rounded(look.radius(6.))
                .border(1, look.color(LINE))
                .focus_within(|s| s.ring(1, look.color(ACCENT)))
                .bg(look.color(MIST))
                .children(|ui| {
                    ui.with_theme(theme, |ui| {
                        ui.text_input(&mut own)
                            .unframed()
                            .placeholder("14:30")
                            .aria_label(t!("Cue time"))
                            .w_fill()
                            .response()
                    })
                });
            claim(ui, s, &r, Focus::Menu("time"));
            if own != s.cue.field {
                s.send(Msg::Cue(CueMsg::Edit(own)));
            }
            if r.focused() {
                if at.is_some() && (r.submitted() || pressed(ui, s, "field_confirm")) {
                    s.send(Msg::Cue(CueMsg::Choose(CueChoice::Custom)));
                } else if ui.take_key(Key::Escape) {
                    s.send(Msg::Dismiss);
                }
            }
            if let Some(ms) = at {
                let when = cue_label(cue_day(ms, s.cue.repeat), s.cue.local);
                let shown = if when == s.cue.field.trim() {
                    ""
                } else {
                    &when
                };
                caption(ui, look, shown, 12., Face::Regular, SOFT).w_fill();
                let r = icon_button(ui, look, "checkmark", &t!("Cue at {when}", when));
                on(s, r, || Msg::Cue(CueMsg::Choose(CueChoice::Custom)));
            }
        });
}

fn cue_repeat(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    label: &str,
    repeat: Repetition,
    selected: Repetition,
) {
    let on_repeat = repeat == selected;
    let r = super::menus::segment(ui, look, label, label, on_repeat);
    on(s, r, || Msg::Cue(CueMsg::Repeat(repeat)));
}

fn cue_popup(ui: &mut Ui<'_>, s: &State, look: &Look) {
    cue_option(ui, s, look, t!("In 1 hour"), CueChoice::Hour, "");
    if s.cue.local % DAY_MS < 21 * HOUR_MS {
        cue_option(ui, s, look, t!("Tonight at 21:00"), CueChoice::Tonight, "");
    }
    cue_option(ui, s, look, t!("Tomorrow at 9:00"), CueChoice::Tomorrow, "");
    if let Some(at) = s.cue.reset {
        let detail = s.cue.labels.get(&at).map(String::as_str).unwrap_or("");
        cue_option(
            ui,
            s,
            look,
            t!("When the limit resets"),
            CueChoice::Reset(at),
            detail,
        );
    }
    let mut first = true;
    for t in &s.stage.threads {
        if !s.stage.busy(t.id) || s.current == Some(t.id) {
            continue;
        }
        if first {
            menu_rule(ui, look);
            ui.row().w_fill().h(26).px(8).items_center().children(|ui| {
                caption(ui, look, t!("When a thread ends"), 12., Face::Medium, FAINT)
                    .aria_role(cpui::accesskit::Role::Heading);
            });
            first = false;
        }
        ui.key(t.id, |ui| {
            cue_option(ui, s, look, &t.title, CueChoice::After(t.id), "")
        });
    }
    menu_rule(ui, look);
    custom_time(ui, s, look);
    ui.row()
        .w_fill()
        .h(34)
        .gap(2)
        .items_center()
        .children(|ui| {
            cue_repeat(ui, s, look, t!("Once"), Repetition::Once, s.cue.repeat);
            cue_repeat(ui, s, look, t!("Daily"), Repetition::Daily, s.cue.repeat);
            cue_repeat(
                ui,
                s,
                look,
                t!("Weekdays"),
                Repetition::Weekdays,
                s.cue.repeat,
            );
        });
    if s.cue.repeat != Repetition::Once {
        menu_row(ui, look, false).children(|ui| {
            let label = t!("Skip if busy or unchanged");
            menu_text(ui, look, label, INK, Face::Regular);
            if on_off(ui, look, label, s.cue.skip).changed() {
                s.send(Msg::Cue(CueMsg::Skip))
            }
        });
    }
}

/// When a cue starts, and how to show it. `time` is the text for a time that is set.
fn cue_when(s: &State, thread: u64, c: &Cue, time: String) -> (String, Tone) {
    let mut when = match c.trigger {
        Trigger::After(id) => s.stage.find(id).map_or_else(
            || t!("Waiting").into(),
            |i| t!("After {title}", title = s.stage.threads[i].title),
        ),
        Trigger::Waiting => {
            if c.title.is_empty() {
                t!("Waiting").into()
            } else {
                format!("{} · {}", t!("Waiting"), c.title)
            }
        }
        Trigger::Missed(_) => t!("Missed").into(),
        _ => time,
    };
    if c.repeat == Repetition::Daily {
        when = format!("{when} · {}", t!("Daily"));
    }
    if c.repeat == Repetition::Weekdays {
        when = format!("{when} · {}", t!("Weekdays"));
    }
    if let Some(last) = c.skip.as_ref().and_then(|skip| skip.last) {
        let why = match last {
            Skipped::Busy => t!("Skipped, busy"),
            Skipped::Unchanged => t!("Skipped, unchanged"),
        };
        when = format!("{when} · {why}")
    }
    let tone = if matches!(c.trigger, Trigger::Waiting | Trigger::Missed(_))
        && !s.project.preparing(thread)
    {
        FAULT
    } else {
        SOFT
    };
    (when, tone)
}

/// Every cue of every thread, and a way to add one.
pub fn routine_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let now = cue_local(s.now_ms);
    let cues = s.stage.threads.iter();
    for (t, c) in cues.flat_map(|t| t.cues.iter().map(move |c| (t, c))) {
        let time = match c.trigger {
            Trigger::Instant(ms) => cue_label(cue_local(ms), now),
            Trigger::Local(ms) => cue_label(ms, now),
            _ => String::new(),
        };
        let (when, tone) = cue_when(s, t.id, c, time);
        let text = headline(&c.prompt.request(), 100);
        ui.key((t.id, c.id), |ui| {
            let row = menu_row(ui, look, false).h(48);
            row.children(|ui| {
                let r = action(
                    ui,
                    &t!("Open {title}, {text}, {when}", title = t.title, text, when),
                    false,
                    48.,
                );
                on(s, r, || Msg::Open(t.id));
                super::menus::mark_slot(ui, |ui| {
                    face(ui, s, look, c.setup.conductor, 18.);
                });
                ui.column().w_fill().children(|ui| {
                    caption(ui, look, &text, 13., Face::Regular, INK).w_fill();
                    caption(ui, look, &t.title, 12., Face::Regular, FAINT).w_fill();
                });
                ui.row().max_w(280).children(|ui| {
                    caption(ui, look, &when, 12., Face::Medium, tone);
                });
                let r = reveal_actions(ui, r.hovered() || r.focused())
                    .children(|ui| icon_button(ui, look, "xmark", t!("Remove routine")));
                on(s, r, || {
                    let msg = CueMsg::Item {
                        thread: t.id,
                        id: c.id,
                        action: CueAction::Remove,
                    };
                    s.removal(t!("Remove this routine?").into(), Msg::Cue(msg))
                })
            })
        })
    }
    let r = add_item(ui, look, t!("New routine"));
    on(s, r, || Msg::New);
    ui.row().w_fill().px(8).children(|ui| {
        let text = t!("Write a prompt, then choose a time with the clock beside the send button.");
        ink(ui, look, text, 12., Face::Regular, FAINT, false).w_fill();
    });
}

/// Draws a single scheduled cue row above the composer.
pub fn cue_line(ui: &mut Ui<'_>, s: &State, look: &Look, thread: u64, c: &Cue) {
    let text = headline(&c.prompt.request(), 100);
    let time = s.cue.labels.get(&c.id).cloned().unwrap_or_default();
    let (when, tone) = cue_when(s, thread, c, time);
    let alpha = arriving(ui);
    ui.key(c.id, |ui| {
        ui.row()
            .w_fill()
            .h(QUEUE_H)
            .items_center()
            .opacity(alpha)
            .children(|ui| {
                let editing = s.composer.editing_cue == Some((thread, c.id));
                let take = menu_item(ui, look, editing, 8.)
                    .w_fill()
                    .h_fill()
                    .gap(6)
                    .children(|ui| {
                        symbol(ui, look, "clock", 11., FAINT);
                        caption(ui, look, &text, 12., Face::Regular, SOFT).w_fill();
                        ui.row().max_w(280).children(|ui| {
                            caption(ui, look, &when, 12., Face::Medium, tone);
                        });
                        action(
                            ui,
                            &t!("Edit cue, {text}, {when}", text, when),
                            editing,
                            QUEUE_H,
                        )
                    });
                on(s, take, || {
                    Msg::Cue(CueMsg::Item {
                        thread,
                        id: c.id,
                        action: CueAction::Take,
                    })
                });
                reveal_actions(ui, take.hovered() || take.focused()).children(|ui| {
                    let send = icon_button(ui, look, "arrow.up", t!("Send now"));
                    on(s, send, || {
                        Msg::Cue(CueMsg::Item {
                            thread,
                            id: c.id,
                            action: CueAction::Send,
                        })
                    });
                    let remove = icon_button(ui, look, "xmark", t!("Remove cue"));
                    on(s, remove, || {
                        let msg = CueMsg::Item {
                            thread,
                            id: c.id,
                            action: CueAction::Remove,
                        };
                        s.removal(t!("Remove this cue?").into(), Msg::Cue(msg))
                    });
                });
            });
    });
}

/// Draws the quiet-time indicator while an agent is silent during a turn.
pub fn quiet_time(ui: &mut Ui<'_>, look: &Look, seconds: u64) {
    let alpha = arriving(ui);
    ui.row().px(6).items_center().opacity(alpha).children(|ui| {
        digits(
            ui,
            look,
            &t!("quiet for {seconds} s", seconds),
            12.,
            Face::Regular,
            SOFT,
        );
    });
}

/// Draws the retry or compaction status control and the retry error popup.
pub fn retry_button(ui: &mut Ui<'_>, s: &State, look: &Look, id: u64) -> bool {
    let Some(w) = s.stage.waits.get(&id) else {
        return false;
    };
    if w.retry_ms > 0 {
        let label = if w.retry_ms == s.meters.retry_ms && !s.meters.retry_time.is_empty() {
            t!("Retry at {time}", time = s.meters.retry_time)
        } else {
            t!("Retrying").into()
        };
        let detail = !w.error.is_empty();
        let open = s.meters.open == Some(Meter::Retry);
        let alpha = arriving(ui);
        if detail {
            let r = menu_item(ui, look, open, 6.)
                .h(26)
                .opacity(alpha)
                .children(|ui| {
                    digits(ui, look, &label, 12., Face::Regular, SOFT);
                    action(ui, t!("Show retry error"), open, 26.)
                });
            on(s, r, || Msg::Meter(MeterMsg::Open(Meter::Retry)));
            if open && status_available(s, Meter::Retry) {
                menu_at(ui, s, look, r.rect(), METER_W, |ui| {
                    ui.column().w_fill().p(8).children(|ui| {
                        ink(ui, look, &w.error, 13., Face::Regular, INK, false).w_fill();
                    });
                });
            }
        } else {
            ui.row()
                .h(26)
                .px(6)
                .items_center()
                .opacity(alpha)
                .children(|ui| {
                    digits(ui, look, &label, 12., Face::Regular, SOFT);
                });
        }
        return true;
    }
    if w.compacting.is_none() {
        return false;
    }
    let alpha = arriving(ui);
    ui.row()
        .h(26)
        .px(6)
        .items_center()
        .opacity(alpha)
        .children(|ui| {
            caption(ui, look, t!("Compacting context"), 12., Face::Regular, SOFT);
        });
    true
}

/// Draws the plan progress button and the popup listing every plan step.
pub fn plan_button(ui: &mut Ui<'_>, s: &State, look: &Look, plan: &[PlanStep]) {
    let done = plan
        .iter()
        .filter(|step| step.status == PlanStatus::Completed)
        .count();
    let open = s.meters.open == Some(Meter::Plan);
    let label = t!(
        "Agent plan, {done} of {total} complete",
        done,
        total = plan.len()
    );
    let count = format!("{done}/{}", plan.len());
    let alpha = arriving(ui);
    let r = menu_item(ui, look, open, 6.)
        .h(26)
        .gap(5)
        .opacity(alpha)
        .children(|ui| {
            symbol(ui, look, "checklist", 13., SOFT);
            digits(ui, look, &count, 12., Face::Medium, SOFT);
            action(ui, &label, open, 26.)
        });
    on(s, r, || Msg::Meter(MeterMsg::Open(Meter::Plan)));
    if open && status_available(s, Meter::Plan) {
        let at = right_aligned(r.rect(), METER_W);
        menu_at(ui, s, look, at, METER_W, |ui| {
            for (k, step) in plan.iter().enumerate() {
                let (mark, tone, state) = match step.status {
                    PlanStatus::Completed => ("checkmark.square.fill", SOFT, t!("Done")),
                    PlanStatus::InProgress => ("ellipsis", ACCENT, t!("In progress")),
                    PlanStatus::Pending => ("square", SOFT, t!("Open" @ "state")),
                };
                let text_tone = if step.status == PlanStatus::Completed {
                    SOFT
                } else {
                    INK
                };
                ui.key(k, |ui| {
                    ui.row()
                        .w_fill()
                        .px(6)
                        .py(5)
                        .gap(6)
                        .items_start()
                        .children(|ui| {
                            menu_mark(ui, look, mark, tone);
                            ink(ui, look, &step.text, 13., Face::Regular, text_tone, false)
                                .aria_label(format!("{}, {state}", step.text))
                                .w_fill();
                        });
                });
            }
        });
    }
}
