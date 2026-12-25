pub use super::cue::{cue_button, cue_line, plan_button, quiet_time, retry_button};
use super::{
    theme::{Face, caption},
    usage_context::{context_mark, context_popup},
    widgets::*,
};
use crate::*;
use cpui::{Container, LineCap, Path, Rect, StrokeStyle, Ui};
use nimbeam_core::{Agent, Billing, Context, Member, Reading};
use std::f32::consts::{FRAC_PI_2, TAU};

pub(super) const METER_W: f32 = 320.;

pub(super) fn warning(level: f32, usual: Tone) -> Tone {
    if level > 0.9 {
        FAULT
    } else if level > 0.75 {
        WAIT
    } else {
        usual
    }
}

pub(super) fn tokens(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    if n >= 999_500 {
        let t = n.saturating_add(50_000) / 100_000;
        return if t.is_multiple_of(10) {
            format!("{}M", t / 10)
        } else {
            format!("{}.{}M", t / 10, t % 10)
        };
    }
    let tenths = (n % 1000) / 100;
    if tenths == 0 || n >= 10_000 {
        format!("{}k", n.saturating_add(500) / 1000)
    } else {
        format!("{}.{tenths}k", n / 1000)
    }
}

fn usd(micros: u64) -> String {
    if micros > 0 && micros < 10_000 {
        return "<$0.01".into();
    }
    let c = micros.saturating_add(5000) / 10_000;
    format!("${}.{}{}", c / 100, (c / 10) % 10, c % 10)
}

pub(super) fn fullness(c: &Context) -> f32 {
    if c.size > 0 {
        (c.used as f32 / c.size as f32).min(1.)
    } else {
        0.
    }
}

pub(super) fn percent(level: f32) -> String {
    if level > 0. && level < 0.01 {
        "<1%".into()
    } else if level >= 1. {
        "100%".into()
    } else {
        format!("{}%", ((level * 100.).round() as u64).min(99))
    }
}

pub(super) fn meter_row<'u, 'a>(ui: &'u mut Ui<'a>, height: f32) -> Container<'u, 'a> {
    ui.row().w_fill().h(height).px(8).gap(8).items_center()
}

pub(super) fn right_aligned(at: Rect, width: f32) -> Rect {
    Rect::new(at.x + at.w - width, at.y, width, at.h)
}

pub(super) fn meter_note(ui: &mut Ui<'_>, look: &Look, text: &str) {
    meter_row(ui, MENU_H).children(|ui| {
        caption(ui, look, text, 13., Face::Regular, SOFT).w_fill();
    });
}

pub(super) fn meter_action(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    mark: &str,
    label: &str,
    msg: MeterMsg,
    strong: bool,
) {
    let face = if strong {
        Face::Semibold
    } else {
        Face::Regular
    };
    let r = menu_row(ui, look, false).children(|ui| {
        menu_mark(ui, look, mark, if strong { INK } else { SOFT });
        menu_text(ui, look, label, INK, face);
        action(ui, label, false, MENU_H)
    });
    on(s, r, || Msg::Meter(msg));
}

/// Draws the context gauge and usage ring buttons in the composer bar with their popups.
pub fn meters(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let m = s.setup.lead();
    if !s.stage.available.contains(&m) {
        return;
    }
    let c = s.window_usage();
    let a = s.stage.usage.allowance(m);
    if s.stage.commands.offers_compact(m.agent, &s.setup.folder)
        || m.agent == Agent::DeepSeek
        || c.tokens.is_some()
        || c.size > 0
        || s.stage.usage.windows.contains(&m.key())
    {
        let level = fullness(&c);
        let label = if c.size == 0 {
            "Context".into()
        } else {
            format!("Context, {} full", percent(level))
        };
        let open = s.meters.open == Some(Meter::Context);
        let r = square(ui, look, &label, open, |ui| context_mark(ui, look, level));
        on(s, r, || Msg::Meter(MeterMsg::Open(Meter::Context)));
        if open {
            let at = right_aligned(r.rect(), METER_W);
            menu_at(ui, s, look, at, METER_W, |ui| context_popup(ui, s, look));
        }
    }
    if !m.can_read()
        && m.agent != Agent::WorkBuddy
        && c.tokens.is_none()
        && !s.stage.usage.windows.contains(&m.key())
    {
        return;
    }
    let share = usage_share(s, &a.data, &c);
    let paid = a.data.billing == Billing::Metered
        || !m.can_read() && s.stage.usage.totals(m, s.current).is_some();
    let label = usage_label(s, m, &a.data, &c, share, paid);
    let open = s.meters.open == Some(Meter::Usage);
    let r = square(ui, look, &label, open, |ui| {
        usage_mark(ui, look, m.agent, &a.data, share, paid)
    });
    on(s, r, || Msg::Meter(MeterMsg::Open(Meter::Usage)));
    if open {
        let at = right_aligned(r.rect(), METER_W);
        menu_at(ui, s, look, at, METER_W, |ui| usage_popup(ui, s, look));
    }
}

