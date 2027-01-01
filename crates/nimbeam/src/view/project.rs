use super::{
    menus::{CHOICE_W as MENU_W, mode_label, mode_symbol, option},
    settings_sections::{long_hint, setting_row},
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Key, Response, Sizing, Ui, accesskit::Role};
use nimbeam_core::{Agent, Project};
use nimbeam_locale::t;

/// What the user can set for one folder. It edits a draft until it is saved.
pub fn project_dialog(ui: &mut Ui<'_>, s: &State, look: &Look) {
    const DIALOG: &str = "project_settings";
    let Some(draft) = &s.project.draft else {
        if ui.is_dialog_open(DIALOG) {
            ui.close_dialog(DIALOG)
        }
        return;
    };
    if !ui.is_dialog_open(DIALOG) {
        ui.open_dialog(DIALOG)
    }
    let theme = ui.theme();
    let bare = cpui::Theme {
        scrim: theme.scrim.alpha(0.),
        motion: 0.,
        ..theme
    };
    ui.with_theme(bare, |ui| {
        ui.dialog(DIALOG)
            .panel(|_| cpui::Style::default())
            .children(|ui| ui.with_theme(theme, |ui| dialog(ui, s, look, draft)));
    });
}

fn dialog(ui: &mut Ui<'_>, s: &State, look: &Look, draft: &Project) {
    let scrim = veil(ui, look, t!("Close project settings"));
    let escape = s.project.menu.is_none() && ui.take_key(Key::Escape);
    if escape || scrim.clicked() && !s.project_changed() {
        s.send(Msg::Project(ProjectMsg::Cancel))
    }
    let (w, h) = ui.window_size();
    let width = 520f32.min(w - 24.);
    let top = ((h - 680.) / 2.).round().max(MENU_TOP);
    let mut p = draft.clone();
    popup(ui, look, (w - width) / 2., top, width, false, |ui| {
        ui.row()
            .w_fill()
            .h(44)
            .px(12)
            .gap(8)
            .items_center()
            .children(|ui| {
                caption(ui, look, t!("Project settings"), 14., Face::Semibold, INK)
                    .aria_role(Role::Heading);
                let folder = nimbeam_core::shown_folder(&p.folder);
                caption(ui, look, &folder, 12., Face::Regular, SOFT).w_fill();
            });
        ui.scroll()
            .w_fill()
            .h(Sizing::Fit)
            .max_h((h - top - 132.).max(60.))
            .children(|ui| {
                ui.column()
                    .w_fill()
                    .px(12)
                    .pb(8)
                    .gap(look.spacing(12.))
                    .children(|ui| fields(ui, s, look, &mut p))
            });
        menu_rule(ui, look);
        ui.row()
            .w_fill()
            .px(12)
            .py(8)
            .gap(8)
            .justify_end()
            .children(|ui| {
                let cancel = chip(ui, look, t!("Cancel"), |_| {});
                on(s, cancel, || Msg::Project(ProjectMsg::Cancel));
                let save = main_button(ui, look, t!("Save"), INK);
                on(s, save, || Msg::Project(ProjectMsg::Save))
            })
    });
    if p != *draft {
        s.send(Msg::Project(ProjectMsg::Edit(Box::new(p))))
    }
}

fn section(ui: &mut Ui<'_>, look: &Look, title: &str, body: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().gap(6).children(|ui| {
        caption(ui, look, title, 12., Face::Medium, INK);
        body(ui)
    })
}

fn entry(
    ui: &mut Ui<'_>,
    look: &Look,
    label: &str,
    hint: &str,
    text: &mut String,
    rows: u32,
) -> Response {
    let old = text.clone();
    named_box(ui, look, label, hint, &old, rows, |new| *text = new)
}

