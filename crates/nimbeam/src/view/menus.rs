use super::{
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Align, Rect, Response, Side, Ui};
use nimbeam_core::{Agent, Member, Mode};
use nimbeam_locale::t;

pub(super) const CHOICE_W: f32 = 240.;
pub(super) const DETAIL_W: f32 = 360.;
pub(super) const WIDE_W: f32 = 440.;

pub(super) fn mark_slot(ui: &mut Ui<'_>, draw: impl FnOnce(&mut Ui<'_>)) {
    ui.row().size(20, 20).center().children(draw)
}

pub(super) fn option(
    ui: &mut Ui<'_>,
    look: &Look,
    name: &str,
    chosen: bool,
    mark: impl FnOnce(&mut Ui<'_>),
) -> cpui::Response {
    menu_row(ui, look, false).children(|ui| {
        mark_slot(ui, mark);
        menu_text(ui, look, name, INK, Face::Regular);
        menu_check(ui, look, chosen);
        action(ui, name, chosen, MENU_H)
    })
}

pub(super) fn segment(
    ui: &mut Ui<'_>,
    look: &Look,
    text: &str,
    label: &str,
    chosen: bool,
) -> cpui::Response {
    menu_item(ui, look, chosen, 0.)
        .w_fill()
        .h(26)
        .justify_center()
        .children(|ui| {
            let (weight, tone) = if chosen {
                (Face::Semibold, INK)
            } else {
                (Face::Regular, SOFT)
            };
            caption(ui, look, text, 12., weight, tone);
            action(ui, label, chosen, 26.)
        })
}

pub fn mode_label(mode: Mode, auto_edit: bool) -> &'static str {
    match mode {
        Mode::ReadOnly => t!("Read only"),
        Mode::Ask if auto_edit => t!("Auto-edit"),
        Mode::Ask => t!("Ask"),
        Mode::Auto => t!("Auto"),
        Mode::Bypass => t!("Bypass"),
    }
}
fn mode_name(mode: Mode, agent: Agent) -> &'static str {
    if mode == Mode::ReadOnly && agent.has_plan() {
        t!("Plan")
    } else {
        mode_label(mode, agent.auto_edit())
    }
}
fn mode_note(mode: Mode, agent: Agent) -> &'static str {
    use Agent::*;
    match (mode, agent) {
        (Mode::ReadOnly, Codex) => t!("Read-only sandbox, no approval prompts."),
        (Mode::ReadOnly, Claude) => t!("Blocks Bash, Edit, Write and NotebookEdit."),
        (Mode::ReadOnly, Pi) => t!("Only read, grep, find and ls. MCP is off."),
        (Mode::ReadOnly, Grok) => t!("Requests Ask and denies edit and shell requests."),
        (Mode::ReadOnly, a) if a.has_plan() => t!("Requires Plan. Denies edit and shell requests."),
        (Mode::ReadOnly, _) => t!("Denies edit and shell requests sent here."),
        (Mode::Ask, Codex) => t!("Writes in the workspace. You review requests."),
        (Mode::Ask, Claude) => t!("Accepts edits. Other tools may need approval."),
        (Mode::Ask, Pi) => t!("Asks before commands, edits and other tools."),
        (Mode::Ask, OpenCode) => t!("Uses Build when offered. Shows requests."),
        (Mode::Ask, a) if a.auto_edit() => {
            t!("Requests automatic edits when available.")
        }
        (Mode::Ask, _) => t!("Shows the requests the agent sends."),
        (Mode::Auto, Codex) => t!("Writes in the workspace with automatic review."),
        (Mode::Auto, Claude) => t!("Claude reviews tool calls automatically."),
        (Mode::Auto, Copilot) => t!("Requests assisted approval."),
        (Mode::Auto, Kimi) => t!("Requests selective approval (yolo)."),
        (Mode::Auto, Antigravity | WorkBuddy | Qwen | Qoder | TRAE | MiniMax) => {
            t!("Requests the agent’s auto mode.")
        }
        (Mode::Auto, _) => t!("Allows reading and edits in the project, asks for the rest."),
        (Mode::Bypass, Codex) => t!("Full access without sandbox or approval."),
        (Mode::Bypass, Claude) => t!("Asks Claude to skip permission checks."),
        (Mode::Bypass, Pi) => t!("Runs every tool without asking."),
        (Mode::Bypass, _) => t!("Approves each request that offers Allow once."),
    }
}
pub fn mode_symbol(mode: Mode) -> (&'static str, Tone) {
    match mode {
        Mode::ReadOnly => ("eye", SOFT),
        Mode::Ask => ("pencil", SOFT),
        Mode::Auto => ("checkmark.shield", SOFT),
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
        name = match report.mode {
            Some(Mode::Ask) if agent.auto_edit() => mode_name(Mode::Ask, agent),
            Some(Mode::Auto) => mode_name(Mode::Auto, agent),
            _ => &report.name,
        };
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
    menu_at(ui, s, look, r.rect(), 180., |ui| {
        for choice in offered_modes(s) {
            let (name, note) = (mode_name(choice, agent), mode_note(choice, agent));
            let (icon, tone) = mode_symbol(choice);
            let chosen = choice == mode;
            let r = menu_row(ui, look, false).children(|ui| {
                menu_mark(ui, look, icon, tone);
                menu_text(ui, look, name, INK, Face::Medium);
                menu_check(ui, look, chosen);
                action(ui, &format!("{name}, {note}"), chosen, MENU_H)
            });
            hint_at(ui, look, &r, note, Side::Right, Align::Center);
            claim(ui, s, &r, Focus::Mode(choice));
            on(s, r, || Msg::Mode(ModeMsg::Choose(choice)))
        }
    })
}

/// The agents in use, above the button in the composer. A click on one chooses its first account.
pub fn ensemble(ui: &mut Ui<'_>, s: &State, look: &Look, at: Rect) {
    menu_at(ui, s, look, at, CHOICE_W, |ui| {
        for &m in s.agents_in(&s.setup.folder) {
            let several = s.settings.several(m.agent);
            let r = ui.key(member_key(m), |ui| choice(ui, s, look, m, several));
            if several && r.hovered() && s.popup != Some(m.agent) {
                s.send(Msg::Accounts(m.agent))
            }
            if several && s.popup == Some(m.agent) {
                accounts(ui, s, look, m.agent, r.rect())
            }
        }
        if let Some((id, command)) = pi_config(s) {
            let r = menu_line(ui, look, "terminal", &command.command, "");
            on(s, r, || Msg::Project(ProjectMsg::Run(id, command)))
        }
        let r = add_item(ui, look, t!("Add"));
        on(s, r, || Msg::Settings(true))
    })
}
fn accounts(ui: &mut Ui<'_>, s: &State, look: &Look, agent: Agent, at: Rect) {
    let up = at.y > ui.window_size().1 / 2.;
    let edge = if up { at.bottom() + 4. } else { at.y - 4. };
    let right = at.right() + 8.;
    let left = if right + CHOICE_W <= ui.window_size().0 - 12. {
        right
    } else {
        at.x - CHOICE_W - 8.
    };
    popup(ui, look, left, edge, CHOICE_W, up, |ui| {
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
        mark_slot(ui, |ui| {
            face(ui, s, look, m.agent, 18.);
        });
        menu_text(ui, look, name, INK, Face::Regular);
        if !left.is_empty() {
            caption(ui, look, &left, 12., Face::Regular, FAINT);
        }
        if several {
            symbol(ui, look, "chevron.right", 10., SOFT)
        }
        menu_check(ui, look, chosen);
        let label = if left.is_empty() {
            name.to_owned()
        } else {
            t!("{name}, {left} left", name, left)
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
    if model.is_empty() {
        model = unchosen_model(s, m).0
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
        Some(used) if !stale => format!("{}%", 100u64.saturating_sub(used)),
        _ => String::new(),
    }
}

pub fn model_label(agent: Agent, name: &str) -> &str {
    match name {
        "fable" if agent == Agent::Claude => "Fable",
        "opus" if agent == Agent::Claude => "Opus",
        "sonnet" if agent == Agent::Claude => "Sonnet",
        _ => name,
    }
}
/// The name of a model, or its id when the lists do not have it.
pub fn shown_model<'a>(s: &'a State, agent: Agent, model: &'a str) -> &'a str {
    model_label(
        agent,
        known_model(s, agent, model).map_or(model, |m| &m.name),
    )
}
pub fn effort_label(name: &str) -> &str {
    match name {
        n if n.eq_ignore_ascii_case("off") => t!("Off"),
        n if n.eq_ignore_ascii_case("minimal") => t!("Minimal"),
        n if n.eq_ignore_ascii_case("low") => t!("Low"),
        n if n.eq_ignore_ascii_case("medium") => t!("Medium"),
        n if n.eq_ignore_ascii_case("high") => t!("High"),
        n if n.eq_ignore_ascii_case("xhigh") || n.eq_ignore_ascii_case("X-high") => t!("X-high"),
        n if n.eq_ignore_ascii_case("max") => t!("Max"),
        _ => name,
    }
}
/// The names of a model and an effort. Empty ones stand for what the agent uses without a choice.
fn model_words(s: &State, model: &str, level: &str) -> [String; 2] {
    let m = s.setup.lead();
    let (own, own_level) = unchosen_model(s, m);
    let default = model.is_empty();
    let model = if default { &own } else { model };
    let level = if default && level.is_empty() {
        &own_level
    } else {
        level
    };
    let levels = model_list(s).levels(model);
    let known = levels.iter().find(|l| l.id == *level);
    [
        shown_model(s, m.agent, model).into(),
        effort_label(known.map_or(level, |l| &l.name)).into(),
    ]
}
fn joined(words: &[String]) -> String {
    let words: Vec<_> = words.iter().filter(|w| !w.is_empty()).cloned().collect();
    words.join(" · ")
}
/// The button with the names of the model and the effort. It is an icon where they have no room or
/// `plain` is set.
pub fn model_chip(
    ui: &mut Ui<'_>,
    look: &Look,
    words: &[String; 2],
    plain: bool,
    open: bool,
    chosen: bool,
) -> Response {
    let [name, level] = words;
    // The name of the provider stands before the last slash.
    let name = name.rsplit('/').next().unwrap_or_default();
    let mut label = t!("Model and effort").to_owned();
    let empty = name.is_empty() && level.is_empty();
    if !empty {
        label = format!("{label}, {}", joined(words))
    }
    let tone = if chosen { SOFT } else { FAINT };
    // The rest of the row holds the other buttons.
    let room = (ui.available_width() - 290.).min(240.);
    if plain || empty || room < 120. {
        return toggle(ui, look, "slider.horizontal.3", &label, open, tone);
    }
    let r = menu_item(ui, look, open, 7.).h(26).gap(5).children(|ui| {
        let left = if level.is_empty() { room } else { room - 56. };
        ui.row().max_w(left).children(|ui| {
            caption(ui, look, name, 12., Face::Medium, tone);
        });
        caption(ui, look, level, 12., Face::Regular, FAINT);
        action(ui, &label, open, 26.)
    });
    hint_label(ui, look, &r, &label, "");
    r
}
pub fn model_button(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if !s.stage.available.contains(&s.setup.lead()) || !has_models(s) {
        if s.models.searching || s.models.wanted.is_some() {
            ui.row().size(28, 26).children(|_| {});
        }
        return;
    }
    let list = model_list(s);
    let open = s.models.open;
    let words = model_words(s, &s.setup.model, &s.setup.effort);
    let plain = !s.setup.workflow.is_empty();
    let r = model_chip(ui, look, &words, plain, open, !s.setup.model.is_empty());
    on(s, r, || Msg::Model(ModelMsg::Open));
    if open {
        model_menu(ui, s, look, &list, r.rect())
    }
}
fn model_menu(ui: &mut Ui<'_>, s: &State, look: &Look, list: &nimbeam_core::Models, at: Rect) {
    let levels = list.levels(&s.setup.model);
    let codex = list.agent == Agent::Codex;
    let width = if codex || levels.len() > 5 {
        WIDE_W
    } else {
        DETAIL_W
    };
    let waiting = (s.models.searching || s.models.wanted.is_some()) && list.names.is_empty();
    let room = ((at.y - MENU_TOP - 3. * MENU_H - RULE_H) / MENU_H).clamp(1., 8.) as usize;
    let rows = if waiting {
        room
    } else {
        list.names.len().min(room)
    };
    menu_at(ui, s, look, at, width, |ui| {
        model_row(ui, s, look, "", t!("Default"));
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
                let default = ("", t!("Default"));
                let levels = levels
                    .iter()
                    .map(|l| (l.id.as_str(), effort_label(&l.name)));
                for (id, name) in std::iter::once(default).chain(levels) {
                    let chosen = s.setup.effort == id;
                    let r = ui.key(id, |ui| {
                        segment(ui, look, name, &t!("{name} effort", name), chosen)
                    });
                    on(s, r, || Msg::Model(ModelMsg::Effort(id.to_owned())))
                }
            })
    })
}
fn relative_cost(s: &State, id: &str, effort: &str) -> Option<&'static str> {
    let aspect = nimbeam_core::Aspect::Cost;
    let ranks = &s.ranks.data.board(aspect)?.ranks;
    let models = s.stage.ranked.get(&aspect)?;
    let mut choices = models
        .iter()
        .filter(|m| m.agent == s.setup.conductor && m.model == id);
    let cost = choices
        .clone()
        .find(|m| m.effort == effort)
        .or_else(|| choices.next())?
        .cost
        .filter(|&cost| cost > 0.)?;
    let cheaper = ranks.partition_point(|r| r.value < cost);
    Some(["$", "$$", "$$$"][(3 * cheaper / ranks.len()).min(2)])
}

fn model_row(ui: &mut Ui<'_>, s: &State, look: &Look, id: &str, name: &str) {
    let chosen = s.setup.model == id;
    ui.key(("model", id), |ui| {
        menu_row(ui, look, false).children(|ui| {
            let r = action(ui, name, chosen, MENU_H);
            on(s, r, || Msg::Model(ModelMsg::Select(id.to_owned())));
            mark_slot(ui, |ui| {
                if !id.is_empty() {
                    let pinned = starred(s, id);
                    let (mark, label) = if pinned {
                        ("star.fill", t!("Unstar {name}", name))
                    } else {
                        ("star", t!("Star {name}", name))
                    };
                    let r = reveal_actions(ui, pinned || r.hovered() || r.focused())
                        .absolute()
                        .top(-3)
                        .left(-4)
                        .children(|ui| icon_button(ui, look, mark, &label));
                    on(s, r, || Msg::Guard(GuardMsg::Star(id.to_owned())))
                }
            });
            menu_text(ui, look, name, INK, Face::Regular);
            let cost = if id.is_empty() {
                let (model, level) = unchosen_model(s, s.setup.lead());
                let cost = relative_cost(s, &model, &level);
                let words = joined(&model_words(s, "", ""));
                caption(ui, look, &words, 12., Face::Regular, SOFT);
                cost
            } else {
                relative_cost(s, id, &s.setup.effort)
            };
            if let Some(cost) = cost {
                let alpha = arriving(ui);
                ui.row().opacity(alpha).children(|ui| {
                    caption(ui, look, cost, 12., Face::Regular, FAINT);
                });
                hint_at(
                    ui,
                    look,
                    &r,
                    t!("Relative cost in workflow rankings"),
                    Side::Right,
                    Align::Center,
                );
            }
            menu_check(ui, look, chosen)
        })
    })
}
fn custom_model(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let changed = !s.models.custom.is_empty() && s.models.custom != s.setup.model;
    ui.row()
        .w_fill()
        .h(MENU_H)
        .pl(8)
        .gap(8)
        .items_center()
        .children(|ui| {
            menu_mark(ui, look, "pencil", SOFT);
            let r = field(ui, look, t!("Other model"), &s.models.custom, |text| {
                s.send(Msg::Model(ModelMsg::Edit(text)))
            });
            claim(ui, s, &r, Focus::Menu("name"));
            if r.submitted() {
                s.send(Msg::Model(ModelMsg::Apply))
            }
            if changed {
                let r = icon_button(ui, look, "checkmark", t!("Use model"));
                on(s, r, || Msg::Model(ModelMsg::Apply))
            } else {
                ui.row().size(28, 1).children(|_| {})
            }
        })
}
