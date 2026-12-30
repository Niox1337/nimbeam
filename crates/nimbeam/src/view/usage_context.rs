use super::{
    theme::{Face, caption},
    usage::{METER_W, fullness, meter_action, meter_note, meter_row, percent, tokens, warning},
    widgets::*,
};
use crate::*;
use cpui::Ui;
use nimbeam_core::{Agent, Category, Context};
use nimbeam_locale::{mark, t, tr};

/// Draws the vertical bottle-shaped context fill mark in the composer bar.
pub(super) fn context_mark(ui: &mut Ui<'_>, look: &Look, level: f32) {
    ui.column()
        .size(12, 16)
        .rounded(look.radius(4.))
        .border(1, look.color(if level > 0. { SOFT } else { OFF }))
        .p(2)
        .justify_end()
        .children(|ui| {
            if level > 0. {
                let h = (12. * level).round().max(1.);
                let bg = look.color(warning(level, SOFT));
                ui.row()
                    .w_fill()
                    .h(h)
                    .rounded(look.radius(2.))
                    .bg(bg)
                    .children(|_| {});
            }
        });
}

fn context_parts(c: &Context) -> Vec<Category> {
    if c.categories.is_empty() {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut other = 0u64;
    let threshold = c.size / 100 + u64::from(!c.size.is_multiple_of(100));
    for part in &c.categories {
        if part.tokens < threshold || part.name == "Other" {
            other = other.saturating_add(part.tokens);
        } else {
            parts.push(part.clone());
        }
    }
    if other > 0 {
        parts.push(Category {
            name: mark!("Other").into(),
            tokens: other,
        });
    }
    parts.sort_by_key(|a| std::cmp::Reverse(a.tokens));
    parts
}

fn part_tone(i: usize, count: usize, highlight: Option<usize>) -> Tone {
    match highlight {
        Some(at) if i == at => INK,
        Some(_) => OFF,
        None => SHADES[i * 7 / (count.saturating_sub(1)).max(1)],
    }
}

fn context_bar(
    ui: &mut Ui<'_>,
    look: &Look,
    c: &Context,
    parts: &[Category],
    highlight: Option<usize>,
) {
    let count = parts.len().max(1);
    let width = METER_W - 24.;
    let total = (count as f32 * 2.)
        .max((width * fullness(c)).round())
        .min(width);
    let sum: f32 = parts.iter().map(|p| p.tokens as f32).sum();
    meter_row(ui, 16.).children(|ui| {
        ui.row()
            .w_fill()
            .h(8)
            .rounded(look.radius(4.))
            .bg(look.color(LINE))
            .overflow_hidden()
            .children(|ui| {
                if c.used == 0 {
                    return;
                }
                ui.row()
                    .w(total)
                    .h_fill()
                    .rounded(look.radius(4.))
                    .overflow_hidden()
                    .children(|ui| {
                        let (mut through, mut x) = (0.0_f32, 0.0_f32);
                        for i in 0..count {
                            if let Some(part) = parts.get(i) {
                                through += part.tokens as f32;
                            }
                            let end = if sum == 0. {
                                total
                            } else {
                                (total * (through / sum)).round()
                            };
                            let max_x = (total - 2. * (count - i - 1) as f32).max(x);
                            let right = end.clamp((x + 2.).min(max_x), max_x);
                            let bg = look.color(part_tone(i, count, highlight));
                            ui.row()
                                .w((right - x).max(0.))
                                .h_fill()
                                .bg(bg)
                                .children(|_| {});
                            x = right;
                        }
                    });
            });
    });
}

/// Draws the context breakdown popup with stacked bar, categories and actions.
pub(super) fn context_popup(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let c = s.window_usage();
    let m = s.setup.lead();
    let level = fullness(&c);
    let missed = s
        .stage
        .usage
        .missed
        .is_some_and(|seat| seat.member() == m && s.current == Some(seat.thread));
    let actions = s.current.is_some_and(|id| !s.stage.busy(id));
    let reading = missed && s.current.is_some_and(|id| s.stage.busy(id));

    if c.size > 0 {
        let parts = context_parts(&c);
        let highlight = ui.local("context_highlight", || None::<usize>);
        let mut hovered = None;
        meter_row(ui, 34.).children(|ui| {
            let word = if level >= 1. {
                t!("Full")
            } else if level > 0.75 {
                t!("Nearly full")
            } else {
                t!("full")
            };
            digits(
                ui,
                look,
                &percent(level),
                19.,
                Face::Semibold,
                warning(level, INK),
            );
            caption(ui, look, word, 13., Face::Medium, warning(level, SOFT));
            let span = t!(
                "{used} of {size} tokens",
                used = tokens(c.used),
                size = tokens(c.size)
            );
            digits(ui, look, &span, 12., Face::Regular, SOFT).w_fill();
        });
        context_bar(ui, look, &c, &parts, highlight);
        for (i, part) in parts.iter().enumerate() {
            let (_, r) = meter_row(ui, 26.).children_with_response(|ui| {
                dot(ui, look, part_tone(i, parts.len(), highlight), 8.);
                menu_text(ui, look, tr(&part.name), INK, Face::Regular);
                digits(ui, look, &tokens(part.tokens), 12., Face::Medium, SOFT);
            });
            if r.hovered() {
                hovered = Some(i);
            }
        }
        if hovered != highlight {
            ui.local_mut(
                "context_highlight",
                || None::<usize>,
                |slot| *slot = hovered,
            );
            ui.request_repaint();
        }
        if missed {
            let msg = if reading {
                t!("Reading context…")
            } else {
                t!("Could not update context")
            };
            meter_note(ui, look, msg);
        }
    } else {
        let pending = m.agent == Agent::Claude
            && s.can_compact()
            && !missed
            && (s.stage.usage.resumed.is_some() || s.stage.usage.reading.contains(&m));
        let n = if c.used > 0 {
            c.used
        } else {
            c.tokens.unwrap_or(0)
        };
        let known = c.used > 0 || c.tokens.is_some();
        let note = if reading || pending {
            t!("Reading context…")
        } else if missed {
            t!("Could not read context")
        } else if known {
            t!("Window size unknown")
        } else {
            t!("No context data yet")
        };
        let text = if known {
            t!("{n} tokens · {note}", n = tokens(n), note)
        } else {
            note.into()
        };
        meter_note(ui, look, &text);
    }
    if actions {
        menu_rule(ui, look);
        if s.can_compact() {
            meter_action(
                ui,
                s,
                look,
                "arrow.down.right.and.arrow.up.left",
                t!("Compact"),
                MeterMsg::Compact,
                level >= 0.6,
            );
        }
        meter_action(
            ui,
            s,
            look,
            "square.and.pencil",
            t!("Continue in a new thread"),
            MeterMsg::Continue,
            false,
        );
    }
}
