use super::{
    common::{BOX_PAD, multiline_box},
    search::thread_age,
    steps::fold_mark,
    theme::{Face, caption},
    thread_menu::{mark_name, thread_mark},
    widgets::*,
};
use crate::*;
use cpui::{Key, Shortcut, Ui};
use nimbeam_core::{Project, RoadmapRow};
use nimbeam_locale::{t, tr};

const INDENT: f32 = 20.;
const HEADER_GAP: f32 = 6.;
const ICON: f32 = 16.;
const FOLD: f32 = 10.;

fn header_height(look: &Look) -> f32 {
    look.spacing(48.).max(46.)
}

fn header_row<'u, 'a>(ui: &'u mut Ui<'a>, look: &Look) -> cpui::Container<'u, 'a> {
    menu_item(ui, look, false, 8.)
        .w_fill()
        .h(header_height(look))
        .gap(HEADER_GAP)
}

fn item_row<'u, 'a>(ui: &'u mut Ui<'a>, look: &Look) -> cpui::Container<'u, 'a> {
    let gap = (SQUARE_W - ICON) / 2.;
    menu_item(ui, look, false, INDENT + gap)
        .w_fill()
        .pr(8)
        .gap(gap)
        .h(MENU_H)
}

fn add_row(ui: &mut Ui<'_>, look: &Look, label: &str) -> cpui::Response {
    item_row(ui, look).children(|ui| {
        ui.row()
            .w(ICON)
            .center()
            .children(|ui| symbol(ui, look, "plus", 12., SOFT));
        menu_text(ui, look, label, INK, Face::Regular);
        action(ui, label, false, MENU_H)
    })
}

pub(super) fn project_icon(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    folder: &str,
    open: bool,
    draft: bool,
) {
    let image = if draft {
        s.pictures.image(PictureUse::ProjectDraft)
    } else {
        s.pictures.image(PictureUse::project(folder))
    };
    ui.row().size(ICON, ICON).center().children(|ui| {
        if let Some(image) = image {
            agent_mark(ui, Some(image), t!("Icon"), ICON);
        } else {
            let mark = if nimbeam_core::is_remote(folder) {
                "server"
            } else if open {
                "folder.open"
            } else {
                "folder"
            };
            symbol(ui, look, mark, 14., SOFT)
        }
    })
}

