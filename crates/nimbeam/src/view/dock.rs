use super::{
    mentions::mention_menu,
    menus::{ensemble, mode_button, model_button},
    queue::{attachments, pending_prompts, revision_tools},
    review::own_copy,
    theme::{Face, caption, ink},
    usage::{METER_W, cue_button, meters, right_aligned},
    widgets::*,
};
use crate::{
    terminal::{service::ServiceRow, tab::TabEnd},
    *,
};
use cpui::{Color, Key, KeyCode, Response, Sizing, Ui};
use nimbeam_locale::{mark, t, tr};
use std::ops::Range;

/// The prompt field as it was in the last pass.
#[derive(Default)]
pub struct PromptField {
    field: Option<Response>,
    fixed_height: f32,
    selection: Range<usize>,
}

pub(super) fn prompt_card<'u, 'a>(ui: &'u mut Ui<'a>, look: &Look) -> cpui::Container<'u, 'a> {
    let edge = if ui.files_hovering() { ACCENT } else { LINE };
    ui.column()
        .w_fill()
        .p(look.spacing(10.))
        .gap(look.spacing(6.))
        .rounded(look.radius(18.))
        .border(1, look.color(edge))
        .bg(look.color(PAPER))
        .shadow(18, 4, Color::hex(0).alpha(0.06))
}

pub(super) fn folder_choice(ui: &mut Ui<'_>, look: &Look, name: &str) -> Response {
    let width = (ui.available_width() - 72.).max(80.);
    let r = menu_item(ui, look, false, 8.)
        .max_w(width)
        .h(26)
        .gap(6)
        .children(|ui| {
            symbol(ui, look, "folder", 13., SOFT);
            caption(ui, look, name, 12., Face::Medium, SOFT);
            action(ui, name, false, 26.)
        });
    if r.rect().w >= width {
        hint_label(ui, look, &r, name, "");
    }
    r
}

/// Draws the prompt box and returns the height it takes.
pub fn dock(ui: &mut Ui<'_>, s: &mut State, scene: &mut Scene, fixed: f32) -> f32 {
    let Scene {
        look, prompt, feed, ..
    } = scene;
    let look = &*look;
    let pad = column_pad(look, 0., 20., 0.);
    let mut side = 0.;
    let mut room = ui.window_size().1 - fixed - pad.bottom - prompt.fixed_height;
    if s.current.is_some_and(|id| s.terminals.contains(&id)) {
        room -= crate::terminal::MIN_HEIGHT
    }
    let (_, card) = ui.row().w_fill().padding(pad).children(|ui| {
        let fresh = s.current.is_none();
        let tray = ui.column().w_fill().rounded(look.radius(18.));
        let tray = tray.when(fresh, |tray| tray.bg(look.color(MIST)));
        tray.children(|ui| {
            let card = prompt_card(ui, look);
            let card = card.children_with_response(|ui| {
                let field = prompt.field.map_or(0., |r| r.rect().h);
                side = super::side::side_notes(ui, s, look, room - field);
                super::pull::pull_news(ui, s, look);
                board(ui, s, look);
                pending_prompts(ui, s, look);
                attachments(ui, s, look, &mut feed.pick.media);
                let room = room - side.min(super::side::SIDE_BUTTONS);
                ui.key("prompt", |ui| prompt_field(ui, s, look, prompt, room));
                ui.row()
                    .w_fill()
                    .h(28)
                    .gap(2)
                    .items_center()
                    .children(|ui| tools(ui, s, look))
            });
            if fresh {
                place(ui, s, look)
            }
            card
        })
    });
    let height = card.rect().h - side - prompt.field.map_or(0., |r| r.rect().h);
    if prompt.fixed_height != height {
        prompt.fixed_height = height;
        ui.request_repaint()
    }
    if card.clicked()
        && let Some(field) = &prompt.field
    {
        ui.focus(field)
    }
    if s.mentioning() {
        mention_menu(ui, s, look, card.rect())
    }
    card.rect().h + pad.bottom
}

/// What the extensions of the agent show, as they wrote it.
fn board(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let board = s.current.and_then(|id| s.stage.boards.get(&id));
    let Some(board) = board.filter(|board| !board.is_empty() && s.sending.revision.is_none())
    else {
        return;
    };
    let list = ui.scroll().w_fill().max_h(96).px(7).gap(2);
    list.children(|ui| {
        for (key, text) in board {
            ui.key(key, |ui| {
                let text = ink(ui, look, text, 12., Face::Mono, SOFT, false);
                text.w_fill().selectable();
            })
        }
    });
}