fn usage_label(
    s: &State,
    m: Member,
    data: &Reading,
    c: &Context,
    share: Option<u64>,
    paid: bool,
) -> String {
    if !data.balance.amounts.is_empty() {
        format!("Usage, {}", data.balance.amounts.join(", "))
    } else if let Some(n) = share {
        format!("Usage, {}% left", 100u64.saturating_sub(n))
    } else if paid && let Some((here, _, _)) = s.stage.usage.totals(m, s.current) {
        format!("Usage, {}", usd(here))
    } else if let Some(n) = c.tokens {
        format!("Usage, {} tokens", tokens(n))
    } else {
        "Usage".into()
    }
}

fn usage_mark(
    ui: &mut Ui<'_>,
    look: &Look,
    agent: Agent,
    data: &Reading,
    share: Option<u64>,
    paid: bool,
) {
    if agent == Agent::DeepSeek {
        if data.balance.currency.is_empty() {
            caption(ui, look, "¤", 16., Face::Medium, SOFT);
        } else {
            let mark = if data.balance.currency == "CNY" {
                "yensign"
            } else {
                "dollarsign"
            };
            let tone = if data.balance.available { SOFT } else { WAIT };
            symbol(ui, look, mark, 15., tone);
        }
        return;
    }
    if paid && share.is_none() {
        symbol(ui, look, "dollarsign", 15., SOFT);
        return;
    }
    let used = share.unwrap_or(100).min(100);
    let left = (100 - used) as f32 / 100.;
    let track = look.color(OFF);
    let colour = look.color(warning(used as f32 / 100., ACCENT));
    ui.canvas(16, 16).pointer_events_none().paint(|p| {
        let (center, radius) = ((8., 8.), 6.5);
        p.circle(center, radius, 2., track);
        if left >= 0.999 {
            p.circle(center, radius, 2., colour);
        } else if left > 0. {
            let path = arc_path(center, radius, -FRAC_PI_2, left * TAU);
            p.stroke_path(&path, StrokeStyle::new(2.).cap(LineCap::Round), colour);
        }
    });
}

fn arc_path(center: (f32, f32), radius: f32, start: f32, sweep: f32) -> Path {
    let mut path = Path::new();
    let segments = ((sweep.abs() / FRAC_PI_2).ceil() as usize).clamp(1, 4);
    let step = sweep / segments as f32;
    let k = (4. / 3.) * (step / 4.).tan();
    let mut angle = start;
    let (mut sy, mut sx) = angle.sin_cos();
    path.move_to(center.0 + radius * sx, center.1 + radius * sy);
    for _ in 0..segments {
        let next = angle + step;
        let (ny, nx) = next.sin_cos();
        let p1 = (
            center.0 + radius * (sx - k * sy),
            center.1 + radius * (sy + k * sx),
        );
        let p2 = (
            center.0 + radius * (nx + k * ny),
            center.1 + radius * (ny - k * nx),
        );
        path.cubic_to(
            p1.0,
            p1.1,
            p2.0,
            p2.1,
            center.0 + radius * nx,
            center.1 + radius * ny,
        );
        (angle, sx, sy) = (next, nx, ny);
    }
    path
}

fn age(now: u64, at: u64) -> String {
    let m = now.saturating_sub(at) / 60_000;
    if at == 0 {
        String::new()
    } else if m == 0 {
        "Just now".into()
    } else if m < 60 {
        format!("{m}m ago")
    } else if m < 1440 {
        format!("{}h ago", m / 60)
    } else {
        format!("{}d ago", m / 1440)
    }
}

fn usage_value(ui: &mut Ui<'_>, look: &Look, label: &str, value: &str) {
    meter_row(ui, 26.).children(|ui| {
        caption(ui, look, label, 13., Face::Regular, INK);
        ui.spacer();
        digits(ui, look, value, 13., Face::Medium, INK);
    });
}

