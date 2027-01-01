use super::{
    feed::{Sheet, working},
    menus::{effort_label, segment, shown_model},
    reply::render_row,
    settings::{BAR_W, RANKS_W, effort_rows, level_bar, ranked},
    steps::step_words,
    theme::{Face, caption},
    widgets::*,
};
use crate::{select::Pick, *};
use cpui::{Sizing, Ui};
use nimbeam_core::{Part, PartStatus, Policy};
use nimbeam_locale::{t, tr};

fn status_mark(status: PartStatus) -> (&'static str, Tone) {
    match status {
        PartStatus::Waiting => ("circle", FAINT),
        PartStatus::Playing => ("waveform", ACCENT),
        PartStatus::Done => ("checkmark.circle.fill", DONE),
        PartStatus::Failed => ("exclamationmark.circle.fill", FAULT),
        PartStatus::Stopped => ("pause.circle", FAINT),
    }
}
/// The parts of the score. The open part shows its text, which is the reply at `open`.
pub fn score_card<'a>(
    ui: &mut Ui<'_>,
    sheet: &Sheet<'a, '_>,
    pick: &mut Pick,
    open: Option<usize>,
) -> Option<&'a str> {
    let (s, look, t) = (sheet.s, sheet.look, sheet.t);
    let n = t.score.len();
    let done = t
        .score
        .iter()
        .filter(|p| p.status == PartStatus::Done)
        .count();
    let line = look.color(LINE);
    let mut opened = None;
    ui.column()
        .w_fill()
        .rounded(look.radius(12.))
        .border(1, line)
        .children(|ui| {
            let head = ui.row().w_fill().h(38).gap(6).items_center().pl(7).pr(1);
            head.children(|ui| {
                lead_mark(ui, |ui| symbol(ui, look, "checklist", 13., SOFT));
                if n == 0 {
                    caption(ui, look, t!("No parts"), 12., Face::Regular, SOFT);
                    return;
                }
                caption(ui, look, &format!("{done}/{n}"), 12., Face::Medium, SOFT).aria_label(t!(
                    "{done} of {n} parts complete",
                    done,
                    n
                ));
                let share = ui.animate("share", done as f32 / n as f32);
                let full = look.color(DONE);
                ui.canvas(72, 3).paint(|p| {
                    p.rounded(cpui::Rect::new(0., 0., 72., 3.), 1.5, line);
                    p.rounded(cpui::Rect::new(0., 0., 72. * share, 3.), 1.5, full)
                });
                ui.spacer();
                if s.stage.has_policy(sheet.i) && s.guard.play != Some(t.id) {
                    policies(ui, s, look, t.policy, |policy| {
                        Msg::Guard(GuardMsg::Policy(policy))
                    })
                }
                if s.guard.play == Some(t.id) {
                    working(ui, look, t!("Checking agents"))
                } else if !s.stage.busy(t.id) && (done < n || t.unmerged()) {
                    let label = if done > 0 { t!("Resume") } else { t!("Play") };
                    let r = text_button(ui, look, "play", label);
                    on(s, r, || Msg::Play)
                }
            });
            let lanes = if t.lanes.copies.is_empty() {
                vec![]
            } else {
                t.part_lanes()
            };
            for (p, part) in t.score.iter().enumerate() {
                let copied = lanes.get(p).copied().flatten();
                let copied = copied.is_some_and(|lane| t.lanes.copies.contains_key(&lane));
                ui.row().w_fill().h(1).bg(line).children(|_| {});
                ui.key(p, |ui| {
                    part_row(ui, sheet, p, part, copied);
                    let Some(at) = open.filter(|_| s.open_part == Some(p)) else {
                        return;
                    };
                    let reply = sheet.texts[at].reply();
                    let detail = ui.column().w_fill().pl(29).pr(14).pt(2).pb(14);
                    detail.children(|ui| {
                        for row in 0..reply.blocks.len() {
                            let link = ui.key(row, |ui| {
                                if matches!(
                                    reply.blocks[row].kind,
                                    super::markdown::Kind::Media(..)
                                ) {
                                    sheet.media(ui, pick, at, row)
                                } else {
                                    render_row(ui, look, pick, at, reply, row, None)
                                }
                            });
                            opened = link.or(opened)
                        }
                    })
                })
            }
        });
    opened
}