fn send(s: &State, folder: &str, msg: ProjectsMsg) {
    s.send(Msg::Project(ProjectMsg::Page(folder.into(), msg)))
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Line {
    Header,
    Section(ProjectPart),
    Description,
    Item(usize),
    Chat(usize),
    More,
    New,
}

fn project_lines(s: &State, groups: &[(String, Vec<usize>)]) -> Vec<(usize, Line)> {
    let mut lines = Vec::new();
    for (i, (folder, chats)) in groups.iter().enumerate() {
        let mut push = |line| lines.push((i, line));
        let open = |part| s.project.page.expanded(folder, part);
        push(Line::Header);
        if !open(ProjectPart::Card) {
            continue;
        }
        push(Line::Section(ProjectPart::Description));
        if open(ProjectPart::Description) {
            push(Line::Description);
        }
        push(Line::Section(ProjectPart::Roadmap));
        if open(ProjectPart::Roadmap) {
            let count = s.settings.project(folder).map_or(0, |p| p.roadmap.len());
            for k in 0..=count {
                push(Line::Item(k));
            }
        }
        push(Line::Section(ProjectPart::Chats));
        if open(ProjectPart::Chats) {
            for (k, &chat) in chats.iter().enumerate() {
                if k == 8 && !open(ProjectPart::All) {
                    push(Line::More);
                    break;
                }
                push(Line::Chat(chat));
            }
            push(Line::New);
        }
    }
    lines
}

pub(super) fn rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut stamp = DefaultHasher::new();
    for t in &s.stage.threads {
        (
            t.id,
            t.home(),
            t.pinned,
            t.inbox.place == nimbeam_core::Place::Active,
        )
            .hash(&mut stamp);
    }
    let mut sizes = DefaultHasher::new();
    for p in &s.settings.projects {
        (&p.folder, p.hidden).hash(&mut stamp);
        p.roadmap.len().hash(&mut sizes);
    }
    s.held
        .as_ref()
        .map(|h| (&h.ids, h.heads.all()))
        .hash(&mut stamp);
    let groups = ui.local(("project_chats", stamp.finish()), || {
        std::sync::Arc::new(s.project_chats())
    });
    let layout = (stamp.finish(), sizes.finish(), s.project.page.revision);
    let lines = ui.local(("project_lines", layout), || {
        std::sync::Arc::new(project_lines(s, &groups))
    });
    let mut focus = ui.local_mut("roadmap_move", || None::<(usize, bool)>, Option::take);
    if s.focus == Some(Focus::Menu("roadmap"))
        && let Some(edit) = &s.project.page.edit
    {
        let count = s
            .settings
            .project(&edit.folder)
            .map_or(0, |p| p.roadmap.len());
        focus = lines
            .iter()
            .position(|&(g, line)| line == Line::Item(count) && groups[g].0 == edit.folder)
            .map(|at| (at, true));
    }
    let mut moved = None;
    let list = ui
        .list(lines.len() + 1)
        .fill()
        .estimated_row_height(if s.project.page.toggled.is_empty() {
            header_height(look)
        } else {
            MENU_H
        })
        .row_key(|i| lines.get(i).map(|&(g, line)| (groups[g].0.as_str(), line)))
        .show(|ui, i| {
            let Some(&(g, line)) = lines.get(i) else {
                add_project(ui, s, look, groups.is_empty());
                return;
            };
            let (folder, chats) = &groups[g];
            let empty = Project::default();
            let project = || s.settings.project(folder).unwrap_or(&empty);
            let open = |part| s.project.page.expanded(folder, part);
            let last = lines.get(i + 1).is_none_or(|&(next, _)| next != g);
            let bottom = if last && line != Line::Header {
                look.spacing(12.)
            } else {
                match line {
                    Line::Header if open(ProjectPart::Card) => look.spacing(4.),
                    Line::Item(_) if matches!(lines.get(i + 1), Some((_, Line::Section(_)))) => {
                        look.spacing(8.)
                    }
                    _ => 0.,
                }
            };
            ui.column()
                .w_fill()
                .pr(8)
                .pb(bottom)
                .children(|ui| match line {
                    Line::Header => header(
                        ui,
                        s,
                        look,
                        folder,
                        project(),
                        chats,
                        open(ProjectPart::Card),
                    ),
                    Line::Section(part) => {
                        let name = match part {
                            ProjectPart::Description => t!("Description"),
                            ProjectPart::Roadmap => t!("Roadmap"),
                            ProjectPart::Chats => t!("Chats"),
                            _ => unreachable!(),
                        };
                        let expanded = open(part);
                        let r = item_row(ui, look).children(|ui| {
                            ui.row()
                                .w(ICON)
                                .center()
                                .children(|ui| symbol(ui, look, fold_mark(expanded), FOLD, SOFT));
                            caption(ui, look, name, 12., Face::Semibold, SOFT).w_fill();
                            action(ui, &fold_label(expanded, name), false, MENU_H)
                        });
                        if fold_pressed(ui, &r, expanded) {
                            send(s, folder, ProjectsMsg::Toggle(part))
                        }
                    }
                    Line::Description => description(ui, s, look, folder, project()),
                    Line::Item(k) => {
                        let rows = &project().roadmap;
                        let adding = k == rows.len();
                        if !adding || s.project.page.editing(folder, Some("")).is_some() {
                            let target = focus.filter(|&(at, _)| at == i).map(|(_, field)| field);
                            if target.is_some() {
                                focus = None;
                            }
                            if let Some((at, field)) =
                                roadmap_item(ui, s, look, folder, rows, k, target)
                            {
                                moved = Some((i - k + at, field));
                            }
                        }
                        if adding
                            && let Some((path, items)) = &s.project.page.skipped
                            && path == folder
                        {
                            ui.row()
                                .w_fill()
                                .pl(INDENT + SQUARE_W)
                                .pb(4)
                                .children(|ui| {
                                    super::theme::ink(
                                        ui,
                                        look,
                                        &t!("Already on the roadmap: {items}", items),
                                        12.,
                                        Face::Regular,
                                        FAULT,
                                        false,
                                    )
                                    .w_fill();
                                });
                        }
                        if adding && add_row(ui, look, t!("Add item")).clicked() {
                            send(s, folder, ProjectsMsg::Add)
                        }
                    }
                    Line::Chat(k) => chat(ui, s, look, k),
                    Line::More => {
                        let r = item_row(ui, look).children(|ui| {
                            ui.row()
                                .w(ICON)
                                .center()
                                .children(|ui| symbol(ui, look, "chevron.down", 12., SOFT));
                            menu_text(ui, look, t!("Show all"), SOFT, Face::Regular);
                            action(ui, t!("Show all"), false, MENU_H)
                        });
                        if r.clicked() {
                            send(s, folder, ProjectsMsg::Toggle(ProjectPart::All))
                        }
                    }
                    Line::New => {
                        let add = add_row(ui, look, t!("New thread"));
                        on(s, add, || Msg::Timeline(TimelineMsg::Start(folder.into())))
                    }
                })
        });
    if let Some((at, field)) = moved.or(focus)
        && matches!(lines.get(at), Some((_, Line::Item(_))))
    {
        ui.scroll_to_row(&list, at);
        ui.local_mut("roadmap_move", || None, |next| *next = Some((at, field)));
    }
    if let Some((folder, at)) = &s.project.page.menu {
        project_menu(ui, s, look, folder, *at)
    }
}

