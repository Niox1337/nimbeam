//! The box for the next prompt to a thread on another computer.

use super::logo;
use crate::view::{
    dock::{folder_choice, prompt_card, send_circle, suggestion_key},
    menus::{CHOICE_W, DETAIL_W, WIDE_W, mode_label, mode_symbol, model_chip, option, segment},
    theme::{Face, caption, ink},
    usage_context::context_mark,
    widgets::*,
};
use crate::*;
use cpui::{FileDialog, FileDialogOutcome, Key, KeyCode, Shortcut, Sizing, Ui};
use nimbeam_link::{
    Action, Change, Mode, Query, Setup,
    session::{Panel, Session, levels},
};
use nimbeam_locale::t;
use std::time::Duration;

const PICTURES: &str = "remote pictures";

/// What the next prompt runs with, with the change that is on its way.
fn current(session: &Session) -> &Setup {
    let Some(open) = &session.open else {
        return &session.task.setup;
    };
    let mut acts = session.acts.iter().rev();
    acts.find_map(|sent| match &sent.action {
        Action::Choose { thread, setup } if *thread == open.thread => Some(setup),
        _ => None,
    })
    .unwrap_or(&open.setup)
}

fn choose(session: &mut Session, now: Duration, change: impl FnOnce(&mut Setup)) {
    let mut setup = current(session).clone();
    change(&mut setup);
    if setup.mode == Mode::Bypass {
        session.close();
        return session.tell(t!("Choose another access first."), false, now);
    }
    if let Some(thread) = session.thread() {
        session.act(Action::Choose { thread, setup });
    } else {
        session.task.setup = setup;
        let task = session.task.clone();
        session.choices.insert(task.setup.folder.clone(), task);
    }
}

pub fn compose(ui: &mut Ui<'_>, s: &mut State, look: &Look, session: &mut Session, now: Duration) {
    let pad = column_pad(look, 0., 20., 0.);
    ui.row().w_fill().padding(pad).children(|ui| {
        let fresh = session.open.is_none();
        let tray = ui.column().w_fill().rounded(look.radius(18.));
        let tray = tray.when(fresh, |tray| tray.bg(look.color(MIST)));
        tray.children(|ui| {
            let card = prompt_card(ui, look);
            card.children(|ui| {
                queue(ui, look, session);
                pictures(ui, look, session);
                if write(ui, s, look, session) {
                    session.send()
                }
                let tools_row = ui.row().w_fill().h(28).gap(2).items_center();
                tools_row.children(|ui| tools(ui, s, look, session, now))
            });
            if fresh {
                place(ui, s, look, session, now)
            }
        })
    })
}

/// The prompts that wait for the end of the run.
fn queue(ui: &mut Ui<'_>, look: &Look, session: &mut Session) {
    let Some(open) = &session.open else { return };
    if open.queue.is_empty() {
        return;
    }
    let thread = open.thread;
    let (mut change, mut edit) = (None, None);
    let rows = open.queue.len().min(2) as f32;
    ui.scroll().w_fill().h(rows * QUEUE_H).children(|ui| {
        for waiting in &open.queue {
            let ticket = waiting.ticket;
            ui.key(ticket, |ui| {
                let row = ui.row().w_fill().h(QUEUE_H).items_center();
                row.children(|ui| {
                    let line = menu_item(ui, look, false, 4.).w(Sizing::FILL).h_fill();
                    let r = line.gap(6).children(|ui| {
                        symbol(ui, look, "arrow.uturn.backward", 11., FAINT);
                        let text = waiting.text.lines().next().unwrap_or_default();
                        caption(ui, look, text, 12., Face::Regular, SOFT).w_fill();
                        if !waiting.files.is_empty() {
                            symbol(ui, look, "paperclip", 11., FAINT)
                        }
                        action(ui, &t!("Edit queued prompt: {text}", text), false, QUEUE_H)
                    });
                    if r.clicked() {
                        edit = Some(ticket)
                    }
                    reveal_actions(ui, r.hovered() || r.focused()).children(|ui| {
                        if waiting.now
                            && icon_button(ui, look, "arrow.turn.down.right", t!("Send now"))
                                .clicked()
                        {
                            change = Some((ticket, Change::Now))
                        }
                        if icon_button(ui, look, "xmark", t!("Remove queued prompt")).clicked() {
                            change = Some((ticket, Change::Remove))
                        }
                    });
                })
            })
        }
    });
    if let Some((ticket, change)) = change {
        session.act(Action::Queue {
            thread,
            ticket,
            change,
        });
    }
    if let Some(ticket) = edit {
        session.present(Panel::Edit(ticket))
    }
}