/// Where a new thread works, under the prompt box.
fn place(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let row = ui.row().w_fill().h(36).px(10).gap(2).items_center();
    row.children(|ui| {
        let name = if s.setup.folder.is_empty() {
            t!("Choose folder").into()
        } else {
            project_name(&s.settings, &s.setup.folder)
        };
        let r = folder_choice(ui, look, &name);
        on(s, r, || Msg::Folder);
        let remote = nimbeam_core::is_remote(&s.setup.folder);
        let r = toggle(ui, look, "server", tr(FAR_FOLDER), remote, SOFT);
        on(s, r, || Msg::Host(HostMsg::Open));
        own_copy(ui, s, look)
    })
}

pub(super) fn prompt_input(
    ui: &mut Ui<'_>,
    text: &mut String,
    hint: &str,
    size: f32,
    rows: u32,
) -> Response {
    let theme = cpui::Theme {
        radius: 0.,
        control_height: (size * 1.5).round() + 12.,
        ..super::common::multiline_theme(ui, size)
    };
    // The card supplies the border while the field keeps its internal padding.
    ui.row().w_fill().overflow_hidden().children(|ui| {
        ui.row().w_fill().m(-1).ml(-8).children(|ui| {
            let r = ui.with_theme(theme, |ui| {
                ui.textarea(text)
                    .multiline(1)
                    .max_rows(rows)
                    .placeholder(hint)
                    .aria_label(t!("Prompt"))
                    .w_fill()
                    .response()
            });
            still(ui, &r);
            r
        })
    })
}

fn prompt_field(ui: &mut Ui<'_>, s: &mut State, look: &Look, last: &mut PromptField, room: f32) {
    let mut messages = vec![];
    if last.field.is_some_and(|r| r.focused()) && ui.input().preedit.is_empty() {
        for key in ui.input().shortcuts.clone() {
            let escape = key.key == KeyCode::Named(Key::Escape);
            let msg = prompt_key(s, key.key, key.mods).or_else(|| {
                // The field would give up the focus.
                escape.then(|| window_keys(s, key)).flatten()
            });
            let msg = msg.or_else(|| {
                let paste = key == cpui::Shortcut::command('v') && ui.clipboard_image().is_some();
                paste.then_some(Msg::Compose(Writing::Paste))
            });
            let Some(msg) = msg else { continue };
            if let KeyCode::Named(key) = key.key {
                ui.take_key(key);
            }
            messages.push(msg)
        }
    }
    let hint = prompt_hint(s);
    let suggested = s.suggestion().map(String::from);
    let font = look.font(look.size, Face::Regular, true);
    let rows = ((room - 10.) / (font.size * 1.5).round()).clamp(1., 8.) as u32;
    let mut text = std::mem::take(&mut s.composer.field);
    let mut before = last.field.and_then(|field| {
        let edits = s.composer.pending.take()?;
        for (range, value) in edits.changes {
            ui.replace_text(&field, range, &value)
        }
        last.selection = s.composer.selection.clone();
        ui.select_text(&field, last.selection.clone());
        Some(edits.before)
    });
    let r = ui.row().w_fill().items_end().children(|ui| {
        let r = prompt_input(
            ui,
            before.as_mut().unwrap_or(&mut text),
            &hint,
            font.size,
            rows,
        );
        if let Some(text) = &suggested {
            let r = suggestion_key(ui, look, text);
            on(s, r, || Msg::Compose(Writing::Suggested))
        }
        if SPEECH && s.sending.revision.is_none() {
            // As wide as the send button below it, and level with the last line.
            ui.row().w(28).pb(2).children(|ui| {
                let listening = s.composer.voice.is_some();
                let tone = if listening { FAULT } else { FAINT };
                let r = toggle(ui, look, "mic", t!("Voice input"), listening, tone);
                on(s, r, || Msg::Compose(Writing::Speak))
            });
        }
        r
    });
    let mut edited = r.changed();
    if let Some(value) = before
        && edited
    {
        edited = value != text;
        text = value
    }
    s.composer.field = text;
    let range = ui
        .text_selection(&r)
        .map_or(last.selection.clone(), |at| at.range());
    if edited {
        s.composer.pending = None;
        s.send(Msg::Compose(Writing::Edited(range.clone())));
        last.selection = range
    } else if s.composer.selection != last.selection || s.composer.pending.is_some() {
        // The state has replaced the text or moved the caret.
        last.selection = s.composer.selection.clone();
        ui.select_text(&r, last.selection.clone())
    } else {
        s.composer.selection = range.clone();
        last.selection = range
    }
    claim(ui, s, &r, Focus::Composer);
    last.field = Some(r);
    for msg in messages {
        s.send(msg)
    }
}

