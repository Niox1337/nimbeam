use super::{
    parts::*,
    sheets::{menu_item, option, tick},
};
use crate::{
    app::{Ask, Remote},
    session::{Panel, Session, levels, model},
};
use cpui::{IconName, Sizing, Ui};
use nimbeam_link::{Action, Mode, Offer, Query, Setup};
use nimbeam_locale::t;
use nimbeam_style::palettes::*;

pub fn mode(mode: Mode, auto_edit: bool) -> &'static str {
    match mode {
        Mode::ReadOnly => t!("Read only"),
        Mode::Ask if auto_edit => t!("Auto-edit"),
        Mode::Ask => t!("Ask"),
        Mode::Auto => t!("Auto"),
        Mode::Bypass => t!("Bypass"),
    }
}
fn description(mode: Mode, auto_edit: bool) -> &'static str {
    match mode {
        Mode::ReadOnly => t!("Read files without making changes"),
        Mode::Ask if auto_edit => t!("Accepts edits. Other tools may need approval."),
        Mode::Ask => t!("Ask before actions that need approval"),
        Mode::Auto => t!("Approve routine actions automatically"),
        Mode::Bypass => t!("Runs without approval"),
    }
}
fn setting(
    ui: &mut Ui<'_>,
    l: &Look,
    title: &str,
    value: &str,
    icon: IconName,
    colour: Tone,
    agent: Option<&str>,
) -> bool {
    let scale = ui.theme().text_scale;
    let font = cpui::Font::ui(TEXT * scale);
    let large = scale > 1.3
        || ui.font_system().measure(font, title)
            + ui.font_system().measure(font, value)
            + ICON
            + PAD
            + GAP * 2.
            + SMALL
            > ui.available_width();
    ui.row()
        .w_fill()
        .min_h(SETTING)
        .py(SMALL)
        .gap(GAP)
        .items_center()
        .children(|ui| {
            ui.row().size(ICON, ICON).center().children(|ui| {
                if let Some(mark) = agent {
                    logo(ui, l, mark, value, EDGE)
                } else if colour == BYPASS {
                    shield(ui, l, true, colour, EDGE)
                } else {
                    ui.icon(icon).size(EDGE).text_color(l.color(colour));
                }
            });
            let row = if large {
                ui.column()
            } else {
                ui.row().gap(SMALL).items_center()
            };
            row.w_fill().children(|ui| {
                words(ui, l, title, TEXT, INK);
                words(ui, l, value, if large { SUB } else { TEXT }, colour)
                    .w_fill()
                    .when(!large, |w| w.text_align(cpui::Align::End));
            });
            ui.icon(IconName::ChevronRight)
                .size(PAD)
                .text_color(l.color(SOFT));
            press(ui, title).clicked()
        })
}
fn divider(ui: &mut Ui<'_>, l: &Look) {
    ui.row().w_fill().h(1).bg(l.color(LINE)).children(|_| {})
}
fn settings(ui: &mut Ui<'_>, l: &Look, s: &mut Session) {
    let setup = &s.task.setup;
    let project = s.offer.projects.iter().find(|p| p.folder == setup.folder);
    let up = s.up();
    let mut panel = None;
    ui.column()
        .w_fill()
        .disabled(!up)
        .px(PAD)
        .py(UNIT)
        .rounded(ROUND)
        .bg(l.color(MIST))
        .children(|ui| {
            let name = project.map_or(t!("Choose"), |p| &p.name);
            if setting(ui, l, t!("Project"), name, IconName::Folder, SOFT, None) {
                panel = Some(if s.offer.projects.is_empty() {
                    Panel::Folders
                } else {
                    Panel::Project
                })
            }
            if s.offer.agents.is_empty() {
                divider(ui, l);
                if setting(ui, l, t!("Agent"), t!("Add"), IconName::Plus, SOFT, None) {
                    panel = Some(Panel::Spare)
                }
            }
            if project.is_none() || s.offer.agents.is_empty() {
                return;
            }
            divider(ui, l);
            let (mark, label) = model(&s.offer, setup, true);
            if setting(ui, l, t!("Agent"), &label, IconName::More, SOFT, Some(mark)) {
                panel = Some(Panel::Agent)
            }
            divider(ui, l);
            let tone = if setup.mode == Mode::Bypass {
                BYPASS
            } else {
                SOFT
            };
            if setting(
                ui,
                l,
                t!("Access"),
                mode(setup.mode, s.offer.auto_edit(setup)),
                IconName::Shield,
                tone,
                None,
            ) {
                panel = Some(Panel::Access)
            }
            if !s.offer.workflows.is_empty() {
                divider(ui, l);
                let label = if setup.orchestra {
                    t!("Orchestra")
                } else if setup.workflow.is_empty() {
                    t!("None")
                } else {
                    &setup.workflow
                };
                if setting(
                    ui,
                    l,
                    t!("Workflow"),
                    label,
                    IconName::GitBranch,
                    SOFT,
                    None,
                ) {
                    panel = Some(Panel::Workflow)
                }
            }
            if project.is_some_and(|p| p.copies) {
                divider(ui, l);
                let on = s.task.copy;
                if ui
                    .row()
                    .min_h(SETTING)
                    .w_fill()
                    .gap(GAP)
                    .items_center()
                    .children(|ui| {
                        ui.icon(IconName::Copy).size(ICON).text_color(l.color(SOFT));
                        words(ui, l, t!("Own copy"), TEXT, INK).w_fill();
                        let track = if on {
                            l.color(ACCENT)
                        } else {
                            l.color(OFF).mix(l.color(SOFT), 0.6)
                        };
                        ui.row()
                            .size(46, BREAK)
                            .px(3)
                            .items_center()
                            .rounded(14)
                            .bg(track)
                            .when(on, |r| r.justify_end())
                            .children(|ui| dot(ui, l, if on { PAPER } else { KNOB }, ICON));
                        press(
                            ui,
                            if on {
                                t!("Own copy, on")
                            } else {
                                t!("Own copy, off")
                            },
                        )
                        .clicked()
                    })
                {
                    s.task.copy = !on
                }
            } else {
                s.task.copy = false
            }
        });
    if let Some(panel) = panel {
        s.present(panel)
    }
}
pub fn page(ui: &mut Ui<'_>, app: &mut Remote) -> Option<Ask> {
    let (l, s) = (&app.look, &mut app.session);
    let mut ask = None;
    if header(ui, l, t!("New task"), None).0 {
        s.new = false
    }
    if s.offer.spare.is_none() && (s.offer.projects.is_empty() || s.offer.agents.is_empty()) {
        centre(
            ui,
            l,
            if s.offer.projects.is_empty() {
                t!("First choose a folder in Nimbeam on the computer.")
            } else {
                t!("First add an agent in Nimbeam on the computer.")
            },
        );
        return None;
    }
    let scale = ui.theme().text_scale;
    let draft = s.drafts.entry(None).or_default();
    ui.key("photos", |ui| previews(ui, l, draft));
    let can_pick = draft.photos.len() < 4;
    let preview = if draft.photos.is_empty() {
        0.
    } else {
        ROW + SMALL
    };
    let gap = if preview > 0. { SMALL } else { BREAK };
    let prompt = gap + TOUCH.max(LARGE_LINE * scale);
    ui.column().w_fill().h_fill().px(EDGE).children(|ui| {
        let text = &mut s.drafts.entry(None).or_default().text;
        let t = ui.theme().with_font_size(LARGE);
        ui.column()
            .w_fill()
            .h_fill()
            .min_h(prompt)
            .pt(gap)
            .children(|ui| {
                if text.is_empty() {
                    ui.column().absolute().inset(0).pt(gap).children(|ui| {
                        words(ui, l, t!("What should be done?"), LARGE, FAINT).w_fill();
                    });
                }
                ui.with_theme(t, |ui| {
                    ui.textarea(text)
                        .unframed()
                        .w_fill()
                        .h_fill()
                        .aria_label(t!("New task"));
                })
            });
        let room = (l.height - BAR - prompt - ACTION - EDGE - UNIT - preview).max(TOUCH);
        ui.scroll()
            .w_fill()
            .h(Sizing::Fit)
            .max_h(room)
            .rounded(ROUND)
            .scrollbar(cpui::Scrollbar::Auto)
            .children(|ui| settings(ui, l, s));
    });
    s.choices
        .insert(s.task.setup.folder.clone(), s.task.clone());
    note(ui, l, s);
    let sending = s.sending(None);
    ui.row()
        .w_fill()
        .px(EDGE)
        .pt(EDGE)
        .pb(UNIT)
        .gap(GAP)
        .items_center()
        .children(|ui| {
            if app.host.picker()
                && can_pick
                && ui
                    .row()
                    .size(ACTION, ACTION)
                    .rounded(14)
                    .bg(l.color(HOVER))
                    .center()
                    .children(|ui| {
                        icon_button(ui, l, IconName::Camera, t!("Photos"), INK).clicked()
                    })
            {
                ask = Some(Ask::Photos)
            }
            let draft = s.drafts.entry(None).or_default();
            let empty = draft.text.trim().is_empty() && draft.photos.is_empty();
            let enabled = !sending
                && !empty
                && s.up()
                && s.task.setup.mode != Mode::Bypass
                && !s.offer.agents.is_empty()
                && s.offer
                    .projects
                    .iter()
                    .any(|p| p.folder == s.task.setup.folder);
            if action(
                ui,
                if sending {
                    t!("Starting…")
                } else {
                    t!("Start")
                },
                enabled,
            ) {
                s.send()
            }
        });
    ask
}