/// The pictures that go with the prompt.
fn pictures(ui: &mut Ui<'_>, look: &Look, session: &mut Session) {
    let thread = session.thread();
    let sending = session.sending(thread);
    let Some(draft) = session.drafts.get_mut(&thread) else {
        return;
    };
    if draft.photos.is_empty() {
        return;
    }
    let mut gone = None;
    ui.scroll().w_fill().max_h(50).children(|ui| {
        ui.flow().w_fill().gap(4).children(|ui| {
            for at in 0..draft.photos.len() {
                let label = t!("Remove picture {number}", number = at + 1);
                let r = ui.key(at, |ui| {
                    let row = menu_item(ui, look, false, 8.)
                        .h(24)
                        .gap(4)
                        .bg(look.color(MIST));
                    row.children(|ui| {
                        symbol(ui, look, "photo", 12., SOFT);
                        caption(ui, look, &(at + 1).to_string(), 12., Face::Regular, SOFT);
                        symbol(ui, look, "xmark", 10., SOFT);
                        action(ui, &label, false, 24.)
                    })
                });
                hint_label(ui, look, &r, &label, "");
                if r.clicked() && !sending {
                    gone = Some(at)
                }
            }
        })
    });
    if let Some(at) = gone {
        draft.photos.remove(at);
    }
}

/// The prompt the agent suggests for the empty field.
fn suggestion(session: &Session) -> Option<String> {
    let thread = session.thread();
    let text = &session.open.as_ref()?.suggestion;
    let draft = session.drafts.get(&thread);
    let empty = draft.is_none_or(|d| d.text.is_empty()) && !session.sending(thread);
    (empty && !text.is_empty()).then(|| text.clone())
}

/// The field for the prompt. Says whether it is to be sent.
fn write(ui: &mut Ui<'_>, s: &mut State, look: &Look, session: &mut Session) -> bool {
    let mut send = false;
    let mut added = vec![];
    let thread = session.thread();
    let sending = session.sending(thread);
    let suggested = suggestion(session);
    let mut taken = false;
    if ui.local("writing", || false) && ui.input().preedit.is_empty() {
        for key in ui.input().shortcuts.clone() {
            if matches!(prompt_command(s, key.key, key.mods), Some(Msg::Send)) {
                if let KeyCode::Named(key) = key.key {
                    ui.take_key(key);
                }
                send = true
            } else if key == Shortcut::new(Key::Tab) && suggested.is_some() {
                ui.take_key(Key::Tab);
                taken = true
            } else if key == Shortcut::command('v')
                && let Some(image) = ui.clipboard_image()
            {
                added.push(Some(image.png().to_vec()))
            }
        }
    }
    let read = |path: &std::path::PathBuf| path.to_str().and_then(read_image);
    added.extend(ui.dropped_files().iter().map(read));
    if let Some(FileDialogOutcome::Chosen(paths)) = ui.file_dialog_outcome(PICTURES) {
        added.extend(paths.iter().map(read))
    }
    if !added.is_empty()
        && let Some(problem) = attach_to_remote(session, added)
    {
        s.notice = problem.into()
    }
    let setup = current(session);
    let hint = if let Some(text) = &suggested {
        text.clone()
    } else if session.open.as_ref().is_some_and(|o| o.ask.is_some()) {
        t!("Waiting for your answer").to_owned()
    } else if thread
        .and_then(|id| session.row(id))
        .is_some_and(|row| !row.run.is_empty())
    {
        t!("Queue a prompt").to_owned()
    } else if !setup.workflow.is_empty() {
        t!("Run {name}", name = setup.workflow)
    } else if setup.orchestra {
        t!("Describe the piece").to_owned()
    } else if let Some(agent) = session.offer.agents.iter().find(|a| a.id == setup.agent) {
        t!("Ask {name}", name = agent.name)
    } else {
        t!("Message").to_owned()
    };
    let draft = session.drafts.entry(thread).or_default();
    let font = look.font(look.size, Face::Regular, true);
    let theme = cpui::Theme {
        font_size: font.size,
        ..ui.theme()
    };
    let field = ui.row().w_fill().items_end().children(|ui| {
        let words = ui.row().w(Sizing::FILL).px(5).pt(4).pb(6);
        let field = words.disabled(sending).children(|ui| {
            let field = ui.with_theme(theme, |ui| {
                let field = ui.textarea(&mut draft.text).multiline(1).max_rows(8);
                let field = field.unframed().placeholder(&hint);
                field.aria_label(t!("Prompt")).w_fill().response()
            });
            still(ui, &field);
            field
        });
        if let Some(text) = &suggested {
            taken |= suggestion_key(ui, look, text).clicked()
        }
        field
    });
    if taken && let Some(text) = suggested {
        ui.replace_text(&field, 0..draft.text.len(), &text);
        ui.focus(&field)
    }
    claim(ui, s, &field, Focus::Composer);
    ui.local_mut("writing", || false, |writing| *writing = field.focused());
    send
}