fn add_project(ui: &mut Ui<'_>, s: &State, look: &Look, empty: bool) {
    let column = ui.column().w_fill().pr(8).gap(look.spacing(12.));
    column.children(|ui| {
        if empty {
            ui.row()
                .w_fill()
                .pl(INDENT + SQUARE_W)
                .pt(look.spacing(12.))
                .children(|ui| {
                    super::theme::ink(
                        ui,
                        look,
                        t!("Choose a folder on this computer or over SSH."),
                        13.,
                        Face::Regular,
                        SOFT,
                        false,
                    )
                    .w_fill();
                });
        }
        header_row(ui, look).children(|ui| {
            let label = t!("Add project");
            let add = action(ui, label, false, header_height(look));
            on(s, add, || Msg::Folder);
            ui.row()
                .w(symbol_box(fold_mark(false), FOLD))
                .children(|_| {});
            ui.row()
                .w(ICON)
                .center()
                .children(|ui| symbol(ui, look, "plus", 12., SOFT));
            menu_text(ui, look, label, INK, Face::Regular);
            let host = icon_button(ui, look, "server", tr(FAR_FOLDER));
            on(s, host, || Msg::Host(HostMsg::Open))
        })
    })
}

fn fold_pressed(ui: &mut Ui<'_>, r: &cpui::Response, open: bool) -> bool {
    r.clicked() || ui.key_pressed_on(r, if open { Key::Left } else { Key::Right })
}