/// The key that takes the suggested prompt, at the end of the field.
pub fn suggestion_key(ui: &mut Ui<'_>, look: &Look, text: &str) -> Response {
    ui.row().h(28).pb(2).items_center().children(|ui| {
        let r = chip(ui, look, "Tab", |_| {});
        hint_label(ui, look, &r, text, "");
        r
    })
}

fn tools(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if let Some(r) = &s.sending.revision {
        revision_tools(ui, s, look, r.ticket);
        return;
    }
    let lead = s.setup.lead();
    if !s.stage.available.is_empty() || s.lead_offered() {
        let r = square(ui, look, s.settings.label(lead), s.choosing, |ui| {
            face(ui, s, look, lead.agent, 18.);
        });
        on(s, r, || Msg::Ensemble);
        if s.choosing {
            ensemble(ui, s, look, r.rect())
        }
    } else {
        let r = toggle(ui, look, "plus", t!("Add agent"), false, ACCENT);
        on(s, r, || Msg::Settings(true))
    }
    ui.row()
        .px(4)
        .children(|ui| ui.row().size(1, 14).bg(look.color(LINE)).children(|_| {}));
    orchestra_button(ui, s, look);
    mode_button(ui, s, look);
    let r = icon_button(ui, look, "paperclip", t!("Attach files"));
    on(s, r, || Msg::Compose(Writing::Attach));
    // Its width changes with the model, so no other button follows it.
    model_button(ui, s, look);
    ui.row().w(Sizing::FILL).children(|_| {});
    if s.halting() && !s.composer.field.is_empty() {
        let text = t!("{keys} again", keys = shortcut(s, "Close or stop"));
        caption(ui, look, &text, 12., Face::Regular, FAULT);
    }
    cue_button(ui, s, look);
    services(ui, s, look);
    meters(ui, s, look);
    send_button(ui, s, look)
}

/// Who plays the next prompt: one agent, the ensemble with a score of the conductor, or a workflow.
fn orchestra_button(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let (orchestra, workflow) = (s.setup.orchestra, &s.setup.workflow);
    let open = s.flow.menu == Some(FlowMenu::Prompt);
    let used = orchestra || !workflow.is_empty();
    let label = if workflow.is_empty() {
        t!("Orchestra")
    } else {
        workflow
    };
    let tone = if used { ACCENT } else { FAINT };
    let r = square(ui, look, label, open || used, |ui| {
        let mark = if workflow.is_empty() {
            "orchestra"
        } else {
            Section::Workflows.icon()
        };
        symbol(ui, look, mark, 15., tone)
    });
    on(s, r, || Msg::Flow(FlowMsg::Choose));
    if !open {
        return;
    }
    menu_at(ui, s, look, r.rect(), super::menus::CHOICE_W, |ui| {
        let r = menu_row(ui, look, false).children(|ui| {
            menu_mark(ui, look, "orchestra", SOFT);
            menu_text(ui, look, t!("Orchestra"), INK, Face::Regular);
            menu_check(ui, look, orchestra);
            action(ui, t!("Orchestra"), orchestra, MENU_H)
        });
        on(s, r, || Msg::Orchestra(!orchestra));
        if !s.settings.workflows.is_empty() {
            menu_rule(ui, look)
        }
        for (i, w) in s.settings.workflows.iter().enumerate() {
            let chosen = w.name == *workflow;
            let broken = w.problem().is_some();
            let r = ui.key(i, |ui| {
                menu_row(ui, look, false).children(|ui| {
                    menu_mark(ui, look, "arrow.triangle.branch", SOFT);
                    menu_text(ui, look, &w.name, INK, Face::Regular);
                    if broken {
                        symbol(ui, look, "exclamationmark.circle.fill", 12., FAULT)
                    }
                    menu_check(ui, look, chosen);
                    action(ui, &w.name, chosen, MENU_H)
                })
            });
            on(s, r, || {
                Msg::Flow(if broken {
                    FlowMsg::Show(i)
                } else if chosen {
                    FlowMsg::Use(String::new())
                } else {
                    FlowMsg::Use(w.name.clone())
                })
            })
        }
        let r = add_item(ui, look, t!("Add workflow"));
        on(s, r, || Msg::Flow(FlowMsg::Add))
    })
}

