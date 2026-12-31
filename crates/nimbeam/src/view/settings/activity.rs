use crate::view::{common::face, theme::*, usage::*, widgets::*};
use crate::*;
use cpui::{Sizing, Ui};
use nimbeam_core::Agent;
use nimbeam_locale::t;

const BAR_H: f32 = 64.;

/// The turns and tokens in a few words.
fn amount(turns: u64, spent: u64) -> String {
    let turns = if turns == 1 {
        t!("1 turn").into()
    } else {
        t!("{n} turns", n = turns)
    };
    if spent == 0 {
        return turns;
    }
    format!("{turns} · {}", t!("{n} tokens", n = tokens(spent)))
}

/// The turns of the last days as bars, and what each agent did. `first` is whether nothing is above.
pub(super) fn activity(ui: &mut Ui<'_>, s: &State, look: &Look, first: bool) {
    let all = &s.stage.usage.activity;
    let days: Vec<String> = past_days(s.now_ms).rev().collect();
    let mut total = (0, 0);
    let mut by_day = vec![(0, 0); days.len()];
    let mut agents: Vec<(Agent, (u64, u64))> = Vec::new();
    for a in all {
        let Ok(day) = days.binary_search(&a.day) else {
            continue;
        };
        let k = agents.iter().position(|(agent, _)| *agent == a.agent);
        let k = k.unwrap_or_else(|| {
            agents.push((a.agent, (0, 0)));
            agents.len() - 1
        });
        for (turns, spent) in [&mut total, &mut by_day[day], &mut agents[k].1] {
            *turns += a.turns;
            *spent += a.tokens
        }
    }
    if total.0 == 0 {
        if first {
            meter_note(ui, look, t!("No usage data yet"));
        }
        return;
    }
    if !first {
        menu_rule(ui, look);
    }
    meter_row(ui, 34.).children(|ui| {
        caption(ui, look, t!("Last 30 days"), 14., Face::Semibold, INK)
            .w_fill()
            .aria_role(cpui::accesskit::Role::Heading);
        let text = amount(total.0, total.1);
        caption(ui, look, &text, 12., Face::Regular, SOFT);
    });
    let most = by_day.iter().map(|d| d.0).max().unwrap_or(1).max(1);
    let row = ui.row().w_fill().h(BAR_H + 14.).pb(6).px(8).items_end();
    row.children(|ui| {
        for (day, &(turns, spent)) in days.iter().zip(&by_day) {
            let text = format!("{day} · {}", amount(turns, spent));
            let (_, r) = ui
                .column()
                .w(Sizing::FILL)
                .h(BAR_H)
                .px(1)
                .justify_end()
                .children_with_response(|ui| {
                    let height = (BAR_H * turns as f32 / most as f32).max(2.);
                    let tone = if turns > 0 { ACCENT } else { LINE };
                    let (r, tone) = (look.radius(2.), look.color(tone));
                    ui.canvas(Sizing::FILL, height)
                        .aria_role(cpui::accesskit::Role::Image)
                        .aria_label(&text)
                        .pointer_events_none()
                        .paint(move |p| {
                            let (w, h) = p.size();
                            let bar = cpui::Rect::new(0., 0., w, h);
                            p.rounded(bar, [r, r, 0., 0.], tone)
                        });
                });
            hint_label(ui, look, &r, &text, "");
        }
    });
    agents.sort_by_key(|(_, (turns, _))| std::cmp::Reverse(*turns));
    for (agent, (turns, spent)) in agents {
        meter_row(ui, MENU_H).children(|ui| {
            face(ui, s, look, agent, 16.);
            caption(ui, look, agent.label(), 13., Face::Regular, INK).w_fill();
            let text = amount(turns, spent);
            caption(ui, look, &text, 12., Face::Regular, SOFT);
        });
    }
}