fn usage_popup(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let m = s.setup.lead();
    let a = s.stage.usage.allowance(m);
    let reading = s.stage.usage.waiting.contains(&m) || s.stage.usage.reading.contains(&m);
    let mut note = if reading {
        "Refreshing…".into()
    } else if a.failed {
        "Refresh failed".into()
    } else {
        age(s.now_ms, a.at)
    };
    if !a.data.limits.is_empty() {
        usage_limits(ui, s, look, &a.data);
    }
    if matches!(m.agent, Agent::DeepSeek | Agent::WorkBuddy) {
        let c = s.window_usage();
        if a.data.balance.missing {
            let r = menu_row(ui, look, false).children(|ui| {
                menu_mark(ui, look, "key", SOFT);
                menu_text(ui, look, "Add API key", INK, Face::Regular);
                action(ui, "Add API key", false, MENU_H)
            });
            on(s, r, || Msg::Keys(KeyMsg::Open));
        }
        if !a.data.balance.amounts.is_empty() {
            usage_value(ui, look, "Balance", &a.data.balance.amounts.join(", "));
        }
        if let Some(n) = c.tokens {
            let label = if m.agent == Agent::WorkBuddy {
                "Context tokens"
            } else {
                "Tokens"
            };
            usage_value(ui, look, label, &tokens(n));
        }
        if m.agent == Agent::WorkBuddy {
            if !c.credits.is_empty() {
                usage_value(ui, look, "Credits used", &c.credits);
            }
            if let Some((here, _, _)) = s.stage.usage.totals(m, s.current) {
                usage_value(ui, look, "This conversation", &usd(here));
            }
            meter_action(
                ui,
                s,
                look,
                "arrow.up.right",
                "Credits",
                MeterMsg::Credits,
                false,
            );
        }
    } else if (a.data.billing == Billing::Metered || !m.can_read())
        && let Some((here, today, month)) = s.stage.usage.totals(m, s.current)
    {
        for (label, value) in [
            ("This conversation", here),
            ("Today", today),
            ("This month", month),
        ] {
            usage_value(ui, look, label, &usd(value));
        }
    } else if (a.data.limits.is_empty() || a.data.billing == Billing::Metered)
        && let Some(n) = s.window_usage().tokens
    {
        note = if note.is_empty() {
            format!("{} tokens", tokens(n))
        } else {
            format!("{} tokens · {note}", tokens(n))
        };
    } else if a.data.limits.is_empty() && !a.failed && !reading {
        note = "No usage data yet".into();
    }
    if !m.can_read() && a.at == 0 && note.is_empty() {
        return;
    }
    if a.data.balance.missing && !reading {
        note.clear();
    }
    if !a.data.limits.is_empty() {
        menu_rule(ui, look);
    }
    ui.row()
        .w_fill()
        .h(MENU_H)
        .pl(8)
        .items_center()
        .children(|ui| {
            caption(ui, look, &note, 12., Face::Regular, SOFT).w_fill();
            if m.can_read() {
                let r = icon_button(ui, look, "arrow.clockwise", "Refresh usage");
                on(s, r, || Msg::Meter(MeterMsg::Refresh));
            }
        });
}

fn usage_limits(ui: &mut Ui<'_>, s: &State, look: &Look, data: &Reading) {
    let mut group = "";
    for (i, l) in data.limits.iter().enumerate() {
        if l.group != group {
            group = &l.group;
            if !group.is_empty() {
                meter_row(ui, 26.).children(|ui| {
                    caption(ui, look, group, 12., Face::Medium, SOFT);
                });
            }
        }
        ui.key(i, |ui| {
            meter_row(ui, MENU_H).children(|ui| {
                caption(ui, look, &l.name, 13., Face::Regular, INK).w_fill();
                let left = 100u64.saturating_sub(l.used);
                let tone = warning(l.used as f32 / 100., ACCENT);
                ui.row()
                    .size(68, 4)
                    .rounded(2)
                    .bg(look.color(LINE))
                    .children(|ui| {
                        if left > 0 {
                            let w = (68. * left as f32 / 100.).round();
                            ui.row()
                                .w(w)
                                .h_fill()
                                .rounded(2)
                                .bg(look.color(tone))
                                .children(|_| {});
                        }
                    });
                digits(ui, look, &format!("{left}% left"), 12., Face::Medium, INK).w(58);
                let reset = s
                    .meters
                    .resets
                    .get(&l.reset)
                    .map(String::as_str)
                    .unwrap_or("");
                ui.row()
                    .w(60)
                    .items_center()
                    .justify_end()
                    .gap(4)
                    .children(|ui| {
                        if !reset.is_empty() {
                            symbol(ui, look, "clock", 11., SOFT);
                            digits(ui, look, reset, 12., Face::Regular, SOFT).w(38);
                        }
                    });
            });
        });
    }
}
