use super::{
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Rect, Sizing, Ui};
use nimbeam_core::{Agent, Member, Mode};

pub fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::ReadOnly => "Read only",
        Mode::Ask => "Ask",
        Mode::Auto => "Auto",
        Mode::Bypass => "Bypass",
    }
}
fn mode_name(mode: Mode, agent: Agent) -> &'static str {
    if mode == Mode::ReadOnly && agent.has_plan() {
        "Plan"
    } else {
        mode_label(mode)
    }
}
fn mode_note(mode: Mode, agent: Agent) -> &'static str {
    use Agent::*;
    match (mode, agent) {
        (Mode::ReadOnly, Codex) => "Read-only sandbox, no approval prompts.",
        (Mode::ReadOnly, Claude) => "Blocks Bash, Edit, Write and NotebookEdit.",
        (Mode::ReadOnly, Pi) => "Only read, grep, find and ls. MCP is off.",
        (Mode::ReadOnly, Grok) => "Requests Ask and denies edit and shell requests.",
        (Mode::ReadOnly, a) if a.has_plan() => "Requires Plan. Denies edit and shell requests.",
        (Mode::ReadOnly, _) => "Denies edit and shell requests sent here.",
        (Mode::Ask, Codex) => "Writes in the workspace. You review requests.",
        (Mode::Ask, Claude) => "Accepts edits. Other tools may need approval.",
        (Mode::Ask, Pi) => "Asks before commands, edits and other tools.",
        (Mode::Ask, OpenCode) => "Uses Build when offered. Shows requests.",
        (Mode::Ask, Antigravity | WorkBuddy | Gemini | Qoder | Qwen) => {
            "Requests automatic edits when available."
        }
        (Mode::Ask, _) => "Shows the requests the agent sends.",
        (Mode::Auto, Codex) => "Writes in the workspace with automatic review.",
        (Mode::Auto, Claude) => "Claude reviews tool calls automatically.",
        (Mode::Auto, Copilot) => "Requests assisted approval.",
        (Mode::Auto, Kimi) => "Requests selective approval (yolo).",
        (Mode::Auto, _) => "Requests the agent’s auto mode.",
        (Mode::Bypass, Codex) => "Full access without sandbox or approval.",
        (Mode::Bypass, Claude) => "Asks Claude to skip permission checks.",
        (Mode::Bypass, Pi) => "Runs every tool without asking.",
        (Mode::Bypass, _) => "Approves each request that offers Allow once.",
    }
}
fn mode_symbol(mode: Mode) -> (&'static str, Tone) {
    match mode {
        Mode::ReadOnly => ("eye", SOFT),
        Mode::Ask => ("pencil", SOFT),
        Mode::Auto => ("bolt", SOFT),
        Mode::Bypass => ("exclamationmark.shield", BYPASS),
    }
}

pub fn mode_button(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let agent = s.setup.conductor;
    let mode = current_mode(s, false);
    let (mut icon, mut tone) = mode_symbol(mode);
    let mut name = mode_name(mode, agent);
    if let Some(report) = s.current.and_then(|id| s.stage.reported.get(&id))
        && report.member == s.setup.lead()
    {
        name = &report.name;
        (icon, tone) = report
            .mode
            .map_or(("slider.horizontal.3", tone), mode_symbol)
    }
    let r = square(ui, look, name, s.permissions.open, |ui| {
        symbol(ui, look, icon, 15., tone)
    });
    on(s, r, || Msg::Mode(ModeMsg::Open));
    if !s.permissions.open {
        return;
    }
    menu_at(ui, s, look, r.rect(), 370., |ui| {
        for choice in offered_modes(s, false) {
            let (name, note) = (mode_name(choice, agent), mode_note(choice, agent));
            let (icon, tone) = mode_symbol(choice);
            let chosen = choice == mode;
            let row = menu_item(ui, look, false, 8.).w_fill().h(46).gap(8);
            let r = row.children(|ui| {
                menu_mark(ui, look, icon, tone);
                ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                    caption(ui, look, name, 13., Face::Regular, INK).w_fill();
                    caption(ui, look, note, 12., Face::Regular, SOFT).w_fill();
                });
                menu_check(ui, look, chosen);
                action(ui, &format!("{name}, {note}"), chosen, 46.)
            });
            claim(ui, s, &r, Focus::Mode(choice));
            on(s, r, || Msg::Mode(ModeMsg::Choose(choice)))
        }
    })
}