fn project_menu(ui: &mut Ui<'_>, s: &State, look: &Look, folder: &str, at: cpui::Rect) {
    let project = s.settings.project(folder);
    let running = s.project_running(folder);
    let start = running
        || !is_cut_off(folder)
            && project.is_some_and(|p| p.start.iter().any(|line| !line.trim().is_empty()));
    let page = |msg| Msg::Project(ProjectMsg::Page(folder.into(), msg));
    let forget = page(ProjectsMsg::Forget);
    let remove = if project.is_some_and(Project::is_empty) {
        forget
    } else {
        let title = t!(
            "Remove {name} from Projects? The folder and threads will stay.",
            name = project_name(&s.settings, folder)
        );
        Msg::Preference(Preference::Remove(title, Box::new(forget)))
    };
    menu_at(ui, s, look, at, super::menus::CHOICE_W, |ui| {
        let mut items = Vec::new();
        for (icon, label, enabled, msg) in [
            (
                if running { "terminal" } else { "play.fill" },
                if running {
                    t!("Running")
                } else {
                    t!("Start project")
                },
                start,
                page(ProjectsMsg::Start),
            ),
            (
                "gearshape",
                t!("Settings"),
                true,
                Msg::Project(ProjectMsg::Open(folder.into())),
            ),
            (
                "trash",
                t!("Remove project"),
                s.can_forget_project(folder),
                remove,
            ),
            (
                "plus",
                t!("New thread"),
                true,
                Msg::Timeline(TimelineMsg::Start(folder.into())),
            ),
        ] {
            if icon == "plus" {
                menu_rule(ui, look);
            }
            let tone = if !enabled {
                FAINT
            } else if icon == "trash" {
                FAULT
            } else {
                INK
            };
            let r = menu_row(ui, look, false).disabled(!enabled).children(|ui| {
                menu_mark(ui, look, icon, if tone == INK { SOFT } else { tone });
                menu_text(ui, look, label, tone, Face::Regular);
                action(ui, label, false, MENU_H)
            });
            if enabled {
                items.push(r);
            }
            if enabled && r.clicked() {
                s.send(Msg::Dismiss);
                s.send(msg)
            }
        }
        if let Some(r) = items.first() {
            claim(ui, s, r, Focus::Menu("project_actions"))
        }
        super::project::menu_arrows(ui, s, &items)
    })
}

fn fold_label(open: bool, name: &str) -> String {
    if open {
        t!("Collapse {name}", name)
    } else {
        t!("Expand {name}", name)
    }
}

fn count_button(
    ui: &mut Ui<'_>,
    look: &Look,
    icon: &str,
    text: &str,
    label: &str,
) -> cpui::Response {
    let r = menu_item(ui, look, false, 4.)
        .w_fill()
        .justify_end()
        .h(24)
        .gap(4)
        .children(|ui| {
            symbol(ui, look, icon, 12., SOFT);
            digits(ui, look, text, 12., Face::Regular, SOFT);
            action(ui, label, false, 24.)
        });
    hint_label(ui, look, &r, label, "");
    r
}

fn header(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    folder: &str,
    p: &Project,
    chats: &[usize],
    open: bool,
) {
    let name = project_name(&s.settings, folder);
    let height = header_height(look);
    let running = s.project_running(folder);
    let (r, area) = header_row(ui, look).children_with_response(|ui| {
        let head = action(ui, &fold_label(open, &name), false, height);
        let path = nimbeam_core::shown_folder(folder);
        hint_label(ui, look, &head, &path, "");
        if fold_pressed(ui, &head, open) {
            send(s, folder, ProjectsMsg::Toggle(ProjectPart::Card))
        }
        symbol(ui, look, fold_mark(open), FOLD, FAINT);
        project_icon(ui, s, look, folder, open, false);
        let total = p.roadmap.len();
        let mut next = None;
        let mut done = 0;
        for row in &p.roadmap {
            if row.done {
                done += 1;
            } else if next.is_none() {
                next = Some(row.text.as_str());
            }
        }
        let latest = chats.first().map(|&i| &s.stage.threads[i]);
        let detail = if open {
            path.as_ref()
        } else {
            next.or_else(|| p.description.lines().next().filter(|line| !line.is_empty()))
                .or_else(|| latest.map(|t| t.title.as_str()))
                .unwrap_or(&path)
        };
        ui.column().w_fill().children(|ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                caption(ui, look, &name, 13., Face::Semibold, INK).w_fill();
                ui.row().size(68, 24).children(|ui| {
                    if total > 0 {
                        let expanded =
                            open && s.project.page.expanded(folder, ProjectPart::Roadmap);
                        let label = fold_label(expanded, &t!("Roadmap of {name}", name));
                        let progress = format!("{done}/{total}");
                        let r = count_button(ui, look, "checklist", &progress, &label);
                        if r.clicked() {
                            send(s, folder, ProjectsMsg::Toggle(ProjectPart::Roadmap))
                        }
                    }
                });

                ui.row().size(50, 24).children(|ui| {
                    if let Some(t) = latest {
                        let label = t!("Open latest chat, {title}", title = t.title);
                        let r =
                            count_button(ui, look, "text.bubble", &chats.len().to_string(), &label);
                        on(s, r, || Msg::Open(t.id));
                    }
                });
            });
            ui.row()
                .w_fill()
                .items_center()
                .pr(4)
                .gap(8)
                .children(|ui| {
                    caption(ui, look, detail, 12., Face::Regular, SOFT).w_fill();
                    if let Some(t) = latest {
                        digits(
                            ui,
                            look,
                            &thread_age(s.now_ms, t.id),
                            12.,
                            Face::Regular,
                            SOFT,
                        );
                    }
                });
        });
        if running || p.start.iter().any(|line| !line.trim().is_empty()) {
            let offline = is_cut_off(folder);
            let (label, tone) = if offline {
                (t!("No connection"), FAINT)
            } else if running {
                (t!("Running"), ACCENT)
            } else {
                (t!("Start project"), SOFT)
            };
            let r = toggle(
                ui,
                look,
                if running { "terminal" } else { "play.fill" },
                label,
                running,
                tone,
            );
            if r.clicked() {
                send(s, folder, ProjectsMsg::Start)
            }
        } else {
            ui.row().w(SQUARE_W).children(|_| {});
        }
        let r = icon_button(ui, look, "gearshape", &t!("Settings of {name}", name));
        on(s, r, || Msg::Project(ProjectMsg::Open(folder.into())));
        head
    });
    if area.secondary_clicked()
        || r.secondary_clicked()
        || r.focused()
            && (open && pressed(ui, s, "menu_expand")
                || ui.shortcut_pressed(Shortcut::new(Key::F10).shift()))
    {
        send(s, folder, ProjectsMsg::Menu(r.rect()))
    }
}

