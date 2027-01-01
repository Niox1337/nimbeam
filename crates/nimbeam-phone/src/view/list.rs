use super::{card, parts::*};
use crate::{
    app::{Ask, Remote},
    session::{Line, Panel},
};
use cpui::{IconName, Scrollbar, Ui};
use nimbeam_link::{Action, Row, Status};
use nimbeam_locale::{t, tr};
use nimbeam_style::palettes::*;

pub fn page(ui: &mut Ui<'_>, app: &mut Remote) -> Option<Ask> {
    let (l, s) = (&app.look, &mut app.session);
    let up = s.up() && s.listed;
    let head = ui.row().w_fill().pt(UNIT).pl(EDGE);
    head.pr(SMALL).children(|ui| {
        ui.row().w_fill().min_h(BAR).items_center().children(|ui| {
            if ui
                .column()
                .w_fill()
                .min_h(TOUCH)
                .justify_center()
                .children(|ui| {
                    words(ui, l, &s.computer, NAME, INK)
                        .font_bold()
                        .letter_spacing(-0.4)
                        .w_fill();
                    if !s.up() && !s.rows.is_empty() && s.mismatch.is_none() {
                        let text = away(ui, s);
                        words(ui, l, text, SUB, SOFT).w_fill();
                    }
                    press(ui, &t!("Computers, {computer}", computer = s.computer)).clicked()
                })
            {
                s.present(Panel::Computers)
            }
            let tone = if up { INK } else { SOFT };
            let search = ui
                .row()
                .disabled(!up)
                .children(|ui| icon_button(ui, l, IconName::Search, t!("Search"), tone));
            if search.clicked() && up {
                s.present(Panel::Search)
            }
            if s.has_projects
                && icon_button(ui, l, IconName::Folder, t!("Projects"), tone).clicked()
                && up
            {
                s.present(Panel::Projects)
            }
            let used = s
                .offer
                .agents
                .first()
                .and_then(|a| s.meters.iter().find(|m| m.agent == a.name))
                .and_then(|m| m.limits.iter().map(|v| v.used).max())
                .unwrap_or(0);
            let usage = ui.row().size(TOUCH, TOUCH).disabled(!up);
            if usage.center().children(|ui| {
                ring(ui, l, Some(used));
                described(ui, t!("Usage"), &format!("{used}%")).clicked()
            }) && up
            {
                s.present(Panel::Usage)
            }
        })
    });
    let mut projects = Vec::new();
    for name in s
        .offer
        .projects
        .iter()
        .map(|p| &p.name)
        .chain(s.rows.iter().map(|r| &r.project))
    {
        let used = s.project == *name || s.rows.iter().any(|r| r.project == *name);
        if used && !name.is_empty() && !projects.contains(&name) {
            projects.push(name)
        }
    }
    if projects.len() > 1 {
        let scale = ui.theme().text_scale;
        ui.scroll()
            .flex_row()
            .w_fill()
            .h((TITLE * scale).max(TOUCH))
            .px(EDGE)
            .gap(SMALL)
            .scrollbar(Scrollbar::Never)
            .children(|ui| {
                for name in std::iter::once("").chain(projects.iter().map(|n| n.as_str())) {
                    let text = if name.is_empty() { t!("All") } else { name };
                    let (tone, ground) = if s.project == name {
                        (INK, HOVER)
                    } else {
                        (SOFT, MIST)
                    };
                    ui.row().min_w(TOUCH).h_fill().center().children(|ui| {
                        let chip = ui.row().w_fill().min_h(CHIP).px(GAP).rounded(ROUND);
                        chip.center().bg(l.color(ground)).children(|ui| {
                            words(ui, l, text, SUB, tone).font_medium();
                        });
                        let state = if name == s.project {
                            t!("Selected")
                        } else {
                            ""
                        };
                        if described(ui, text, state).clicked() {
                            s.project = name.to_owned()
                        }
                    })
                }
            })
    }
    if !projects.iter().any(|p| **p == s.project) || projects.len() < 2 {
        s.project.clear()
    }
    let mut opened = None;
    let mut answer = None;
    s.leaving.retain(|(time, _, _)| card::folding(ui, *time));
    if s.rows.is_empty() && s.leaving.is_empty() || s.mismatch.is_some() {
        let text = s.mismatch.map(tr).unwrap_or(match s.line {
            Line::Joining | Line::Down => away(ui, s),
            Line::Up if !s.listed => t!("Loading…"),
            Line::Up => t!("No threads yet"),
        });
        centre(ui, l, text)
    } else {
        ui.scroll().fill().px(EDGE).pb(GROUP).children(|ui| {
            let (_, start) = ui.row().w_fill().children_with_response(|_| {});
            let top = start.rect().y;
            let groups: [(&str, &[Status]); 4] = [
                (t!("Needs you"), &[Status::Asks]),
                (t!("Running"), &[Status::Working]),
                (t!("Done"), &[Status::Unread, Status::Failed]),
                (t!("Earlier"), &[Status::Idle]),
            ];
            let now = s.now_ms(ui.elapsed());
            for (title, kinds) in groups {
                let mut rows: Vec<_> = s
                    .rows
                    .iter()
                    .filter(|r| {
                        kinds.contains(&r.status)
                            && (s.project.is_empty() || r.project == s.project)
                    })
                    .collect();
                if kinds.contains(&Status::Asks) {
                    for (_, index, row) in &s.leaving {
                        if (s.project.is_empty() || row.project == s.project)
                            && !rows.iter().any(|r| r.id == row.id)
                        {
                            rows.insert(rows.len().min(*index), row);
                        }
                    }
                }
                rows.sort_by_key(|r| !r.pinned);
                if rows.is_empty() {
                    continue;
                }
                group(ui, l, title);
                for row in rows {
                    ui.key((row.id, row.ask.is_some()), |ui| {
                        if let Some(c) = row.ask.as_deref() {
                            let sent = if s.leaving.iter().any(|(_, _, r)| std::ptr::eq(r, row)) {
                                Some(crate::session::Way::Done)
                            } else {
                                s.answering(&c.ask)
                            };
                            card::fold(ui, sent, |ui| {
                                ui.column().w_fill().pb(GAP).children(|ui| {
                                    ui.column()
                                        .w_fill()
                                        .p(PAD)
                                        .gap(PAD)
                                        .rounded(ROUND)
                                        .bg(l.color(MIST))
                                        .children(|ui| {
                                            if thread(ui, l, row, now, true) {
                                                opened = Some(row.id)
                                            }
                                            match card::preview(ui, l, c, up, sent, top) {
                                                card::Tap::Open => opened = Some(row.id),
                                                card::Tap::Reply(reply) => {
                                                    answer = Some(Action::Answer {
                                                        ask: c.ask.clone(),
                                                        seen: c.seen.clone(),
                                                        reply,
                                                    })
                                                }
                                                card::Tap::None => {}
                                            }
                                        })
                                })
                            })
                        } else if thread(ui, l, row, now, false) {
                            opened = Some(row.id)
                        }
                    })
                }
            }
        })
    }
    if let Some(action) = answer {
        s.act(action);
    }
    if opened.is_some() && up {
        s.show(opened)
    }
    note(ui, l, s);
    ui.column()
        .w_fill()
        .px(EDGE)
        .pt(GAP)
        .pb(UNIT)
        .children(|ui| {
            let go = ui
                .row()
                .w_fill()
                .min_h(ROW)
                .disabled(!up)
                .pl(EDGE)
                .pr(SMALL)
                .items_center()
                .rounded(ROW / 2.)
                .bg(l.color(MIST))
                .border(1, l.color(LINE))
                .children(|ui| {
                    words(ui, l, t!("New task"), TEXT, FAINT).w_fill();
                    ui.row()
                        .size(CHIP, CHIP)
                        .rounded(ROUND)
                        .bg(l.color(if up { ACCENT } else { HOVER }))
                        .center()
                        .children(|ui| {
                            ui.icon(IconName::Plus)
                                .size(ICON)
                                .text_color(l.color(if up { PAPER } else { SOFT }));
                        });
                    press(ui, t!("New task")).clicked()
                });
            if go && up {
                s.start()
            }
        });
    None
}