fn part_row(ui: &mut Ui<'_>, sheet: &Sheet<'_, '_>, p: usize, part: &Part, copied: bool) {
    let (s, look, t) = (sheet.s, sheet.look, sheet.t);
    let conflict = copied && part.status == PartStatus::Failed && t.resolves(p);
    let member = s.stage.part_member(sheet.i, p);
    let missing = part.status != PartStatus::Done && !s.stage.can_run(member, t.home());
    let (mark, tone) = status_mark(if missing {
        PartStatus::Failed
    } else {
        part.status
    });
    let open = s.open_part == Some(p);
    let row = ui
        .row()
        .w_fill()
        .px(7)
        .py(look.spacing(8.))
        .gap(6)
        .items_center();
    row.focus_within(|s| s.ring(1, look.color(ACCENT)))
        .hover(|s| s.bg(look.color(MIST)))
        .active(|s| s.bg(look.color(HOVER)))
        .children(|ui| {
            let r = action(ui, &part.title, open, 52.);
            on(s, r, || Msg::OpenPart(p));
            lead_mark(ui, |ui| {
                if part.status == PartStatus::Playing && !look.reduced {
                    spinner(ui, look, 13., tone, t!("Working"))
                } else {
                    symbol(ui, look, mark, 13., tone)
                }
            });
            ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                let title = format!("{}. {}", p + 1, part.title);
                caption(ui, look, &title, 13., Face::Medium, INK).w_fill();
                ui.row()
                    .w_fill()
                    .h(18)
                    .gap(5)
                    .items_center()
                    .children(|ui| {
                        part_agent(ui, sheet, p, part, member);
                        if copied {
                            let mark = ui.row().size(12, 18).center();
                            let (_, r) = mark.children_with_response(|ui| {
                                symbol(ui, look, "arrow.triangle.branch", 9., FAINT)
                            });
                            let folder = nimbeam_core::shown_folder(t.part_folder(p));
                            hint_label(ui, look, &r, &t!("Works in {folder}", folder), "");
                        }
                        if missing {
                            caption(ui, look, t!("Unavailable"), 12., Face::Regular, FAULT);
                        } else if conflict {
                            caption(
                                ui,
                                look,
                                &step_words(&part.activity),
                                12.,
                                Face::Regular,
                                FAULT,
                            )
                            .w_fill();
                        } else if part.status == PartStatus::Playing && !part.activity.is_empty() {
                            caption(
                                ui,
                                look,
                                &step_words(&part.activity),
                                12.,
                                Face::Regular,
                                FAINT,
                            )
                            .w_fill();
                        } else if !part.cue.is_empty() {
                            symbol(ui, look, "clock", 9., FAINT);
                            let cues: Vec<_> =
                                part.cue.iter().map(|c| (c + 1).to_string()).collect();
                            caption(ui, look, &cues.join(", "), 12., Face::Regular, FAINT);
                        }
                        if let Some(back) = &part.back {
                            let open = u64::from(part.status != PartStatus::Done);
                            let round = (back.round + open).min(back.limit);
                            let round = format!("{round}/{}", back.limit);
                            symbol(ui, look, "arrow.clockwise", 9., FAINT);
                            caption(ui, look, &round, 12., Face::Regular, FAINT);
                        }
                    })
            });
            if let Some(rank) = s.stage.part_rank(part) {
                part_score(ui, look, part, rank)
            }
            if conflict && !nimbeam_core::is_remote(&t.folder) {
                let r = icon_button(ui, look, "folder", t!("Open the copy"));
                on(s, r, || Msg::Read(Read::Open(Destination::Copy(p))))
            }
            super::steps::fold(ui, look, open)
        });
}
/// The agent of a part, with the menu that gives the part to another one.
fn part_agent(
    ui: &mut Ui<'_>,
    sheet: &Sheet<'_, '_>,
    p: usize,
    part: &Part,
    member: nimbeam_core::Member,
) {
    let (s, look, t) = (sheet.s, sheet.look, sheet.t);
    let free = part.status != PartStatus::Done && !s.stage.busy(t.id) && s.guard.play != Some(t.id);
    if !free {
        let mark = ui.row().size(20, 20).center();
        mark.children(|ui| face(ui, s, look, part.agent, 14.));
        if !(part.model.is_empty() && part.effort.is_empty()) {
            part_model(ui, s, look, part, true);
        }
        return;
    }
    let label = t!(
        "Change {name} for part {n}",
        name = s.settings.label(member),
        n = p + 1
    );
    let open = s.guard.part == Some(p);
    let chosen = open && s.guard.menu == PartMenu::Agent;
    let r = ui.row().size(20, 20).center().children(|ui| {
        face(ui, s, look, part.agent, 14.);
        action(ui, &label, chosen, 20.)
    });
    hint_label(ui, look, &r, &label, "");
    claim(ui, s, &r, Focus::Part(t.id, p));
    on(s, r, || Msg::Guard(GuardMsg::Choose(p)));
    let levels = models_of(s, part.agent).levels(&part.model);
    let compared = open && s.guard.menu == PartMenu::Model;
    let r = ui.row().h(18).children(|ui| {
        part_model(ui, s, look, part, levels.is_empty());
        let label = t!("Change the model of part {n}", n = p + 1);
        action(ui, &label, compared, 18.)
    });
    hint_label(
        ui,
        look,
        &r,
        &t!("Change the model of part {n}", n = p + 1),
        "",
    );
    on(s, r, || Msg::Guard(GuardMsg::Compare(p)));
    if compared {
        let now = nimbeam_core::Choice {
            agent: part.agent,
            model: part.model.clone(),
            effort: part.effort.clone(),
        };
        menu_at(ui, s, look, r.rect(), RANKS_W, |ui| {
            ranked(ui, s, look, Some(&now), |choice| {
                Msg::Guard(GuardMsg::Pick(choice))
            })
        })
    }
    if !levels.is_empty() {
        let active = open && s.guard.menu == PartMenu::Effort;
        let label = t!("Change the effort of part {n}", n = p + 1);
        let r = ui.row().h(18).items_center().gap(2).children(|ui| {
            if part.effort.is_empty() {
                symbol(ui, look, "slider.horizontal.3", 11., FAINT)
            } else {
                caption(
                    ui,
                    look,
                    effort_label(&part.effort),
                    12.,
                    Face::Regular,
                    FAINT,
                );
                symbol(ui, look, "chevron.down", 8., FAINT)
            }
            action(ui, &label, active, 18.)
        });
        hint_label(ui, look, &r, &label, "");
        on(s, r, || Msg::Guard(GuardMsg::Efforts(p)));
        if active {
            menu_at(ui, s, look, r.rect(), 160., |ui| {
                effort_rows(ui, s, look, &levels, &part.effort, |id| {
                    Msg::Guard(GuardMsg::Effort(id.into()))
                })
            })
        }
    }
    if !chosen {
        return;
    }
    let home = s.at().map_or("", |i| s.stage.threads[i].home());
    menu_at(ui, s, look, r.rect(), 200., |ui| {
        let members = s.stage.available.iter();
        for &m in members.filter(|&&m| s.stage.can_run(m, home)) {
            let name = s.settings.label(m);
            let r = ui.key(member_key(m), |ui| member_row(ui, s, look, m, name));
            on(s, r, || Msg::Guard(GuardMsg::Assign(m)))
        }
        let r = add_item(ui, look, t!("Add"));
        on(s, r, || Msg::Settings(true))
    })
}
/// The ways Orchestra can choose its models, side by side.
pub(super) fn policies(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    now: Policy,
    pick: impl Fn(Policy) -> Msg,
) {
    ui.row().w(142).gap(2).children(|ui| {
        for policy in Policy::ALL {
            let name = policy.label();
            let hint = match policy {
                Policy::Best => t!("Highest scores"),
                Policy::Balanced => t!("New models worth their price"),
            };
            let r = ui.key(policy as u8, |ui| {
                segment(ui, look, name, name, policy == now)
            });
            hint_label(ui, look, &r, hint, "");
            on(s, r, || pick(policy))
        }
    });
}
/// What the model of a part costs and its score for the work.
fn part_score(ui: &mut Ui<'_>, look: &Look, part: &Part, rank: &nimbeam_core::RankedModel) {
    let (Some(kind), Some(score)) = (part.kind, rank.score) else {
        return;
    };
    if let Some(cost) = rank.cost {
        digits(ui, look, &format!("${cost:.2}"), 12., Face::Regular, FAINT)
            .aria_label(t!("${cost} per task", cost = format!("{cost:.2}")));
    }
    ui.column().w(BAR_W + 40.).gap(5).children(|ui| {
        ui.row().w_fill().gap(6).items_center().children(|ui| {
            caption(ui, look, tr(kind.label()), 12., Face::Regular, SOFT).w_fill();
            digits(ui, look, &format!("{score:.0}"), 12., Face::Regular, SOFT);
        });
        level_bar(ui, look, Some(rank.share), ACCENT, BAR_W + 40.)
    });
}
/// The model and effort of a part.
fn part_model(ui: &mut Ui<'_>, s: &State, look: &Look, part: &Part, with_effort: bool) {
    let model = if part.model.is_empty() {
        t!("Default")
    } else {
        shown_model(s, part.agent, &part.model)
    };
    let effort = if with_effort {
        effort_label(&part.effort)
    } else {
        ""
    };
    let text = [model, effort].join(" ");
    caption(ui, look, text.trim(), 12., Face::Regular, FAINT);
}
/// A row of a menu that names an agent.
pub fn member_row(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    m: nimbeam_core::Member,
    name: &str,
) -> cpui::Response {
    menu_row(ui, look, false).children(|ui| {
        face(ui, s, look, m.agent, 18.);
        menu_text(ui, look, name, INK, Face::Regular);
        action(ui, name, false, MENU_H)
    })
}