fn mode_name(mode: Mode, auto_edit: bool) -> (nimbeam_core::Mode, &'static str) {
    let mode = match mode {
        Mode::ReadOnly => nimbeam_core::Mode::ReadOnly,
        Mode::Ask => nimbeam_core::Mode::Ask,
        Mode::Auto => nimbeam_core::Mode::Auto,
        Mode::Bypass => nimbeam_core::Mode::Bypass,
    };
    (mode, mode_label(mode, auto_edit))
}

fn tools(ui: &mut Ui<'_>, s: &State, look: &Look, session: &mut Session, now: Duration) {
    let setup = current(session).clone();
    let known = session.offer.agents.iter().any(|a| a.id == setup.agent);
    let mut panel = None;
    let adding = session.panel == Some(Panel::Spare);
    let choosing = adding || session.panel == Some(Panel::Agent);
    let some = !session.offer.agents.is_empty();
    let ready = match &session.open {
        Some(open) => open.loaded,
        None => {
            !some
                || session
                    .offer
                    .projects
                    .iter()
                    .any(|p| p.folder == setup.folder)
        }
    };
    if !known && ready && (some || session.offer.spare.is_some()) {
        let label = if some {
            t!("Choose agent")
        } else {
            t!("Add agent")
        };
        let r = toggle(ui, look, "plus", label, choosing, SOFT);
        if r.clicked() {
            panel = Some(if some { Panel::Agent } else { Panel::Spare })
        }
        if choosing {
            agent_menu(ui, s, look, session, r.rect(), now)
        }
    }
    if known {
        let (mark, label) = {
            let agent = session.offer.agents.iter().find(|a| a.id == setup.agent);
            agent.map_or_else(Default::default, |a| (a.logo.clone(), a.name.clone()))
        };
        let r = square(ui, look, &label, choosing, |ui| {
            logo(ui, look, &mark, &label, 18.)
        });
        if r.clicked() {
            panel = Some(Panel::Agent)
        }
        if choosing {
            agent_menu(ui, s, look, session, r.rect(), now)
        }
        ui.row().px(4).children(|ui| {
            let line = ui.row().size(1, 14).bg(look.color(LINE));
            line.children(|_| {})
        });
        let open = session.panel == Some(Panel::Workflow);
        let used = setup.orchestra || !setup.workflow.is_empty();
        let label = if setup.workflow.is_empty() {
            t!("Orchestra")
        } else {
            &setup.workflow
        };
        let tone = if used { ACCENT } else { FAINT };
        let r = square(ui, look, label, open || used, |ui| {
            symbol(ui, look, "orchestra", 15., tone)
        });
        if r.clicked() {
            panel = Some(Panel::Workflow)
        }
        if open {
            menu_at(ui, s, look, r.rect(), CHOICE_W, |ui| {
                workflows(ui, look, session, now)
            })
        }
        let open = session.panel == Some(Panel::Access);
        let (mode, label) = mode_name(setup.mode, session.offer.auto_edit(&setup));
        let (mark, tone) = mode_symbol(mode);
        let r = square(ui, look, label, open, |ui| {
            symbol(ui, look, mark, 15., tone)
        });
        if r.clicked() {
            panel = Some(Panel::Access)
        }
        if open {
            menu_at(ui, s, look, r.rect(), CHOICE_W, |ui| {
                access(ui, look, session, now)
            })
        }
        if icon_button(ui, look, "paperclip", t!("Attach pictures")).clicked() {
            let dialog = FileDialog::open_files().title(t!("Attach"));
            ui.show_file_dialog(
                PICTURES,
                dialog.filter(t!("Pictures"), &["png", "jpg", "jpeg"]),
            )
        }
        let open = session.panel == Some(Panel::Model);
        let agent = session.offer.agents.iter().find(|a| a.id == setup.agent);
        let words = agent.map_or_else(Default::default, |a| {
            let model = a.models.iter().find(|m| m.id == setup.model);
            let level = levels(a, &setup).iter().find(|e| e.id == setup.effort);
            [model.map(|m| &m.name), level.map(|e| &e.name)].map(|n| n.cloned().unwrap_or_default())
        });
        let chosen = !setup.model.is_empty();
        let r = model_chip(ui, look, &words, false, open, chosen);
        if r.clicked() {
            panel = Some(Panel::Model)
        }
        if open {
            let wide = agent.is_some_and(|a| levels(a, &setup).len() > 5);
            menu_at(
                ui,
                s,
                look,
                r.rect(),
                if wide { WIDE_W } else { DETAIL_W },
                |ui| models(ui, look, session, now),
            )
        }
    }
    ui.spacer();
    if let Some(used) = session.open.as_ref().and_then(|o| o.context) {
        let label = t!("Context, {used}% full", used);
        let area = ui.row().size(28, 26).center();
        let (_, r) = area.children_with_response(|ui| {
            context_mark(ui, look, f32::from(used) / 100.);
            ui.row().absolute().inset(0).children(|ui| {
                ui.canvas(28, 26)
                    .pointer_events_none()
                    .aria_role(cpui::accesskit::Role::Image)
                    .aria_label(&label)
                    .paint(|_| {});
            });
        });
        hint_label(ui, look, &r, &label, "");
    }
    send_button(ui, look, session, now);
    if let Some(panel) = panel {
        session.present(panel)
    }
}