fn fields(ui: &mut Ui<'_>, s: &State, look: &Look, p: &mut Project) {
    section(ui, look, t!("Name"), |ui| {
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            let choose = square(ui, look, t!("Choose icon"), false, |ui| {
                super::projects::project_icon(ui, s, look, &p.folder, false, true);
            });
            on(s, choose, || Msg::Picture(PictureAction::Choose));
            ui.row().w_fill().children(|ui| {
                let hint = folder_name(&p.folder);
                let r = entry(ui, look, t!("Name"), hint, &mut p.name, 1);
                claim(ui, s, &r, Focus::Menu("project"))
            });
            if !p.icon.is_empty() && icon_button(ui, look, "xmark", t!("Remove icon")).clicked() {
                p.icon.clear()
            }
        })
    });
    section(ui, look, t!("Description"), |ui| {
        entry(
            ui,
            look,
            t!("Description"),
            t!("Add a description"),
            &mut p.description,
            2,
        );
    });
    section(ui, look, t!("Start commands"), |ui| {
        ink(
            ui,
            look,
            t!("Each command starts when the previous one succeeds."),
            12.,
            Face::Regular,
            SOFT,
            false,
        )
        .w_fill();
        let mut removed = None;
        for (i, line) in p.start.iter_mut().enumerate() {
            ui.key(("start", i), |ui| {
                ui.row().w_fill().gap(6).items_center().children(|ui| {
                    let n = i + 1;
                    ui.row().w_fill().children(|ui| {
                        let label = t!("Start command {n}", n);
                        let r = entry(ui, look, &label, t!("Command"), line, 1);
                        claim(ui, s, &r, Focus::Row("start", i))
                    });
                    if icon_button(ui, look, "xmark", &t!("Remove start command {n}", n)).clicked()
                    {
                        removed = Some(i)
                    }
                })
            })
        }
        if let Some(i) = removed {
            p.start.remove(i);
        }
        let add = add_item(ui, look, t!("Add start command"));
        on(s, add, || Msg::Project(ProjectMsg::AddStart))
    });
    section(ui, look, t!("Instructions"), |ui| {
        let hint = t!("What every agent should know in this project");
        entry(ui, look, t!("Instructions"), hint, &mut p.instructions, 2);
    });
    section(ui, look, t!("Commands"), |ui| commands(ui, s, look, p));
    section(ui, look, t!("Setup command for new copies"), |ui| {
        let hint = if cfg!(windows) {
            r#"copy "%NIMBEAM_ORIGIN%\.env" ."#
        } else {
            r#"cp "$NIMBEAM_ORIGIN/.env" ."#
        };
        entry(ui, look, t!("Setup command"), hint, &mut p.setup, 1);
    });
    section(ui, look, t!("New threads"), |ui| {
        ui.column().w_fill().children(|ui| {
            agent_row(ui, s, look, p);
            account_row(ui, s, look, p);
            mode_row(ui, s, look, p)
        })
    })
}

fn commands(ui: &mut Ui<'_>, s: &State, look: &Look, p: &mut Project) {
    let mut removed = None;
    for (i, c) in p.commands.iter_mut().enumerate() {
        ui.key(("command", i), |ui| {
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                let n = i + 1;
                ui.row().w(130).children(|ui| {
                    let label = t!("Name of command {n}", n);
                    let r = entry(ui, look, &label, t!("Name"), &mut c.name, 1);
                    claim(ui, s, &r, Focus::Row("command", i))
                });
                ui.row().w(Sizing::FILL).children(|ui| {
                    let label = t!("Command {n}", n);
                    entry(ui, look, &label, t!("Command"), &mut c.command, 1);
                });
                let r = icon_button(ui, look, "xmark", &t!("Remove command {n}", n));
                if r.clicked() {
                    removed = Some(i)
                }
            })
        })
    }
    if let Some(i) = removed {
        p.commands.remove(i);
    }
    let add = add_item(ui, look, t!("Add command"));
    on(s, add, || Msg::Project(ProjectMsg::Add))
}