/// The agents in use, above the button in the composer. A click on one chooses its first account.
pub fn ensemble(ui: &mut Ui<'_>, s: &State, look: &Look, at: Rect) {
    menu_at(ui, s, look, at, 222., |ui| {
        for &m in s.stage.available.iter().filter(|m| m.account == 0) {
            let several = s.settings.several(m.agent);
            let r = ui.key(member_key(m), |ui| choice(ui, s, look, m, several));
            if several && r.hovered() && s.popup != Some(m.agent) {
                s.send(Msg::Accounts(m.agent))
            }
            if several && s.popup == Some(m.agent) {
                accounts(ui, s, look, m.agent, r.rect())
            }
        }
        let r = add_item(ui, look, "Add");
        on(s, r, || Msg::Settings(true))
    })
}
fn accounts(ui: &mut Ui<'_>, s: &State, look: &Look, agent: Agent, at: Rect) {
    let up = at.y > ui.window_size().1 / 2.;
    let edge = if up { at.bottom() + 4. } else { at.y - 4. };
    popup(ui, look, at.right() + 8., edge, 200., up, |ui| {
        for m in s.settings.members(agent) {
            ui.key(member_key(m), |ui| choice(ui, s, look, m, false));
        }
    });
}
fn choice(ui: &mut Ui<'_>, s: &State, look: &Look, m: Member, several: bool) -> cpui::Response {
    let lead = s.setup.lead();
    let chosen = if several {
        lead.agent == m.agent
    } else {
        lead == m
    };
    let open = several && s.popup == Some(m.agent);
    let name = s.settings.label(m);
    let left = remaining(s, if several && chosen { lead } else { m });
    let r = menu_row(ui, look, open).children(|ui| {
        face(ui, s, look, m.agent, 18.);
        menu_text(ui, look, name, INK, Face::Regular);
        if !left.is_empty() {
            caption(ui, look, &left, 12., Face::Regular, FAINT);
        }
        menu_check(ui, look, chosen);
        if several {
            symbol(ui, look, "chevron.right", 10., FAINT)
        }
        let label = if left.is_empty() {
            name.to_owned()
        } else {
            format!("{name}, {left} left")
        };
        action(ui, &label, chosen, MENU_H)
    });
    if several && r.focused() && pressed(ui, s, "menu_expand") {
        s.send(Msg::Accounts(m.agent))
    }
    claim(ui, s, &r, Focus::Member(m));
    on(s, r, || Msg::Conduct(m));
    r
}
/// What is left of the tightest limit of an account, or nothing when it is not known.
fn remaining(s: &State, m: Member) -> String {
    let a = s.stage.usage.allowance(m);
    if a.failed || a.data.limits.is_empty() {
        return String::new();
    }
    let t = s.at().map(|i| &s.stage.threads[i]);
    let mut model = match t {
        Some(t) if m.agent == Agent::Antigravity && t.lead() == m => t.model.clone(),
        _ if s.setup.conductor == m.agent => s.setup.model.clone(),
        _ => s.stage.default_choice(m.agent).model,
    };
    if model.is_empty() {
        model = t.map(|t| t.context(m).model).unwrap_or_default()
    }
    let past = |reset: i64| reset > 0 && reset as u64 <= s.now_ms / 1000;
    let stale = a.data.limits.iter().any(|l| {
        let own = nimbeam_core::Reading {
            limits: vec![l.clone()],
            ..Default::default()
        };
        past(l.reset) && own.tightest(&model).is_some()
    });
    match a.data.tightest(&model) {
        Some(used) if !stale => format!("{}%", 100 - used),
        _ => String::new(),
    }
}