fn description(ui: &mut Ui<'_>, s: &State, look: &Look, folder: &str, p: &Project) {
    let edit = s.project.page.editing(folder, None);
    let text = edit.map_or(&p.description, |e| &e.text);
    let escape = ui.local("editing", || false) && ui.take_key(Key::Escape);
    let r = ui
        .row()
        .w_fill()
        .pl(INDENT + SQUARE_W - BOX_PAD)
        .pr(8)
        .pb(8)
        .children(|ui| {
            multiline_box(
                ui,
                look,
                (t!("Description"), t!("Add a description")),
                text,
                1,
                |own| send(s, folder, ProjectsMsg::Type(None, own)),
            )
        });
    if finish_field(ui, &r, escape) {
        send(s, folder, ProjectsMsg::Save(None))
    }
}

fn finish_field(ui: &mut Ui<'_>, r: &cpui::Response, escape: bool) -> bool {
    ui.local_mut(
        "editing",
        || false,
        |active| *active = r.focused() && !escape,
    );
    if escape {
        ui.clear_focus();
        return true;
    }
    r.lost_focus()
}

struct Dragged(String, String);

fn roadmap_item(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    folder: &str,
    rows: &[RoadmapRow],
    i: usize,
    focus: Option<bool>,
) -> Option<(usize, bool)> {
    let metrics = ui
        .font_system()
        .metrics(look.font(13., Face::Regular, false));
    let line_height = (metrics.ascent + metrics.descent).ceil();
    let height = look.spacing(MENU_H).max(SQUARE_H);
    let mut moved = None;
    let new = RoadmapRow::default();
    let row = rows.get(i).unwrap_or(&new);
    let edit = s.project.page.editing(folder, Some(&row.text));
    let text = edit.map_or(&row.text, |e| &e.text);
    ui.key(i, |ui| {
        let line = ui
            .row()
            .w_fill()
            .items_start()
            .pl(INDENT)
            .py((height - SQUARE_H) / 2.)
            .rounded(look.radius(7.))
            .hover(|st| st.bg(look.color(HOVER)));
        let (held, target) = line.children_with_response(|ui| {
            let editing = ui.local("editing", || false) && ui.input().preedit.is_empty();
            let escape = editing && ui.take_key(Key::Escape);
            let enter = editing && ui.take_key(Key::Enter);
            let n = i + 1;
            let label = t!("Roadmap item {n}", n);
            let name = if text.is_empty() { &label } else { text };
            if check_box(ui, look, name, row.done).changed() {
                send(s, folder, ProjectsMsg::Tick(row.text.clone()))
            }
            let r = ui
                .row()
                .w_fill()
                .ml(-4)
                .px(4)
                .py((SQUARE_H - line_height).max(0.) / 2.)
                .rounded(look.radius(4.))
                .focus_within(|st| st.ring(1, look.color(ACCENT)))
                .children(|ui| {
                    let mut own = text.clone();
                    let theme = cpui::Theme {
                        foreground: look.color(if row.done { SOFT } else { INK }),
                        ..ui.theme()
                    };
                    let r = ui.with_theme(theme, |ui| {
                        ui.textarea(&mut own)
                            .multiline(1)
                            .max_rows(u32::MAX)
                            .unframed()
                            .placeholder(&label)
                            .aria_label(&label)
                            .w_fill()
                            .response()
                    });
                    still(ui, &r);
                    if own != *text && !ui.key_pressed_on(&r, Key::Enter) {
                        send(s, folder, ProjectsMsg::Type(Some(row.text.clone()), own))
                    }
                    if enter || ui.key_pressed_on(&r, Key::Enter) {
                        send(s, folder, ProjectsMsg::Enter(row.text.clone()))
                    }
                    r
                });
            if row.text.is_empty() && focus.is_none() {
                claim(ui, s, &r, Focus::Menu("roadmap"))
            }
            let held = reveal_actions(ui, r.hovered() || r.focused()).children(|ui| {
                let name = nimbeam_core::headline(name, 60);
                let keys = if cfg!(target_os = "macos") {
                    "⌥↑ / ⌥↓"
                } else {
                    "Alt+↑ / Alt+↓"
                };
                let handle = square_hint(
                    ui,
                    look,
                    &t!("Move {name}", name),
                    false,
                    t!("Move"),
                    keys,
                    |ui| {
                        ui.column().gap(2).children(|ui| {
                            for _ in 0..3 {
                                ui.row().size(12, 1).bg(look.color(FAINT)).children(|_| {});
                            }
                        })
                    },
                );
                if let Some(field) = focus {
                    ui.focus(if field { &r } else { &handle });
                }
                let held = ui.drag_source(&handle, || Dragged(folder.into(), row.text.clone()));
                if handle.focused() || r.focused() {
                    for (key, at, after) in [
                        (Key::Up, i.wrapping_sub(1), false),
                        (Key::Down, i + 1, true),
                    ] {
                        if let Some(target) = rows.get(at)
                            && ui.shortcut_pressed(Shortcut::new(key).alt())
                        {
                            moved = Some((at, r.focused()));
                            send(
                                s,
                                folder,
                                ProjectsMsg::Move(row.text.clone(), target.text.clone(), after),
                            )
                        }
                    }
                }

                let remove = square_hint(
                    ui,
                    look,
                    &t!("Remove {name}", name),
                    false,
                    t!("Remove"),
                    "",
                    |ui| symbol(ui, look, "xmark", BUTTON_ICON, SOFT),
                );
                if remove.clicked() {
                    send(s, folder, ProjectsMsg::Remove(row.text.clone()))
                }
                held
            });
            if finish_field(ui, &r, escape) {
                let msg = if escape {
                    ProjectsMsg::Cancel(row.text.clone())
                } else {
                    ProjectsMsg::Save(Some(row.text.clone()))
                };
                send(s, folder, msg)
            }
            held
        });
        if let Some((Dragged(path, text), after)) = landing(ui, look, &target, held, false)
            && path == folder
        {
            ui.clear_focus();
            send(s, folder, ProjectsMsg::Move(text, row.text.clone(), after))
        }
    });
    if s.project.page.duplicate(folder, &row.text) {
        caption(
            ui,
            look,
            t!("Not saved. This item is already on the roadmap."),
            12.,
            Face::Regular,
            FAULT,
        )
        .w_fill();
    }
    moved
}

