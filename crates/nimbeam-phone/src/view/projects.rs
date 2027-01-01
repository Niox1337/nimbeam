use super::{
    parts::*,
    sheets::{begin, menu_item},
};
use crate::session::Session;
use cpui::{IconName, Ui};
use nimbeam_link::{
    Action,
    ProjectChange::{self, *},
    ProjectInfo, RoadmapItem,
};
use nimbeam_locale::t;
use nimbeam_style::palettes::*;

pub fn show(ui: &mut Ui<'_>, l: &Look, s: &mut Session) {
    if s.project_edit.is_some() {
        return editor(ui, l, s);
    }
    let Some(projects) = &s.projects else {
        return centre(ui, l, t!("Loading…"));
    };
    if projects.is_empty() {
        return centre(ui, l, t!("No projects"));
    }
    let mut next = None;
    let mut chat = None;
    for p in projects {
        ui.key(&p.folder, |ui| {
            let open = s.expanded_projects.contains(&p.folder);
            let ticked = |r: &RoadmapItem| {
                r.done
                    != s.acts.iter().any(|a| {
                        matches!(
                            &a.action, Action::Project { folder, change: Tick(row) }
                            if folder == &p.folder && row == r
                        )
                    })
            };
            let done = p.roadmap.iter().filter(|r| ticked(r)).count();
            if header_row(ui, l, p, open, done) && !s.expanded_projects.remove(&p.folder) {
                s.expanded_projects.insert(p.folder.clone());
            }
            if !open {
                return;
            }
            let mut edit = |change| {
                next = Some(Action::Project {
                    folder: p.folder.clone(),
                    change,
                })
            };
            ui.column().w_fill().px(SMALL).pb(PAD).children(|ui| {
                ui.row().w_fill().items_center().children(|ui| {
                    words(ui, l, t!("Description"), SUB, SOFT)
                        .font_semibold()
                        .w_fill();
                    if icon_button(ui, l, IconName::Edit, t!("Edit description"), SOFT).clicked() {
                        edit(Description {
                            before: p.description.clone(),
                            text: p.description.clone(),
                        })
                    }
                });
                if !p.description.is_empty() {
                    words(ui, l, &p.description, TEXT, INK).w_fill();
                }
                group(ui, l, t!("Roadmap"));
                for row in &p.roadmap {
                    if let Some(change) = ui.key(&row.text, |ui| item(ui, l, row, ticked(row))) {
                        edit(change)
                    }
                }
                if menu_item(ui, l, IconName::Plus, t!("Add item")) {
                    edit(Add(String::new()))
                }
                group(ui, l, t!("Chats"));
                for c in &p.chats {
                    if menu_item(ui, l, IconName::ChevronRight, &c.title) {
                        chat = Some(c.thread)
                    }
                }
                if button(ui, t!("New task"), true, true).clicked() {
                    edit(Select)
                }
            });
        });
    }
    if let Some(id) = chat {
        s.show(Some(id))
    } else if let Some(Action::Project { folder, change }) = next {
        match change {
            Select if s.offer.projects.iter().any(|p| p.folder == folder) => {
                s.close();
                s.select(folder);
                s.new = true
            }
            Select => s.pending = s.act(Action::Project { folder, change }),
            Tick(_) | Remove(_) => {
                s.act(Action::Project { folder, change });
            }
            _ => s.project_edit = Some(Action::Project { folder, change }),
        }
    }
}