/// Sends the prompt, or stops the run while there is nothing to send.
fn send_button(ui: &mut Ui<'_>, look: &Look, session: &mut Session, now: Duration) {
    let thread = session.thread();
    let run = thread.and_then(|thread| session.row(thread));
    let run = run.map(|row| row.run.clone()).unwrap_or_default();
    let draft = session.drafts.get(&thread);
    let typed = draft.is_some_and(|d| !d.text.trim().is_empty() || !d.photos.is_empty());
    let sending = session.sending(thread);
    let ready = typed && !sending && session.up();
    let stop = !run.is_empty() && !typed;
    let label = match (stop, run.is_empty()) {
        (true, _) => t!("Stop"),
        (_, false) => t!("Queue prompt"),
        _ => t!("Send"),
    };
    let colours = if stop || ready || sending {
        (INK, INK_HOVER, SOFT)
    } else {
        (LINE, LINE, LINE)
    };
    let r = send_circle(ui, look, label, colours, stop, sending);
    hint_label(ui, look, &r, label, "");
    let sent = ui.local_mut(
        "sent",
        || Duration::ZERO,
        |sent| {
            if sending {
                *sent = now
            }
            *sent
        },
    );
    if !r.clicked() {
        return;
    }
    // The second click of a double click on "Send" does not stop the run.
    if stop && now >= sent + Duration::from_millis(500) {
        if let Some(thread) = thread {
            session.act(Action::Stop { thread, run });
        }
    } else if ready {
        session.send()
    }
}

/// Where a new thread works, under the prompt box.
fn place(ui: &mut Ui<'_>, s: &State, look: &Look, session: &mut Session, now: Duration) {
    let row = ui.row().w_fill().h(36).px(10).gap(2).items_center();
    row.children(|ui| {
        let folder = &session.task.setup.folder;
        let project = session.offer.projects.iter().find(|p| p.folder == *folder);
        let can_look = session.offer.spare.is_some();
        let several = !session.offer.projects.is_empty();
        let name = match project {
            Some(p) => p.name.as_str(),
            None if can_look || several => t!("Choose folder"),
            None => t!("First choose a folder on the other computer"),
        };
        let copies = project.is_some_and(|p| p.copies);
        let r = folder_choice(ui, look, name);
        let open = session.panel == Some(Panel::Project);
        if session.panel == Some(Panel::Folders) {
            menu_at(ui, s, look, r.rect(), DETAIL_W, |ui| {
                folders(ui, look, session, now)
            })
        }
        if r.clicked() && several {
            session.present(Panel::Project)
        } else if r.clicked() && can_look {
            session.present(Panel::Folders)
        }
        if open {
            menu_at(ui, s, look, r.rect(), CHOICE_W, |ui| {
                let mut folder = None;
                for p in &session.offer.projects {
                    let on = p.folder == session.task.setup.folder;
                    if ui.key(&p.folder, |ui| {
                        option(ui, look, &p.name, on, |ui| {
                            symbol(ui, look, "folder", 12., SOFT)
                        })
                        .clicked()
                    }) {
                        folder = Some(p.folder.clone())
                    }
                }
                if let Some(folder) = folder {
                    session.select(folder);
                    session.close()
                }
                if can_look && add_item(ui, look, t!("Choose folder")).clicked() {
                    session.present(Panel::Folders)
                }
            })
        }
        if copies {
            let on = session.task.copy;
            let tone = if on { ACCENT } else { SOFT };
            if toggle(ui, look, "doc.on.doc", t!("Work in an own copy"), on, tone).clicked() {
                session.task.copy = !on;
                let task = session.task.clone();
                session.choices.insert(task.setup.folder.clone(), task);
            }
        }
    })
}