/// The services agents started in the open conversation, as a count that opens their list.
fn services(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let mine =
        |row: &&ServiceRow| Some(row.thread) == s.current.map(u128::from) && row.title.is_none();
    if !s.services.iter().any(|row| mine(&row)) {
        return;
    }
    let rows = s.services.iter().filter(mine);
    let count = rows.filter(|row| row.end.is_none()).count();
    let open = s.meters.open == Some(Meter::Services);
    let label = t!("Services, {count} running", count);
    let tone = if count > 0 { ACCENT } else { FAINT };
    let r = square(ui, look, &label, open, |ui| {
        ui.row().gap(2).items_center().children(|ui| {
            symbol(ui, look, "terminal", 13., tone);
            caption(ui, look, &count.to_string(), 11., Face::Medium, tone);
        });
    });
    on(s, r, || Msg::Meter(MeterMsg::Open(Meter::Services)));
    if !open {
        return;
    }
    let at = right_aligned(r.rect(), METER_W);
    menu_at(ui, s, look, at, METER_W, |ui| {
        for row in s.services.iter().filter(mine) {
            ui.key(("service", row.id), |ui| {
                ui.row().w_fill().items_center().children(|ui| {
                    let r = menu_row(ui, look, false).w(Sizing::FILL).children(|ui| {
                        menu_mark(ui, look, "terminal", SOFT);
                        let running = row.end.is_none();
                        let tone = if running { INK } else { FAINT };
                        caption(ui, look, &row.command, 12.5, Face::Mono, tone).w_fill();
                        if let Some(TabEnd::Exited(code)) = row.end {
                            caption(
                                ui,
                                look,
                                &t!("Exit {code}", code),
                                12.,
                                Face::Regular,
                                FAINT,
                            );
                        }
                        action(ui, &row.command, false, MENU_H)
                    });
                    on(s, r, || Msg::Meter(MeterMsg::ShowService(row.id)));
                    let (icon, label) = if row.end.is_none() {
                        ("stop.fill", t!("Stop service"))
                    } else {
                        ("xmark", t!("Remove"))
                    };
                    let r = reveal_actions(ui, r.hovered() || r.focused())
                        .children(|ui| text_button(ui, look, icon, label));
                    on(s, r, || Msg::Meter(MeterMsg::StopService(row.id)))
                })
            });
        }
    });
}

/// Sends the prompt, or stops the run while there is nothing to send.
fn send_button(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let busy = s.current.is_some_and(|id| s.stage.busy(id));
    let waiting = !busy && s.at().is_some_and(|i| !s.stage.threads[i].queue.is_empty());
    let stop = busy && !s.ready();
    let label = match (busy, waiting && !s.ready()) {
        _ if stop => mark!("Stop"),
        (true, _) => mark!("Queue prompt"),
        (_, true) => mark!("Send next prompt"),
        _ => mark!("Send"),
    };
    let (rest, over, down) = if stop && s.halting() {
        (FAULT, FAULT, FAULT)
    } else if stop || s.ready() || waiting {
        (INK, INK_HOVER, SOFT)
    } else {
        (LINE, LINE, LINE)
    };
    let shown = tr(label);
    let r = send_circle(ui, look, shown, (rest, over, down), stop, false);
    hint_label(ui, look, &r, shown, &shortcut(s, label));
    // The second click of a double click on "Send" does not stop the run.
    if !stop || s.now_ms >= s.activity.sent_ms + 500 {
        on(s, r, || if stop { Msg::Stop } else { Msg::Send })
    }
}

pub(super) fn send_circle(
    ui: &mut Ui<'_>,
    look: &Look,
    label: &str,
    (rest, over, down): (Tone, Tone, Tone),
    stop: bool,
    sending: bool,
) -> Response {
    ui.row()
        .size(28, 28)
        .center()
        .rounded(look.radius(14.))
        .bg(look.color(rest))
        .hover(|s| s.bg(look.color(over)))
        .active(|s| s.bg(look.color(down)))
        .children(|ui| {
            if sending {
                spinner(ui, look, 14., PAPER, t!("Sending"))
            } else {
                let (mark, size) = if stop {
                    ("stop.fill", 13.)
                } else {
                    ("arrow.up", 14.)
                };
                symbol(ui, look, mark, size, PAPER);
            }
            action(ui, label, false, 28.)
        })
}
