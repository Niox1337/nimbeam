use super::{blocks, changes, parts::*, task};
use crate::{
    app::{Ask, Kept, Remote},
    session::{Panel, Session, pieces},
};
use cpui::{Align, IconName, Response, Sizing, Ui, accesskit::Role};
use nimbeam_link::{Action, Change, Found, Query};
use nimbeam_locale::t;
use nimbeam_style::palettes::*;

pub fn show(ui: &mut Ui<'_>, app: &mut Remote) -> Option<Ask> {
    let (l, s) = (&app.look, &mut app.session);
    let mut ask = None;
    let Some(panel) = s.panel.clone() else {
        if ui.is_dialog_open("sheet") {
            ui.close_dialog("sheet")
        }
        return None;
    };
    if !ui.is_dialog_open("sheet") {
        ui.open_dialog("sheet")
    }
    let step_title;
    let title = match panel {
        Panel::Computers => t!("Computers"),
        Panel::Forget(_) => t!("Forget this computer?"),
        Panel::Search => t!("Search"),
        Panel::Usage => t!("Usage"),
        Panel::Projects => t!("Projects"),
        Panel::Menu => t!("Thread"),
        Panel::Rename => t!("Rename"),
        Panel::Stop(_) => t!("Stop this run?"),
        Panel::Queue(_) => t!("Waiting prompt"),
        Panel::Edit(_) => t!("Edit prompt"),
        Panel::Step(id) => {
            step_title = s
                .open
                .as_ref()
                .and_then(|o| blocks::step_title(&o.blocks, id))
                .map(|text| match text.split_once("  ") {
                    Some((kind, _)) => blocks::step_kind(kind),
                    None => text,
                })
                .unwrap_or(t!("Step"))
                .to_owned();
            &step_title
        }
        Panel::Discard(..) => t!("Discard this change?"),
        Panel::Remark(_) => t!("Remark"),
        Panel::Commit(_) => t!("Commit"),
        Panel::Project => t!("Project"),
        Panel::Folders => t!("Choose folder"),
        Panel::Spare => t!("Add agent"),
        Panel::Agent | Panel::Model => t!("Agent"),
        Panel::Access => t!("Access"),
        Panel::Workflow => t!("Workflow"),
    };
    let mut theme = ui.theme();
    theme.border = l.color(MIST);
    ui.with_theme(theme, |ui| {
        ui.drawer("sheet").w(WIDTH).children(|ui| {
            ui.key(&panel, |ui| {
                ui.column().w_fill().pb(l.keyboard).children(|ui| {
                    words(ui, l, title, TEXT, INK)
                        .font_semibold()
                        .w_fill()
                        .text_align(Align::Center)
                        .aria_role(Role::Heading)
                        .aria_label(title);
                    let height = (l.height - 128. * ui.theme().text_scale).max(ROW);
                    ui.scroll()
                        .w_fill()
                        .when(matches!(panel, Panel::Step(_)), |area| {
                            area.mx(-EDGE).px(EDGE)
                        })
                        .mt(SMALL)
                        .pt(SMALL)
                        .h(Sizing::Fit)
                        .max_h(height)
                        .children(|ui| {
                            ui.with_theme(field_theme(ui), |ui| {
                                ui.column()
                                    .w_fill()
                                    .disabled(s.pending.is_some())
                                    .children(|ui| match &panel {
                                        Panel::Computers | Panel::Forget(_) => {
                                            ask = computers(ui, l, s, &app.kept, &panel)
                                        }
                                        Panel::Usage => usage(ui, l, s),
                                        Panel::Projects => super::projects::show(ui, l, s),
                                        Panel::Search => search(ui, l, s, height),
                                        Panel::Project
                                        | Panel::Folders
                                        | Panel::Spare
                                        | Panel::Agent
                                        | Panel::Access
                                        | Panel::Workflow => task::choices(ui, l, s, &panel),
                                        _ => ask = thread(ui, l, s, &panel),
                                    })
                            });
                            if s.pending.is_some() {
                                ui.row()
                                    .w_fill()
                                    .min_h(TOUCH)
                                    .center()
                                    .children(|ui| ring(ui, l, None))
                            }
                            if s.note.as_ref().is_some_and(|n| !n.good) {
                                note(ui, l, s)
                            }
                        })
                })
            })
        });
    });
    if !ui.is_dialog_open("sheet") {
        s.close()
    }
    if s.panel.is_none() {
        ui.close_dialog("sheet")
    }
    ask
}