/// Looks through the folders of the other computer.
fn folders(ui: &mut Ui<'_>, look: &Look, session: &mut Session, now: Duration) {
    let (mut next, mut chosen) = (None, None);
    let busy = session.pending.is_some();
    match session.folders(now) {
        Ok(here) => {
            if !here.path.is_empty() {
                let row = ui.row().w_fill().h(MENU_H + 8.).px(8).gap(8).items_center();
                row.children(|ui| {
                    ui.row()
                        .w_fill()
                        .children(|ui| path_text(ui, look, &here.path, 12.));
                    if main_button(ui, look, t!("Use this folder"), INK).clicked() && !busy {
                        chosen = Some(here.path.clone())
                    }
                });
                menu_rule(ui, look)
            }
            if let Some(up) = &here.up
                && menu_line(ui, look, "chevron.left", t!("Back"), "").clicked()
            {
                next = Some(up.clone())
            }
            let rows = here.list.len().min(8) as f32;
            ui.scroll().w_fill().h(rows * MENU_H).children(|ui| {
                for folder in &here.list {
                    if ui.key(&folder.id, |ui| {
                        menu_line(ui, look, "folder", &folder.name, "").clicked()
                    }) {
                        next = Some(folder.id.clone())
                    }
                }
            });
            if here.list.is_empty() {
                nothing(ui, look, t!("No folders in here"))
            }
        }
        Err((text, wait)) => {
            nothing(ui, look, text);
            if let Some(wait) = wait {
                ui.request_repaint_after(wait)
            } else if menu_line(ui, look, "chevron.left", t!("Home"), "").clicked() {
                next = Some(String::new())
            }
        }
    }
    if let Some(folder) = next {
        session.query(Query::Folders(folder))
    }
    if let Some(folder) = chosen {
        session.pending = session.act(Action::Open { folder })
    }
}

fn nothing(ui: &mut Ui<'_>, look: &Look, text: &str) {
    ui.row().w_fill().px(8).py(6).children(|ui| {
        ink(ui, look, text, 13., Face::Regular, SOFT, false).w_fill();
    })
}

fn agent_menu(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    session: &mut Session,
    at: cpui::Rect,
    now: Duration,
) {
    menu_at(ui, s, look, at, CHOICE_W, |ui| {
        if session.panel == Some(Panel::Spare) {
            spare(ui, look, session, now)
        } else {
            agents(ui, look, session, now)
        }
    })
}

/// The agents of the other computer that are not in use.
fn spare(ui: &mut Ui<'_>, look: &Look, session: &mut Session, now: Duration) {
    let mut next = None;
    let spare = session.offer.spare.as_deref().unwrap_or_default();
    for agent in spare {
        let r = ui.key(&agent.id, |ui| {
            option(ui, look, &agent.name, false, |ui| {
                logo(ui, look, &agent.logo, &agent.name, 18.)
            })
        });
        if r.clicked() {
            next = Some(Action::Use {
                agent: agent.id.clone(),
            })
        }
    }
    if spare.is_empty() {
        nothing(ui, look, t!("Install an agent there and sign in"))
    }
    if next.is_some() && !session.up() {
        session.tell(t!("No connection"), false, now)
    } else if let Some(action) = next
        && session.pending.is_none()
    {
        session.pending = session.act(action)
    }
}