/// A row with the current choice, which opens a menu.
fn choice(
    ui: &mut Ui<'_>,
    look: &Look,
    label: &str,
    value: &str,
    open: bool,
    lead: impl FnOnce(&mut Ui<'_>),
) -> Response {
    let r = setting_row(ui, look, label, |ui| {
        menu_item(ui, look, open, 8.)
            .size(176, MENU_H)
            .gap(6)
            .children(|ui| {
                lead(ui);
                menu_text(ui, look, value, SOFT, Face::Regular);
                symbol(ui, look, "chevron.down", 10., FAINT);
                action(ui, &format!("{label}, {value}"), open, MENU_H)
            })
    });
    long_hint(ui, look, &r, value, open);
    r
}

pub(super) fn menu_arrows(ui: &mut Ui<'_>, s: &State, items: &[Response]) {
    if items.is_empty() {
        return;
    }
    let at = items.iter().position(Response::focused);
    let target = if pressed(ui, s, "menu_down") {
        at.map_or(0, |i| (i + 1) % items.len())
    } else if pressed(ui, s, "menu_up") {
        (at.unwrap_or(0) + items.len() - 1) % items.len()
    } else {
        return;
    };
    ui.focus(&items[target]);
}

fn choice_menu(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    r: Response,
    menu: ProjectMenu,
    body: impl FnOnce(&mut Ui<'_>, &mut Vec<Response>),
) {
    on(s, r, || Msg::Project(ProjectMsg::Menu(menu)));
    if s.project.menu == Some(menu) {
        let at = super::usage::right_aligned(r.rect(), MENU_W);
        menu_at(ui, s, look, at, MENU_W, |ui| {
            let mut items = Vec::new();
            body(ui, &mut items);
            if let Some(first) = items.first() {
                claim(ui, s, first, Focus::Menu("project_choice"))
            }
            menu_arrows(ui, s, &items)
        })
    }
}

fn agent_row(ui: &mut Ui<'_>, s: &State, look: &Look, p: &mut Project) {
    let open = s.project.menu == Some(ProjectMenu::Agent);
    let value = p.agent.map_or(t!("Usual"), Agent::label);
    let r = choice(ui, look, t!("Agent"), value, open, |ui| {
        if let Some(agent) = p.agent {
            face(ui, s, look, agent, 16.);
        }
    });
    choice_menu(ui, s, look, r, ProjectMenu::Agent, |ui, items| {
        let usual = option(ui, look, t!("Usual"), p.agent.is_none(), |_| {});
        items.push(usual);
        if usual.clicked() {
            (p.agent, p.account) = (None, None);
            s.send(Msg::Dismiss)
        }
        for m in s.agents_in(&p.folder) {
            let chosen = p.agent == Some(m.agent);
            let name = m.agent.label();
            let r = ui.key(name, |ui| {
                option(ui, look, name, chosen, |ui| {
                    face(ui, s, look, m.agent, 18.);
                })
            });
            items.push(r);
            if r.clicked() {
                if !chosen {
                    (p.agent, p.account) = (Some(m.agent), None)
                }
                s.send(Msg::Dismiss)
            }
        }
    })
}

/// The account of the chosen agent when it has several.
fn account_row(ui: &mut Ui<'_>, s: &State, look: &Look, p: &mut Project) {
    // Only the first account works on a host.
    let far = nimbeam_core::is_remote(&p.folder);
    let Some(agent) = p
        .agent
        .filter(|&a| s.settings.several(a) && !far || p.account.is_some())
    else {
        return;
    };
    let mut members = s.settings.members(agent);
    members.retain(|m| !far || m.account == 0);
    let own = p.member();
    let value = match own {
        Some(m) if members.contains(&m) => s.settings.label(m),
        Some(_) => t!("Unavailable"),
        None => t!("Usual"),
    };
    let open = s.project.menu == Some(ProjectMenu::Account);
    let r = choice(ui, look, t!("Account"), value, open, |_| {});
    choice_menu(ui, s, look, r, ProjectMenu::Account, |ui, items| {
        for m in [None].into_iter().chain(members.into_iter().map(Some)) {
            let label = m.map_or(t!("Usual"), |m| s.settings.label(m));
            let account = m.map(|m| m.account);
            let r = ui.key(account.map_or(0, |id| id + 1), |ui| {
                option(ui, look, label, own == m, |_| {})
            });
            items.push(r);
            if r.clicked() {
                p.account = account;
                s.send(Msg::Dismiss)
            }
        }
    })
}

fn mode_row(ui: &mut Ui<'_>, s: &State, look: &Look, p: &mut Project) {
    let open = s.project.menu == Some(ProjectMenu::Mode);
    let auto_edit = p.agent.is_some_and(Agent::auto_edit);
    let label = |mode| mode_label(mode, auto_edit);
    let value = p.mode.map_or(t!("Usual"), label);
    let r = choice(ui, look, t!("Permissions"), value, open, |_| {});
    choice_menu(ui, s, look, r, ProjectMenu::Mode, |ui| {
        let modes = [Mode::ReadOnly, Mode::Ask, Mode::Auto].map(Some);
        for (k, mode) in [None].into_iter().chain(modes).enumerate() {
            let label = mode.map_or(t!("Usual"), label);
            if ui
                .key(k, |ui| {
                    option(ui, look, label, p.mode == mode, |ui| {
                        if let Some(mode) = mode {
                            let (mark, tone) = mode_symbol(mode);
                            symbol(ui, look, mark, 12., tone)
                        }
                    })
                })
                .clicked()
            {
                p.mode = mode;
                s.send(Msg::Dismiss)
            }
        }
    })
}

/// Runs the commands of the project. Several of them open a menu.
pub fn command_button(ui: &mut Ui<'_>, s: &State, look: &Look, i: usize) {
    let t = &s.stage.threads[i];
    let Some(p) = s.settings.project(t.home()) else {
        return;
    };
    let Some(first) = p.commands.first() else {
        return;
    };
    let running = |command: &str| {
        let mut rows = s.services.iter();
        rows.any(|row| row.runs(t.id, command) && row.end.is_none())
    };
    let run = |c: &nimbeam_core::ProjectCommand| Msg::Project(ProjectMsg::Run(t.id, c.clone()));
    let told = |c: &nimbeam_core::ProjectCommand| {
        if running(&c.command) {
            return (t!("Running"), ACCENT);
        }
        match s.command_result(&t.folder, &c.command) {
            None => ("", SOFT),
            Some((r, Some(true))) if r.code == 0 => (t!("Passed before the last changes"), SOFT),
            Some((_, Some(true))) => (t!("Failed before the last changes"), SOFT),
            Some((r, Some(false))) if r.code == 0 => (t!("Passed"), DONE),
            Some((r, None)) if r.code == 0 => (t!("Passed, later changes unknown"), SOFT),
            Some((_, None)) => (t!("Failed, later changes unknown"), SOFT),
            Some(_) => (t!("Failed"), FAULT),
        }
    };
    let tones = [ACCENT, FAULT, DONE];
    let has = |tone: &Tone| p.commands.iter().any(|c| told(c).1 == *tone);
    let tone = tones.into_iter().find(has).unwrap_or(SOFT);
    if p.commands.len() == 1 {
        let (result, _) = told(first);
        let label = t!("Run {name}", name = command_name(first));
        let label = match result {
            "" => label,
            _ => format!("{label}\n{result}"),
        };
        let r = toggle(ui, look, "play.fill", &label, false, tone);
        return on(s, r, || run(first));
    }
    let open = s.project.menu == Some(ProjectMenu::Commands);
    let r = toggle(ui, look, "play.fill", t!("Run a command"), open, tone);
    on(s, r, || {
        Msg::Project(ProjectMsg::Menu(ProjectMenu::Commands))
    });
    if open {
        ui.request_repaint_after(RESULT_AGE);
        let at = r.rect();
        let at = cpui::Rect::new(super::window::bar_menu(s, at, MENU_W), at.y, MENU_W, at.h);
        menu_at(ui, s, look, at, MENU_W, |ui| {
            for (k, c) in p.commands.iter().enumerate() {
                let (hint, tone) = told(c);
                let r = ui.key(k, |ui| {
                    menu_row(ui, look, false).children(|ui| {
                        menu_mark(ui, look, "play.fill", tone);
                        menu_text(ui, look, command_name(c), INK, Face::Regular);
                        // The name has priority over when the result was true.
                        let short = match s.command_result(&t.folder, &c.command) {
                            Some((r, Some(true) | None)) if !running(&c.command) && r.code == 0 => {
                                t!("Passed earlier")
                            }
                            Some((_, Some(true) | None)) if !running(&c.command) => {
                                t!("Failed earlier")
                            }
                            _ => hint,
                        };
                        if !short.is_empty() {
                            caption(ui, look, short, 12., Face::Regular, FAINT);
                        }
                        let r = action(ui, command_name(c), false, MENU_H);
                        if short != hint {
                            hint_label(ui, look, &r, hint, "");
                        }
                        r
                    })
                });
                on(s, r, || run(c))
            }
        })
    }
}

/// The end of a failed setup over the transcript. Returns the height of its card.
pub fn setup_card(ui: &mut Ui<'_>, s: &State, thread: u64, look: &Look) -> f32 {
    let copies = &s.project.copies;
    let Some((c, error)) = copies.iter().find_map(|c| match &c.step {
        SetupStep::Failed(error) if c.thread == thread => Some((c, error)),
        _ => None,
    }) else {
        return 0.;
    };
    let alpha = arriving(ui);
    let (_, card) = surface(ui.column(), look, 14., alpha)
        .w_fill()
        .max_w(look.column)
        .p(12)
        .gap(10)
        .children_with_response(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                caption(ui, look, t!("Setup did not finish"), 13., Face::Medium, INK);
                caption(ui, look, &error.reason, 12., Face::Regular, FAULT).w_fill();
            });
            ui.scroll()
                .w_fill()
                .max_h(150)
                .rounded(look.radius(8.))
                .bg(look.color(MIST))
                .px(10)
                .py(8)
                .children(|ui| {
                    let mut text = format!("$ {}", c.command);
                    if !error.output.is_empty() {
                        text += "\n";
                        text += &error.output
                    }
                    ink(ui, look, &text, 12., Face::Mono, INK, false).selectable();
                });
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let (note, label) = if c.cue.is_some() {
                    (t!("The cue waits."), t!("Schedule anyway"))
                } else {
                    (t!("Your prompt was not sent."), t!("Send anyway"))
                };
                caption(ui, look, note, 12., Face::Regular, SOFT).w_fill();
                let r = chip(ui, look, label, |ui| {
                    symbol(ui, look, "arrow.up", 11., SOFT)
                });
                on(s, r, || Msg::Project(ProjectMsg::Send(thread)))
            });
        });
    card.rect().h
}