fn chat(ui: &mut Ui<'_>, s: &State, look: &Look, i: usize) {
    let thread = &s.stage.threads[i];
    let id = thread.id;
    let busy = s.stage.busy(id) || s.project.preparing(id);
    let cues = !thread.cues.is_empty();
    let status = mark_name(s, id, busy, cues);
    let age = thread_age(s.now_ms, id);
    ui.key(id, |ui| {
        let r = item_row(ui, look).children(|ui| {
            face(ui, s, look, thread.conductor, ICON);
            caption(ui, look, &thread.title, 13., Face::Regular, INK).w_fill();
            thread_mark(ui, s, look, id, busy, cues);
            digits(ui, look, &age, 12., Face::Regular, FAINT);
            action(
                ui,
                &format!("{} {status} {age}", thread.title),
                false,
                MENU_H,
            )
        });
        on(s, r, || Msg::Open(id))
    })
}

pub(super) fn console(ui: &mut Ui<'_>, s: &mut State, scene: &mut Scene) {
    let Some(terminals) = &mut scene.terminals else {
        return;
    };
    let Some(id) = s.visible_console() else {
        return;
    };
    if !terminals.is_open(id) && terminals.group(id).is_some() {
        terminals.open(id, Default::default())
    }
    let action = super::terminal::panel(ui, &scene.look, terminals, id, BAR_H, None);
    if !terminals.is_open(id) {
        if id == crate::terminal::INSTALLERS {
            s.page.installs = false
        } else {
            s.project.page.console = None
        }
        ui.request_repaint()
    }
    super::window::terminal_links(s, action)
}