fn agents(ui: &mut Ui<'_>, look: &Look, session: &mut Session, now: Duration) {
    let setup = current(session);
    let chosen = setup.agent.clone();
    let mut next = None;
    for agent in session.offer.agents_in(&setup.folder) {
        let on = agent.id == chosen;
        let r = ui.key(&agent.id, |ui| {
            option(ui, look, &agent.name, on, |ui| {
                logo(ui, look, &agent.logo, &agent.name, 18.)
            })
        });
        if r.clicked() && !on {
            next = Some(agent.clone())
        }
    }
    if let Some(agent) = next {
        choose(session, now, |setup| {
            setup.agent = agent.id;
            setup.model.clear();
            setup.effort.clear();
            if !agent.modes.contains(&setup.mode)
                && let Some(mode) = agent.modes.iter().find(|m| **m != Mode::Bypass)
            {
                setup.mode = *mode
            }
        });
        session.close()
    }
    let more = session.offer.spare.as_ref().is_some_and(|a| !a.is_empty());
    if more && add_item(ui, look, t!("Add agent")).clicked() {
        session.present(Panel::Spare)
    }
}

fn models(ui: &mut Ui<'_>, look: &Look, session: &mut Session, now: Duration) {
    let setup = current(session).clone();
    let agents = &session.offer.agents;
    let Some(agent) = agents.iter().find(|a| a.id == setup.agent) else {
        return;
    };
    let (mut chosen, mut effort) = (None, None);
    let rows = agent.models.len().min(8) as f32 + 1.;
    ui.scroll().w_fill().h(rows * MENU_H).children(|ui| {
        let names = agent
            .models
            .iter()
            .map(|m| (m.id.as_str(), m.name.as_str()));
        for (id, name) in std::iter::once(("", t!("Default"))).chain(names) {
            if ui.key(id, |ui| {
                option(ui, look, name, id == setup.model, |_| {}).clicked()
            }) {
                chosen = Some(id.to_owned())
            }
        }
    });
    let levels = levels(agent, &setup);
    if !levels.is_empty() {
        menu_rule(ui, look);
        let row = ui.row().w_fill().h(MENU_H).gap(2).items_center();
        row.children(|ui| {
            let names = levels.iter().map(|l| (l.id.as_str(), l.name.as_str()));
            for (id, name) in std::iter::once(("", t!("Default"))).chain(names) {
                let on = id == setup.effort;
                let r = ui.key(("effort", id), |ui| {
                    segment(ui, look, name, &t!("{name} effort", name), on)
                });
                if r.clicked() {
                    effort = Some(id.to_owned())
                }
            }
        })
    }
    if let Some(id) = chosen {
        choose(session, now, |setup| {
            if setup.model != id {
                setup.model = id;
                setup.effort.clear()
            }
        })
    }
    if let Some(id) = effort {
        choose(session, now, |setup| setup.effort = id)
    }
}

fn workflows(ui: &mut Ui<'_>, look: &Look, session: &mut Session, now: Duration) {
    let setup = current(session).clone();
    let mut next = None;
    if option(ui, look, t!("Orchestra"), setup.orchestra, |ui| {
        symbol(ui, look, "orchestra", 12., SOFT)
    })
    .clicked()
    {
        next = Some((!setup.orchestra, String::new()))
    }
    if !session.offer.workflows.is_empty() {
        menu_rule(ui, look)
    }
    for name in &session.offer.workflows {
        let on = *name == setup.workflow;
        if ui.key(name, |ui| {
            option(ui, look, name, on, |ui| {
                symbol(ui, look, "arrow.triangle.branch", 12., SOFT)
            })
            .clicked()
        }) {
            next = Some((false, if on { String::new() } else { name.clone() }))
        }
    }
    if let Some((orchestra, workflow)) = next {
        choose(session, now, |setup| {
            setup.orchestra = orchestra;
            setup.workflow = workflow
        });
        session.close()
    }
}

fn access(ui: &mut Ui<'_>, look: &Look, session: &mut Session, now: Duration) {
    let setup = current(session).clone();
    let agents = &session.offer.agents;
    let Some(agent) = agents.iter().find(|a| a.id == setup.agent) else {
        return;
    };
    let mut next = None;
    for mode in [Mode::ReadOnly, Mode::Ask, Mode::Auto] {
        if !agent.modes.contains(&mode) {
            continue;
        }
        let (own, name) = mode_name(mode, agent.auto_edit);
        let (mark, tone) = mode_symbol(own);
        let on = mode == setup.mode;
        let r = ui.key(own, |ui| {
            menu_row(ui, look, false).children(|ui| {
                menu_mark(ui, look, mark, tone);
                menu_text(ui, look, name, INK, Face::Regular);
                menu_check(ui, look, on);
                action(ui, name, on, MENU_H)
            })
        });
        if r.clicked() {
            next = Some(mode)
        }
    }
    if let Some(mode) = next {
        choose(session, now, |setup| setup.mode = mode);
        session.close()
    }
}
