use super::{
    feed::{Sheet, working},
    reply::render_row,
    theme::{Face, caption},
    widgets::*,
};
use crate::{select::Pick, *};
use cpui::{Sizing, Ui};
use nimbeam_core::{Part, PartStatus};

fn status_mark(status: PartStatus) -> (&'static str, Tone) {
    match status {
        PartStatus::Waiting => ("circle", FAINT),
        PartStatus::Playing => ("waveform", ACCENT),
        PartStatus::Done => ("checkmark.circle.fill", DONE),
        PartStatus::Failed => ("exclamationmark.circle.fill", FAULT),
        PartStatus::Stopped => ("pause.circle", FAINT),
    }
}
/// A main button in the colour of the text.
pub fn solid(ui: &mut Ui<'_>, look: &Look, mark: &str, label: &str, size: f32) -> cpui::Response {
    ui.row()
        .h(26)
        .px(11)
        .items_center()
        .rounded(look.radius(7.))
        .bg(look.color(INK))
        .hover(|s| s.bg(look.color(INK_HOVER)))
        .active(|s| s.bg(look.color(SOFT)))
        .children(|ui| {
            symbol(ui, look, mark, size, PAPER);
            action(ui, label, false, 26.)
        })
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
            let head = ui.row().w_fill().h(44).gap(8).items_center().pl(14).pr(9);
            head.children(|ui| {
                caption(ui, look, &format!("{done}/{n}"), 12., Face::Regular, FAINT);
                let share = ui.animate("share", done as f32 / n.max(1) as f32);
                let full = look.color(DONE);
                ui.canvas(72, 3).paint(|p| {
                    p.rounded(cpui::Rect::new(0., 0., 72., 3.), 1.5, line);
                    p.rounded(cpui::Rect::new(0., 0., 72. * share, 3.), 1.5, full)
                });
                ui.spacer();
                if s.guard.play == Some(t.id) {
                    working(ui, look, "Checking agents")
                } else if !s.stage.busy(t.id) && done < n {
                    let label = if done > 0 { "Resume" } else { "Play" };
                    let r = solid(ui, look, "play.fill", label, 9.);
                    on(s, r, || Msg::Play)
                }
            });
            for (p, part) in t.score.iter().enumerate() {
                ui.row().w_fill().h(1).bg(line).children(|_| {});
                ui.key(p, |ui| {
                    part_row(ui, sheet, p, part);
                    let Some(at) = open.filter(|_| s.open_part == Some(p)) else {
                        return;
                    };
                    let reply = sheet.texts[at];
                    let detail = ui.column().w_fill().pl(42).pr(14).pt(2).pb(14);
                    detail.children(|ui| {
                        for row in 0..reply.blocks.len() {
                            let link =
                                ui.key(row, |ui| render_row(ui, look, pick, at, reply, row, None));
                            opened = link.or(opened)
                        }
                    })
                })
            }
        });
    opened
}

fn part_row(ui: &mut Ui<'_>, sheet: &Sheet<'_, '_>, p: usize, part: &Part) {
    let (s, look) = (sheet.s, sheet.look);
    let member = s.stage.part_member(sheet.i, p);
    let missing = part.status != PartStatus::Done && !s.stage.can_run(member);
    let (mark, tone) = status_mark(if missing {
        PartStatus::Failed
    } else {
        part.status
    });
    let open = s.open_part == Some(p);
    let row = ui.row().w_fill().px(14).py(9).gap(11).items_center();
    row.hover(|s| s.bg(look.color(MIST)))
        .active(|s| s.bg(look.color(HOVER)))
        .children(|ui| {
            let r = action(ui, &part.title, open, 52.);
            on(s, r, || Msg::OpenPart(p));
            ui.row().w(17).center().children(|ui| {
                if part.status == PartStatus::Playing {
                    spinner(ui, look, 13., tone, "Working")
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
                        if missing {
                            caption(ui, look, "Unavailable", 12., Face::Regular, FAULT);
                        } else if part.status == PartStatus::Playing && !part.activity.is_empty() {
                            caption(ui, look, &part.activity, 12., Face::Regular, FAINT).w_fill();
                        } else if !part.cue.is_empty() {
                            symbol(ui, look, "clock", 9., FAINT);
                            let cues: Vec<_> =
                                part.cue.iter().map(|c| (c + 1).to_string()).collect();
                            caption(ui, look, &cues.join(", "), 12., Face::Regular, FAINT);
                        }
                    })
            });
            let fold = if open { "chevron.up" } else { "chevron.down" };
            symbol(ui, look, fold, 9., FAINT)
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
        ui.row().w(24).center().children(|ui| {
            face(ui, s, look, part.agent, 18.);
        });
        return;
    }
    let label = format!("Change {} for part {}", s.settings.label(member), p + 1);
    let chosen = s.guard.part == Some(p);
    let r = ui.row().size(24, 18).center().children(|ui| {
        face(ui, s, look, part.agent, 18.);
        action(ui, &label, chosen, 18.)
    });
    hint_label(ui, look, &r, &label, "");
    claim(ui, s, &r, Focus::Part(t.id, p));
    on(s, r, || Msg::Guard(GuardMsg::Choose(p)));
    if !chosen {
        return;
    }
    menu_at(ui, s, look, r.rect(), 200., |ui| {
        for &m in s.stage.available.iter().filter(|&&m| s.stage.can_run(m)) {
            let name = s.settings.label(m);
            let r = ui.key(member_key(m), |ui| member_row(ui, s, look, m, name));
            on(s, r, || Msg::Guard(GuardMsg::Assign(m)))
        }
        let r = add_item(ui, look, "Add");
        on(s, r, || Msg::Settings(true))
    })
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