#[test]
fn project_controls_fit_and_removal_keeps_threads() {
    use crate::shots::{sample, window_of};
    use cpui_test::Role::{Button, MultilineTextInput};

    let mut s = sample();
    s.show_section(Section::Projects);
    let name = "Parser and command line tools for the language server ".repeat(5);
    let item = "x".repeat(300);
    let folder = "/work/parser";
    s.settings.projects.push(Project {
        name: name.clone(),
        folder: folder.into(),
        roadmap: vec![
            RoadmapRow {
                text: item.clone(),
                done: true,
            },
            RoadmapRow {
                text: "Build".into(),
                done: false,
            },
        ],
        start: vec!["make".into()],
        ..Default::default()
    });
    s.add_project(folder.into());
    let mut h = window_of(s, 800., 720.);
    h.advance(std::time::Duration::from_millis(300));
    let header = h.get(Button, &format!("Collapse {name}")).rect();
    for part in ["Description", "Roadmap"] {
        h.click(Button, &format!("Expand {part}"));
        h.frame();
    }
    let gear = h.get(Button, &format!("Settings of {name}")).rect();
    let row = h.get(MultilineTextInput, "Roadmap item 1").rect();
    assert!(row.h > h.get(MultilineTextInput, "Roadmap item 2").rect().h);
    let move_item = format!("Move {}", nimbeam_core::headline(&item, 60));
    let grip = h.get(Button, &move_item).rect();
    assert!(gear.x + gear.w <= 800. && row.x + row.w <= grip.x + 0.5 && grip.x + grip.w <= 800.);
    h.click(Button, &move_item);
    h.shortcut(Shortcut::new(Key::Down).alt());
    h.frame();
    assert_eq!(h.app.s.settings.projects[0].roadmap[1].text, item);
    h.shortcut(Shortcut::new(Key::Up).alt());
    h.frame();
    assert_eq!(h.app.s.settings.projects[0].roadmap[0].text, item);
    let from = h.get(Button, &move_item).center();
    let to = h.get(Button, "Move Build").center();
    h.drag_at(from, (to.0, to.1 + 8.));
    h.frame();
    assert_eq!(h.app.s.settings.projects[0].roadmap[1].text, item);
    h.click(MultilineTextInput, "Description");
    h.type_text("Old");
    h.frame();
    keep_project_edit(&mut h.app.s, 1, false);
    let due = h.app.s.project.page.due_ns;
    keep_project_edit(&mut h.app.s, due, false);
    assert_eq!(h.app.s.settings.projects[0].description, "Old");
    h.app.s.settings.projects[0].description = "New".into();
    h.frame();
    h.type_text("!");
    h.frame();
    keep_project_edit(&mut h.app.s, 0, true);
    assert_eq!(h.app.s.settings.projects[0].description, "New!");

    h.click(MultilineTextInput, "Roadmap item 1");
    h.key(Key::End);
    h.type_text(" now");
    h.frame();
    keep_project_edit(&mut h.app.s, 1, false);
    let due = h.app.s.project.page.due_ns;
    keep_project_edit(&mut h.app.s, due, false);
    assert_eq!(h.app.s.settings.projects[0].roadmap[0].text, "Build now");
    h.app.s.settings.projects[0].roadmap[0].text = "Test soon".into();
    h.frame();
    h.get(Button, "Move Test soon");
    h.type_text("!");
    h.frame();
    keep_project_edit(&mut h.app.s, 0, true);
    assert_eq!(h.app.s.settings.projects[0].roadmap[0].text, "Test soon!");

    let saved = h.app.s.settings.project(folder).unwrap().clone();
    h.secondary_click_at((header.x + 75., header.y + 16.));
    h.frame();
    h.click(Button, "Remove project");
    h.frame();
    assert!(h.app.s.settings.project(folder).is_some());
    h.click(Button, "Remove");
    h.frame();
    assert!(h.app.s.settings.project(folder).is_none());
    assert_eq!(h.app.s.stage.threads.len(), 3);
    assert!(h.app.s.project_chats().is_empty());
    assert!(h.find(Button, "Expand parser").is_none());
    assert!(!h.app.s.can_forget_project(folder));
    let s = &mut h.app.s;
    s.update(Msg::Timeline(TimelineMsg::Start(folder.into())));
    assert_eq!(s.settings.project(folder), Some(&saved));
    assert_eq!(s.project_chats()[0].1.len(), 3);
    update_projects(s, folder.into(), ProjectsMsg::Forget);
    s.add_project(folder.into());
    assert_eq!(s.settings.project(folder), Some(&saved));
}