fn thread(ui: &mut Ui<'_>, l: &Look, r: &Row, now: u64, card: bool) -> bool {
    let info = match r.status {
        _ if !r.activity.is_empty() => r.activity.clone(),
        Status::Working if !r.note.is_empty() => r.note.clone(),
        Status::Failed => format!("{} · {}", t!("Failed"), r.project),
        _ => r.project.clone(),
    };
    let large = ui.theme().text_scale > 1.;
    let area = ui
        .row()
        .w_fill()
        .min_h(if card { TITLE + SECOND } else { THREAD })
        .gap(GAP)
        .items_center();
    area.when(large && !card, |a| a.py(SMALL)).children(|ui| {
        logo(ui, l, &r.logo, &r.agent, LOGO);
        ui.column().w_fill().children(|ui| {
            words(ui, l, &r.title, TEXT, INK)
                .font_semibold()
                .w_fill()
                .when(!large, |w| w.truncate());
            words(ui, l, &info, SUB, SOFT)
                .w_fill()
                .when(!large, |w| w.truncate());
        });
        if r.pinned {
            ui.icon(IconName::Pin).size(PAD).text_color(l.color(SOFT));
        }
        if matches!(r.status, Status::Unread | Status::Failed) {
            dot(
                ui,
                l,
                if r.status == Status::Failed {
                    FAULT
                } else {
                    ACCENT
                },
                9.,
            );
        } else {
            let time = match now.saturating_sub(r.at_ms) / 60000 {
                0 => t!("<1m").into(),
                m @ 1..60 => t!("{minutes}m", minutes = m),
                m @ 60..1440 => t!("{hours}h", hours = m / 60),
                m => t!("{days}d", days = m / 1440),
            };
            words(ui, l, &time, SUB, SOFT).tabular_nums(true);
            if r.status == Status::Working {
                ring(ui, l, None)
            }
        }
        let (title, project) = (&r.title, &r.project);
        let mut label = match r.status {
            Status::Working => t!("{title}, {project} running", title, project),
            Status::Asks => t!("{title}, {project} waits for you", title, project),
            Status::Failed => t!("{title}, {project} failed", title, project),
            Status::Unread => t!("{title}, {project} unread", title, project),
            Status::Idle => t!("{title}, {project} earlier", title, project),
        };
        if !r.activity.is_empty() {
            label.push_str(", ");
            label.push_str(&r.activity)
        }
        if !r.note.is_empty() {
            label.push_str(", ");
            label.push_str(&r.note)
        }
        if card {
            ui.row()
                .absolute()
                .inset(-2)
                .children(|ui| press(ui, &label).clicked())
        } else {
            press(ui, &label).clicked()
        }
    })
}