pub fn option(ui: &mut Ui<'_>, l: &Look, label: &str, selected: bool) -> bool {
    ui.column()
        .min_h(ROW)
        .w_fill()
        .pr(ICON + GAP)
        .py(SMALL)
        .justify_center()
        .children(|ui| {
            words(ui, l, label, TEXT, INK).w_fill();
            if selected {
                tick(ui, l);
            }
            described(ui, label, if selected { t!("Selected") } else { "" }).clicked()
        })
}

pub fn tick(ui: &mut Ui<'_>, l: &Look) {
    ui.row()
        .absolute()
        .right(0)
        .top(0)
        .bottom(0)
        .items_center()
        .children(|ui| {
            ui.icon(IconName::Check)
                .size(ICON)
                .text_color(l.color(ACCENT));
        });
}

pub fn menu_item(ui: &mut Ui<'_>, l: &Look, icon: IconName, label: &str) -> bool {
    ui.row()
        .w_fill()
        .min_h(ROW)
        .gap(GAP)
        .items_center()
        .children(|ui| {
            ui.icon(icon).size(ICON).text_color(l.color(SOFT));
            words(ui, l, label, TEXT, INK).w_fill();
            press(ui, label).clicked()
        })
}

fn confirm(ui: &mut Ui<'_>, l: &Look, detail: &str, label: &str, path: bool) -> bool {
    ui.column().w_fill().gap(PAD).children(|ui| {
        words(ui, l, detail, if path { CODE } else { TEXT }, SOFT)
            .when(path, |w| w.mono())
            .w_fill()
            .text_align(Align::Center);
        wide(ui, label, true, l.color(HOVER), l.color(FAULT))
    })
}
fn computers(
    ui: &mut Ui<'_>,
    l: &Look,
    s: &mut Session,
    kept: &[Kept],
    panel: &Panel,
) -> Option<Ask> {
    if let Panel::Forget(id) = panel {
        let k = kept.iter().find(|k| k.computer == *id)?;
        if confirm(ui, l, &k.name, t!("Forget"), false) {
            s.close();
            return Some(Ask::Forget(id.clone()));
        }
        return None;
    }
    for (i, k) in kept.iter().enumerate() {
        let mut ask = None;
        ui.row().w_fill().gap(GAP).items_center().children(|ui| {
            ui.icon(IconName::Monitor)
                .size(ICON)
                .text_color(l.color(SOFT));
            if option(ui, l, &k.name, i == 0) {
                s.close();
                ask = Some(Ask::Switch(k.computer.clone()))
            }
            if icon_button(
                ui,
                l,
                IconName::Unlink,
                &t!("Forget {name}", name = k.name),
                SOFT,
            )
            .clicked()
            {
                s.present(Panel::Forget(k.computer.clone()))
            }
        });
        if ask.is_some() {
            return ask;
        }
    }
    if menu_item(ui, l, IconName::Plus, t!("Add computer")) {
        s.close();
        return Some(Ask::Add);
    }
    None
}
fn usage(ui: &mut Ui<'_>, l: &Look, s: &Session) {
    if s.meters.is_empty() {
        words(ui, l, t!("No usage data"), TEXT, SOFT)
            .w_fill()
            .text_align(Align::Center);
    }
    for (i, m) in s.meters.iter().enumerate() {
        let top = if i == 0 { 0. } else { GROUP };
        ui.column().w_fill().pt(top).gap(GAP).children(|ui| {
            ui.row().w_fill().gap(GAP).items_center().children(|ui| {
                logo(ui, l, &m.logo, &m.agent, LOGO);
                words(ui, l, &m.agent, TEXT, INK).font_semibold().w_fill();
                if m.reading {
                    ring(ui, l, None)
                }
            });
            for v in &m.limits {
                ui.column().w_fill().gap(SMALL).children(|ui| {
                    ui.row().w_fill().gap(SMALL).children(|ui| {
                        words(ui, l, &v.name, CODE, INK).w_fill();
                        words(ui, l, &format!("{}%", v.used), CODE, SOFT).tabular_nums(true);
                    });
                    meter(ui, l, v.used, v.pace, ACCENT, &v.name);
                    if !v.reset.is_empty() {
                        words(ui, l, &v.reset, SUB, SOFT).w_fill();
                    }
                })
            }
            if !m.note.is_empty() {
                words(ui, l, &m.note, CODE, SOFT).w_fill();
            }
        })
    }
}
/// Puts the caret into the field of a sheet that has just opened.
pub(super) fn begin(ui: &mut Ui<'_>, field: &Response) {
    if ui.local_mut("begin", || true, std::mem::take) {
        ui.focus(field)
    }
}
fn search(ui: &mut Ui<'_>, l: &Look, s: &mut Session, room: f32) {
    let field = ui
        .text_input(&mut s.input)
        .placeholder(t!("Search threads"));
    let field = field.aria_label(t!("Search threads")).w_fill().response();
    begin(ui, &field);
    if field.changed() {
        s.query(Query::Threads(s.input.clone()))
    }
    let scale = ui.theme().text_scale;
    let excerpt = if scale > 1. { 2. * MONO } else { MONO };
    let slot = ((TITLE + SECOND + excerpt) * scale + GROUP + UNIT).ceil();
    let height = slot.min((room - PAD - ui.theme().control_height).max(ROW));
    ui.scroll()
        .w_fill()
        .h(height)
        .children(|ui| results(ui, l, s, height));
}