fn model_label(agent: Agent, name: &str) -> &str {
    match name {
        "fable" if agent == Agent::Claude => "Fable",
        "opus" if agent == Agent::Claude => "Opus",
        "sonnet" if agent == Agent::Claude => "Sonnet",
        _ => name,
    }
}
fn effort_label(name: &str) -> &str {
    match name {
        "off" => "Off",
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "X-high",
        "max" => "Max",
        _ => name,
    }
}
pub fn model_button(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if !s.stage.available.contains(&s.setup.lead()) || !has_models(s) {
        if s.models.searching || s.models.wanted.is_some() {
            ui.row().size(28, 26).children(|_| {});
        }
        return;
    }
    let list = model_list(s);
    let chosen = &s.setup.model;
    let (label, tone) = if chosen.is_empty() {
        ("Model and effort", FAINT)
    } else {
        let known = list.names.iter().find(|item| item.id == *chosen);
        let name = known.map_or(chosen.as_str(), |item| model_label(list.agent, &item.name));
        (name, INK)
    };
    let open = s.models.open;
    let r = toggle(ui, look, "slider.horizontal.3", label, open, tone);
    on(s, r, || Msg::Model(ModelMsg::Open));
    if open {
        model_menu(ui, s, look, &list, r.rect())
    }
}
fn model_menu(ui: &mut Ui<'_>, s: &State, look: &Look, list: &nimbeam_core::Models, at: Rect) {
    let levels = list.levels(&s.setup.model);
    let codex = list.agent == Agent::Codex;
    let width = if codex || levels.len() > 5 {
        420.
    } else {
        342.
    };
    let waiting = (s.models.searching || s.models.wanted.is_some()) && list.names.is_empty();
    let room = ((at.y - MENU_TOP - 3. * MENU_H - RULE_H) / MENU_H).clamp(1., 8.) as usize;
    let rows = if waiting {
        room
    } else {
        list.names.len().min(room)
    };
    menu_at(ui, s, look, at, width, |ui| {
        model_row(ui, s, look, "", "Default");
        if rows > 0 {
            ui.scroll().w_fill().h(rows as f32 * MENU_H).children(|ui| {
                for pinned in [true, false] {
                    for item in &list.names {
                        if starred(s, &item.id) == pinned {
                            model_row(ui, s, look, &item.id, model_label(list.agent, &item.name))
                        }
                    }
                }
                if waiting {
                    pulse(ui, look, FAINT, 16.)
                }
            })
        }
        custom_model(ui, s, look);
        if levels.is_empty() && !(waiting && codex) {
            return;
        }
        menu_rule(ui, look);
        ui.row()
            .w_fill()
            .h(MENU_H)
            .gap(2)
            .items_center()
            .children(|ui| {
                let default = ("", "Default");
                let levels = levels
                    .iter()
                    .map(|l| (l.id.as_str(), effort_label(&l.name)));
                for (id, name) in std::iter::once(default).chain(levels) {
                    let chosen = s.setup.effort == id;
                    let (face, tone) = if chosen {
                        (Face::Semibold, INK)
                    } else {
                        (Face::Regular, SOFT)
                    };
                    let r = ui.key(id, |ui| {
                        let cell = menu_item(ui, look, chosen, 0.).w(Sizing::FILL).h(26);
                        cell.justify_center().children(|ui| {
                            caption(ui, look, name, 12., face, tone);
                            action(ui, &format!("{name} effort"), chosen, 26.)
                        })
                    });
                    on(s, r, || Msg::Model(ModelMsg::Effort(id.to_owned())))
                }
            })
    })
}
fn model_row(ui: &mut Ui<'_>, s: &State, look: &Look, id: &str, name: &str) {
    let chosen = s.setup.model == id;
    ui.key(("model", id), |ui| {
        menu_row(ui, look, false).children(|ui| {
            let r = action(ui, name, chosen, MENU_H);
            on(s, r, || Msg::Model(ModelMsg::Select(id.to_owned())));
            menu_text(ui, look, name, INK, Face::Regular);
            if !id.is_empty() {
                let pinned = starred(s, id);
                let (mark, verb) = if pinned {
                    ("star.fill", "Unstar")
                } else {
                    ("star", "Star")
                };
                let shown = if pinned || r.hovered() { 1. } else { 0. };
                let row = ui.row().opacity(shown).hover(|s| s.opacity(1.));
                let r = row
                    .focus_within(|s| s.opacity(1.))
                    .children(|ui| icon_button(ui, look, mark, &format!("{verb} {name}")));
                on(s, r, || Msg::Guard(GuardMsg::Star(id.to_owned())))
            }
            menu_check(ui, look, chosen)
        })
    })
}
fn custom_model(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let changed = s.models.custom != s.setup.model;
    ui.row()
        .w_fill()
        .h(MENU_H)
        .pl(8)
        .gap(4)
        .items_center()
        .children(|ui| {
            let r = field(ui, look, "Other model", &s.models.custom, |text| {
                s.send(Msg::Model(ModelMsg::Edit(text)))
            });
            claim(ui, s, &r, Focus::Menu("name"));
            if r.submitted() {
                s.send(Msg::Model(ModelMsg::Apply))
            }
            if changed {
                let r = icon_button(ui, look, "checkmark", "Use model");
                on(s, r, || Msg::Model(ModelMsg::Apply))
            } else {
                ui.row().size(28, 1).children(|_| {})
            }
        })
}