fn item(ui: &mut Ui<'_>, l: &Look, row: &RoadmapItem, on: bool) -> Option<ProjectChange> {
    let name = &row.text;
    let label = if on {
        t!("Mark incomplete")
    } else {
        t!("Mark complete")
    };
    ui.row().w_fill().items_center().children(|ui| {
        let tick = ui
            .row()
            .w_fill()
            .min_h(TOUCH)
            .items_center()
            .py(UNIT)
            .gap(GAP);
        if tick.children(|ui| {
            let tone = if on { ACCENT } else { SOFT };
            ui.row()
                .size(ICON, ICON)
                .rounded(6)
                .border(1, l.color(tone))
                .center()
                .children(|ui| {
                    if on {
                        ui.icon(IconName::Check)
                            .size(PAD)
                            .text_color(l.color(ACCENT));
                    }
                });
            words(ui, l, name, TEXT, if on { SOFT } else { INK }).w_fill();
            described(ui, name, label).clicked()
        }) {
            return Some(Tick(row.clone()));
        }
        if icon_button(ui, l, IconName::Edit, &t!("Edit {name}", name), SOFT).clicked() {
            return Some(Rename {
                row: row.clone(),
                text: name.clone(),
            });
        }
        icon_button(ui, l, IconName::Trash, &t!("Remove {name}", name), SOFT)
            .clicked()
            .then(|| Remove(row.clone()))
    })
}

fn header_row(ui: &mut Ui<'_>, l: &Look, p: &ProjectInfo, open: bool, done: usize) -> bool {
    let name = &p.name;
    let label = if open {
        t!("Collapse {name}", name)
    } else {
        t!("Expand {name}", name)
    };
    let progress = format!("{done}/{}", p.roadmap.len());
    let chats = match p.chats.len() {
        1 => t!("1 chat").into(),
        n => t!("{n} chats", n),
    };
    ui.row()
        .w_fill()
        .min_h(ROW)
        .gap(SMALL)
        .items_center()
        .children(|ui| {
            let arrow = if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            ui.icon(arrow).size(PAD).text_color(l.color(SOFT));
            ui.icon(if p.remote {
                IconName::Server
            } else {
                IconName::Folder
            })
            .size(ICON)
            .text_color(l.color(SOFT));
            words(ui, l, name, TEXT, INK).font_semibold().w_fill();
            if !p.roadmap.is_empty() {
                words(ui, l, &progress, SUB, ACCENT).tabular_nums(true);
            }
            words(ui, l, &chats, SUB, SOFT);
            described(ui, &label, &format!("{progress}, {chats}")).clicked()
        })
}

fn editor(ui: &mut Ui<'_>, l: &Look, s: &mut Session) {
    let Some(Action::Project { folder, change }) = &mut s.project_edit else {
        return;
    };
    let current = s.projects.iter().flatten().find(|p| p.folder == *folder);
    let description = matches!(change, Description { .. });
    let (hint, value, stale) = match change {
        Description { before, text } => (
            t!("Description"),
            text,
            current.is_none_or(|p| p.description != *before),
        ),
        Add(text) => (t!("Add item"), text, current.is_none()),
        Rename { row, text } => (
            t!("Rename"),
            text,
            current.is_none_or(|p| !p.roadmap.contains(row)),
        ),
        _ => return,
    };
    let (cancel, save) = ui.column().w_fill().gap(GAP).children(|ui| {
        words(ui, l, hint, TEXT, INK).font_semibold();
        let field = ui
            .textarea(value)
            .multiline(2)
            .max_rows(6)
            .aria_label(hint)
            .w_fill()
            .response();
        begin(ui, &field);
        if stale {
            words(ui, l, t!("This has changed. Check it again"), CODE, FAULT).w_fill();
            if let Some(p) = current {
                words(ui, l, &p.description, TEXT, SOFT).w_fill();
                for row in &p.roadmap {
                    words(ui, l, &row.text, TEXT, SOFT).w_fill();
                }
            }
        }
        let ready = !stale && (description || !value.trim().is_empty());
        ui.row().w_fill().gap(GAP).children(|ui| {
            let cancel = button(ui, t!("Cancel"), false, true).clicked();
            let save = button(ui, t!("Save"), true, ready).clicked() && ready;
            (cancel, save)
        })
    });
    if cancel {
        s.project_edit = None
    } else if save {
        s.pending = s.act(s.project_edit.clone().unwrap())
    }
}