fn results(ui: &mut Ui<'_>, l: &Look, s: &mut Session, height: f32) {
    let mut open = None;
    let status = |ui: &mut Ui<'_>, text: &str| {
        ui.column().w_fill().min_h(height).center().children(|ui| {
            words(ui, l, text, CODE, SOFT)
                .w_fill()
                .text_align(Align::Center)
                .aria_role(Role::Status);
        })
    };
    match &s.found {
        Some(Found::Threads(hits)) if hits.is_empty() => status(ui, t!("No results")),
        Some(Found::Threads(hits)) => {
            for hit in hits {
                if ui
                    .column()
                    .w_fill()
                    .min_h(ROW)
                    .pl(LOGO + GAP)
                    .py(GAP)
                    .children(|ui| {
                        let top = GAP + ((TITLE + SECOND) * ui.theme().text_scale - LOGO) / 2.;
                        ui.column()
                            .absolute()
                            .top(top)
                            .left(0)
                            .children(|ui| logo(ui, l, &hit.logo, "", LOGO));
                        ui.column().w_fill().children(|ui| {
                            words(ui, l, &hit.title, TEXT, INK).w_fill().font_semibold();
                            words(ui, l, &hit.project, SUB, SOFT).w_fill();
                            if !hit.excerpt.is_empty() {
                                ui.column().w_fill().pt(UNIT).children(|ui| {
                                    words(ui, l, &hit.excerpt, CODE, SOFT).w_fill();
                                });
                            }
                        });
                        press(ui, &hit.title).clicked()
                    })
                {
                    open = Some(hit.thread)
                }
            }
        }
        Some(Found::Nothing(reason)) => status(ui, reason),
        _ if !s.input.is_empty() => status(ui, t!("Searching…")),
        _ => {}
    }
    if open.is_some() {
        s.show(open)
    }
}
fn field(ui: &mut Ui<'_>, s: &mut Session, hint: &str) {
    let field = ui.textarea(&mut s.input).multiline(2).max_rows(6);
    let field = field.aria_label(hint).placeholder(hint);
    let field = field.w_fill().response();
    begin(ui, &field)
}
fn thread(ui: &mut Ui<'_>, l: &Look, s: &mut Session, panel: &Panel) -> Option<Ask> {
    let thread = s.thread()?;
    let mut send = None;
    match panel {
        Panel::Menu => {
            let pinned = s.row(thread).is_some_and(|r| r.pinned);
            if menu_item(ui, l, IconName::Edit, t!("Rename")) {
                s.present(Panel::Rename)
            }
            let (icon, label) = if pinned {
                (IconName::PinOff, t!("Unpin"))
            } else {
                (IconName::Pin, t!("Pin"))
            };
            if menu_item(ui, l, icon, label) {
                send = Some(Action::Pin {
                    thread,
                    on: !pinned,
                })
            }
            if menu_item(ui, l, IconName::GitFork, t!("Fork")) {
                send = Some(Action::Fork { thread })
            }
            if menu_item(ui, l, IconName::Archive, t!("Archive")) {
                send = Some(Action::Archive { thread })
            }
        }
        Panel::Rename => {
            let ready = !s.input.trim().is_empty();
            let sent = ui.column().w_fill().gap(PAD).children(|ui| {
                let field = ui.text_input(&mut s.input).placeholder(t!("Title"));
                let field = field.aria_label(t!("Title")).w_fill().response();
                begin(ui, &field);
                action(ui, t!("Rename"), ready) || ready && field.submitted()
            });
            if sent {
                send = Some(Action::Rename {
                    thread,
                    title: s.input.clone(),
                })
            }
        }
        Panel::Stop(run) => {
            if confirm(ui, l, t!("The agent stops where it is"), t!("Stop"), false) {
                send = Some(Action::Stop {
                    thread,
                    run: run.clone(),
                })
            }
        }
        Panel::Step(id) => match &s.found {
            Some(Found::Step(detail)) => {
                let parts = pieces(detail);
                let title = blocks::step_title(&s.open.as_ref()?.blocks, *id);
                let title = title.and_then(|text| text.split("  ").next());
                return blocks::detail(ui, l, detail, &parts, title.unwrap_or_default())
                    .map(Ask::Link);
            }
            Some(Found::Nothing(reason)) => group(ui, l, reason),
            _ => group(ui, l, t!("Loading…")),
        },
        Panel::Queue(ticket) | Panel::Edit(ticket) => {
            let Some(w) = s.open.as_ref()?.queue.iter().find(|w| w.ticket == *ticket) else {
                s.close();
                return None;
            };
            let now = w.now;
            let mut change = None;
            if matches!(panel, Panel::Edit(_)) {
                let saved = ui.column().w_fill().gap(PAD).children(|ui| {
                    field(ui, s, t!("Prompt"));
                    action(ui, t!("Save"), !s.input.trim().is_empty())
                });
                if saved {
                    change = Some(Change::Text(s.input.clone()))
                }
            } else {
                if menu_item(ui, l, IconName::Edit, t!("Edit")) {
                    s.present(Panel::Edit(*ticket))
                }
                if now && menu_item(ui, l, IconName::Send, t!("Send now")) {
                    change = Some(Change::Now)
                }
                if menu_item(ui, l, IconName::Trash, t!("Remove")) {
                    change = Some(Change::Remove)
                }
            }
            send = change.map(|change| Action::Queue {
                thread,
                ticket: *ticket,
                change,
            })
        }
        Panel::Remark(quote) => {
            ui.column().w_fill().pb(PAD).children(|ui| {
                words(ui, l, quote, CODE, SOFT).mono().w_fill();
            });
            field(ui, s, t!("Remark"));
            let text = format!("{quote}\n\n{}", s.input.trim());
            let ready = !s.input.trim().is_empty();
            let actions = ui.row().w_fill().pt(PAD).gap(GAP);
            actions.items_stretch().children(|ui| {
                if button(ui, t!("Add to message"), false, ready).clicked() && ready {
                    let draft = &mut s.drafts.entry(Some(thread)).or_default().text;
                    if !draft.trim().is_empty() {
                        draft.push_str("\n\n")
                    }
                    draft.push_str(&text);
                    s.input.clear();
                    s.close();
                    s.tell(t!("Added"), true, ui.elapsed());
                    return;
                }
                if button(ui, t!("Send"), true, ready).clicked() && ready {
                    send = Some(Action::Send {
                        thread,
                        text,
                        files: vec![],
                    })
                }
            });
        }
        Panel::Commit(seen) | Panel::Discard(seen, ..) => {
            let c = s.open.as_ref()?.changes.as_ref()?;
            if !c.blocked.is_empty() {
                group(ui, l, &c.blocked)
            } else if c.seen != *seen {
                group(ui, l, t!("Changes updated. Review them again"))
            } else if let Panel::Discard(_, path, place) = panel {
                if confirm(ui, l, path, t!("Discard"), true) {
                    send = Some(Action::Discard {
                        thread,
                        seen: seen.clone(),
                        path: path.clone(),
                        place: place.clone(),
                    })
                }
            } else {
                ui.textarea(&mut s.input)
                    .multiline(2)
                    .max_rows(6)
                    .placeholder(t!("Commit message"))
                    .aria_label(t!("Commit message"))
                    .w_fill();
                group(ui, l, t!("Files to include"));
                for file in &c.files {
                    let included = !s.excluded.contains(&file.path);
                    if changes::file_row(ui, l, file, changes::FileRow::Included(included))
                        && !s.excluded.remove(&file.path)
                    {
                        s.excluded.insert(file.path.clone());
                    }
                }
                let paths: Vec<_> = c
                    .files
                    .iter()
                    .filter(|f| !s.excluded.contains(&f.path))
                    .map(|f| f.path.clone())
                    .collect();
                ui.row().w_fill().h(GAP).children(|_| {});
                if action(
                    ui,
                    &changes::count(paths.len()),
                    !paths.is_empty() && !s.input.trim().is_empty(),
                ) {
                    send = Some(Action::Commit {
                        thread,
                        seen: seen.clone(),
                        paths,
                        message: s.input.clone(),
                    })
                }
            }
        }
        _ => {}
    }
    if let Some(action) = send {
        s.pending = s.act(action)
    }
    None
}