pub fn choices(ui: &mut Ui<'_>, l: &Look, s: &mut Session, panel: &Panel) {
    match panel {
        Panel::Project => {
            let mut selected = None;
            for p in &s.offer.projects {
                if option(ui, l, &p.name, s.task.setup.folder == p.folder) {
                    selected = Some(p.folder.clone())
                }
            }
            if let Some(folder) = selected {
                s.select(folder);
                s.close()
            }
            if s.offer.spare.is_some() && menu_item(ui, l, IconName::Plus, t!("Choose folder")) {
                s.present(Panel::Folders)
            }
        }
        Panel::Folders => folders(ui, l, s),
        Panel::Spare => {
            let mut next = None;
            let spare = s.offer.spare.as_deref().unwrap_or_default();
            for a in spare {
                ui.row().w_fill().gap(GAP).items_center().children(|ui| {
                    logo(ui, l, &a.logo, &a.name, LOGO);
                    if option(ui, l, &a.name, false) {
                        next = Some(Action::Use {
                            agent: a.id.clone(),
                        })
                    }
                })
            }
            if spare.is_empty() {
                status(
                    ui,
                    l,
                    t!("Install an agent on the computer and sign in there."),
                )
            }
            if let Some(action) = next {
                s.pending = s.act(action)
            }
        }
        Panel::Workflow => {
            let setup = &mut s.task.setup;
            let mut chosen = false;
            for (name, orchestra, value) in [(t!("None"), false, ""), (t!("Orchestra"), true, "")]
                .into_iter()
                .chain(
                    s.offer
                        .workflows
                        .iter()
                        .map(|w| (w.as_str(), false, w.as_str())),
                )
            {
                if option(
                    ui,
                    l,
                    name,
                    orchestra == setup.orchestra && value == setup.workflow,
                ) {
                    setup.orchestra = orchestra;
                    setup.workflow = value.into();
                    chosen = true;
                }
            }
            if chosen {
                s.close()
            }
        }
        Panel::Agent | Panel::Access => {
            let add =
                *panel == Panel::Agent && s.offer.spare.as_ref().is_some_and(|a| !a.is_empty());
            if add && menu_item(ui, l, IconName::Plus, t!("Add agent")) {
                return s.present(Panel::Spare);
            }
            let done = if *panel == Panel::Agent {
                agent(ui, l, &s.offer, &mut s.editing)
            } else {
                access(ui, l, &s.offer, &mut s.editing)
            };
            if done && s.editing.mode != Mode::Bypass {
                let setup = s.editing.clone();
                if let Some(thread) = s.thread() {
                    s.pending = s.act(Action::Choose { thread, setup });
                } else {
                    s.task.setup = setup;
                    s.close()
                }
            }
        }
        _ => {}
    }
}
fn status(ui: &mut Ui<'_>, l: &Look, text: &str) {
    ui.column()
        .w_fill()
        .min_h(ROW * 3.)
        .center()
        .children(|ui| {
            words(ui, l, text, CODE, SOFT)
                .w_fill()
                .text_align(cpui::Align::Center)
                .aria_role(cpui::accesskit::Role::Status);
        })
}
/// Looks through the folders of the computer.
fn folders(ui: &mut Ui<'_>, l: &Look, s: &mut Session) {
    let (mut next, mut chosen) = (None, None);
    match s.folders(ui.elapsed()) {
        Ok(here) => {
            if !here.path.is_empty() {
                words(ui, l, &here.path, CODE, SOFT).mono().w_fill();
                ui.row().w_fill().h(GAP).children(|_| {});
                if action(ui, t!("Use this folder"), true) {
                    chosen = Some(here.path.clone())
                }
            }
            if let Some(up) = &here.up
                && menu_item(ui, l, IconName::ChevronLeft, t!("Back"))
            {
                next = Some(up.clone())
            }
            for folder in &here.list {
                if ui.key(&folder.id, |ui| {
                    menu_item(ui, l, IconName::Folder, &folder.name)
                }) {
                    next = Some(folder.id.clone())
                }
            }
            if here.list.is_empty() {
                status(ui, l, t!("No folders in here"))
            }
        }
        Err((text, wait)) => {
            status(ui, l, text);
            if let Some(wait) = wait {
                ui.request_repaint_after(wait)
            } else if menu_item(ui, l, IconName::ChevronLeft, t!("Home")) {
                next = Some(String::new())
            }
        }
    }
    if let Some(folder) = next {
        s.query(Query::Folders(folder))
    }
    if let Some(folder) = chosen {
        s.pending = s.act(Action::Open { folder })
    }
}
fn agent(ui: &mut Ui<'_>, l: &Look, offer: &Offer, setup: &mut Setup) -> bool {
    for a in offer.agents_in(&setup.folder.clone()) {
        ui.row().w_fill().gap(GAP).items_center().children(|ui| {
            logo(ui, l, &a.logo, &a.name, LOGO);
            let on = a.id == setup.agent;
            if option(ui, l, &a.name, on) && !on {
                setup.agent.clone_from(&a.id);
                setup.model.clear();
                setup.effort.clear();
                if !a.modes.contains(&setup.mode)
                    && let Some(m) = a.modes.iter().find(|m| **m != Mode::Bypass)
                {
                    setup.mode = *m
                }
            }
        })
    }
    if let Some(a) = offer.agents.iter().find(|a| a.id == setup.agent) {
        if !a.models.is_empty() {
            group(ui, l, t!("Model"));
            for (name, id) in std::iter::once((t!("Default"), ""))
                .chain(a.models.iter().map(|m| (m.name.as_str(), m.id.as_str())))
            {
                if option(ui, l, name, id == setup.model) && id != setup.model {
                    setup.model = id.into();
                    setup.effort.clear()
                }
            }
        }
        let levels = levels(a, setup);
        if !levels.is_empty() {
            group(ui, l, t!("Effort"));
            if option(ui, l, t!("Default"), setup.effort.is_empty()) {
                setup.effort.clear()
            }
            for e in levels {
                if option(ui, l, &e.name, e.id == setup.effort) {
                    setup.effort.clone_from(&e.id)
                }
            }
        }
    }
    ui.row().w_fill().h(GAP).children(|_| {});
    action(ui, t!("Done" @ "button"), setup.mode != Mode::Bypass)
}
fn access(ui: &mut Ui<'_>, l: &Look, offer: &Offer, setup: &mut Setup) -> bool {
    let Some(agent) = offer.agents.iter().find(|a| a.id == setup.agent) else {
        return false;
    };
    for m in [Mode::ReadOnly, Mode::Ask, Mode::Auto, Mode::Bypass] {
        let bypass = m == Mode::Bypass;
        if (bypass && setup.mode != m) || (!bypass && !agent.modes.contains(&m)) {
            continue;
        }
        let tone = if bypass { BYPASS } else { INK };
        if ui
            .row()
            .w_fill()
            .min_h(ROW)
            .py(SMALL)
            .gap(GAP)
            .pr(ICON + GAP)
            .items_center()
            .children(|ui| {
                shield(ui, l, bypass, tone, ICON);
                ui.column().w_fill().children(|ui| {
                    words(ui, l, mode(m, agent.auto_edit), TEXT, tone).w_fill();
                    words(ui, l, description(m, agent.auto_edit), SUB, SOFT).w_fill();
                });
                if setup.mode == m {
                    tick(ui, l);
                }
                let state = if setup.mode == m { t!("Selected") } else { "" };
                !bypass && described(ui, mode(m, agent.auto_edit), state).clicked()
            })
        {
            setup.mode = m;
            return true;
        }
    }
    false
}