#[test]
fn roadmap_skips_duplicates_without_joining_lines() {
    use crate::shots::{sample, window_of};
    use cpui_test::Role::{Button, MultilineTextInput};

    let mut s = sample();
    let folder = "/work/parser";
    s.show_section(Section::Projects);
    s.add_project(folder.into());
    update_projects(
        &mut s,
        folder.into(),
        ProjectsMsg::Toggle(ProjectPart::Roadmap),
    );
    let mut h = window_of(s, 760., 480.);
    h.click(Button, "Add item");
    h.frame();
    h.ctx.input.push_paste("Review footer\r\nReview forms");
    h.key(Key::Enter);
    h.frame();
    h.ctx
        .input
        .push_paste("Review images\r\nReview footer\nReview translations");
    h.frame();
    h.frame();
    let rows = &h.app.s.settings.projects[0].roadmap;
    let names: Vec<_> = rows.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(
        names,
        [
            "Review footer",
            "Review forms",
            "Review images",
            "Review translations"
        ]
    );
    assert_eq!(
        h.app.s.project.page.skipped.as_ref().unwrap().1,
        "Review footer"
    );
    h.click(Button, "Add item");
    h.frame();
    for text in ["Review layout", "Review forms", "Review checkout"] {
        h.type_text(text);
        h.key(Key::Enter);
        h.frame();
    }
    let rows = &h.app.s.settings.projects[0].roadmap;
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[4].text, "Review layout");
    assert_eq!(rows[5].text, "Review checkout");
    assert_eq!(
        h.app.s.project.page.skipped.as_ref().unwrap().1,
        "Review forms"
    );
    h.click(MultilineTextInput, "Roadmap item 1");
    h.key(Key::SelectAll);
    h.type_text("Review forms");
    h.key(Key::Enter);
    h.frame();
    assert!(h.app.s.project.page.duplicate(folder, "Review footer"));
    assert_eq!(
        h.focused().unwrap().id,
        h.get(MultilineTextInput, "Roadmap item 1").id
    );
    h.key(Key::Escape);
    h.frame();
    assert!(h.app.s.projects_open());
    assert!(!h.app.s.project.page.duplicate(folder, "Review footer"));
}
