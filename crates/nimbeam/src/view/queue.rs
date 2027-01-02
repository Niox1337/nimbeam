use super::usage::cue_line;
use super::{
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Key, Shortcut, Sizing, Ui};
use nimbeam_core::{Media, headline, media};
use nimbeam_locale::t;

/// Prompts that wait for the running turn, and timed ones. They can be dragged into another order.
pub fn pending_prompts(ui: &mut Ui<'_>, s: &mut State, look: &Look) {
    let Some(t) = s.at().map(|i| &s.stage.threads[i]) else {
        return;
    };
    if t.queue.is_empty() && t.cues.is_empty() {
        return;
    }
    let drag = s
        .sending
        .drag
        .as_ref()
        .filter(|d| d.thread == t.id && d.moved);
    let landing = drag.and_then(|d| s.stage.prompts.destination(t, d.before));
    let rows = t.cues.len() + t.queue.len();
    let area = ui.scroll().w_fill().h((rows.min(2) as f32) * QUEUE_H);
    let (_, area) = area.children_with_response(|ui| {
        for cue in &t.cues {
            ui.key(("cue", cue.id), |ui| cue_line(ui, s, look, t.id, cue))
        }
        for (k, item) in t.queue.iter().enumerate() {
            let sending = s.stage.prompts.sending(t.id) == Some(item.id);
            let editing = s.stage.prompts.editing.get(&t.id) == Some(&item.id);
            let held = drag.is_some_and(|d| d.ticket == item.id);
            let mut text = headline(&item.prompt.request(), 100);
            if let Some(id) = item.prompt.from {
                text = format!("{}: {text}", s.sender(t, id))
            }
            ui.key(item.id, |ui| {
                let show = ui.local("show", || false);
                let (focused, area) = ui
                    .row()
                    .w_fill()
                    .h(QUEUE_H)
                    .items_center()
                    .focus_within(|r| r.bg(look.color(MIST)))
                    .children_with_response(|ui| {
                        let line = menu_item(ui, look, editing || held, 4.);
                        let r = line.w(Sizing::FILL).h_fill().gap(6).children(|ui| {
                            let tone = if held { ACCENT } else { FAINT };
                            lead_mark(ui, |ui| {
                                symbol(
                                    ui,
                                    look,
                                    if sending {
                                        "arrow.turn.down.right"
                                    } else if editing {
                                        "pencil"
                                    } else {
                                        "arrow.uturn.backward"
                                    },
                                    12.,
                                    tone,
                                )
                            });
                            caption(ui, look, &text, 12., Face::Regular, SOFT).w_fill();
                            for (edge, top) in [(k, 0.), (k + 1, QUEUE_H - 1.)] {
                                if landing == Some(edge) {
                                    ui.row()
                                        .absolute()
                                        .top(top)
                                        .left(22)
                                        .right(4)
                                        .h(1)
                                        .bg(look.color(ACCENT))
                                        .children(|_| {})
                                }
                            }
                            let label = t!("Edit queued prompt: {text}", text);
                            action(ui, &label, editing, QUEUE_H)
                        });
                        if !sending && !editing {
                            dragging(ui, s, t.id, item.id, &r);
                            reorder(ui, s, &t.queue, t.id, k, &r)
                        }
                        let steers = s.stage.can_steer(t.id, item);
                        ui.row()
                            .opacity(if show || held || steers { 1. } else { 0. })
                            .hover(|r| r.opacity(1.))
                            .focus_within(|r| r.opacity(1.))
                            .children(|ui| {
                                if steers {
                                    let label = t!(
                                        "Steer {name}",
                                        name = s.settings.label(item.setup.lead())
                                    );
                                    let r = icon_button(ui, look, "arrow.turn.down.right", &label);
                                    on(s, r, || Msg::Prompt(PromptMsg::Steer(t.id, item.id)))
                                } else {
                                    ui.row().size(28, 1).children(|_| {})
                                }
                                if !sending && !editing {
                                    let label = t!("Ask on the side");
                                    let r = icon_button(ui, look, "text.bubble", label);
                                    on(s, r, || Msg::Side(SideMsg::Ask(Some(item.id))))
                                }
                                if sending || editing {
                                    ui.row().size(28, 1).children(|_| {})
                                } else {
                                    let r =
                                        icon_button(ui, look, "xmark", t!("Remove queued prompt"));
                                    on(s, r, || {
                                        Msg::Compose(Writing::Remove(Removal::Queued(item.id)))
                                    })
                                }
                            });
                        r.focused()
                    });
                let over = area.hovered() || focused;
                if show != over {
                    ui.local_mut("show", || false, |show| *show = over);
                    ui.request_repaint()
                }
            })
        }
    });
    let offset = ui.scroll_offset(&area);
    let held = ui.input().down || ui.input().released;
    let next = scroll_queue(s, area.rect(), offset, held, now_ns());
    if next != offset {
        ui.set_scroll_offset(&area, next)
    }
}
/// Reports the pointer to the state, which moves the prompt or treats the press as a click.
fn dragging(ui: &Ui<'_>, s: &State, thread: u64, ticket: u64, r: &cpui::Response) {
    let input = ui.input();
    let held = s
        .sending
        .drag
        .as_ref()
        .is_some_and(|d| d.thread == thread && d.ticket == ticket);
    let kind = if input.pressed && r.pressed() {
        DragKind::Start
    } else if !held {
        // The keyboard and assistive tools click without a pointer.
        if r.clicked() && !input.released && s.sending.revision.is_none() {
            s.send(Msg::Compose(Writing::Take(ticket)))
        }
        return;
    } else if input.cancel {
        DragKind::Cancel
    } else if input.released {
        DragKind::End
    } else {
        DragKind::Move
    };
    let Some((x, y)) = ui.pointer() else { return };
    let from = s.sending.drag.as_ref().map_or(y, |d| d.y);
    s.send(Msg::Prompt(PromptMsg::Drag(
        thread,
        ticket,
        DragEvent {
            kind,
            rect: r.rect(),
            x,
            y,
            dx: 0.,
            dy: y - from,
        },
    )))
}
fn reorder(
    ui: &Ui<'_>,
    s: &State,
    queue: &[nimbeam_core::Queued],
    thread: u64,
    k: usize,
    r: &cpui::Response,
) {
    if !r.focused() {
        return;
    }
    let ticket = queue[k].id;
    let before = if k > 0 && ui.shortcut_pressed(Shortcut::new(Key::Up).alt()) {
        Some(queue[k - 1].id)
    } else if k + 1 < queue.len() && ui.shortcut_pressed(Shortcut::new(Key::Down).alt()) {
        queue.get(k + 2).map(|q| q.id)
    } else {
        return;
    };
    s.send(Msg::Prompt(PromptMsg::Move(thread, ticket, before)))
}

/// The files that go with the next prompt. Pictures and videos are shown small.
pub fn attachments(ui: &mut Ui<'_>, s: &State, look: &Look, shelf: &mut Shelf) {
    const THUMB: (f32, f32) = (64., 36.);
    let files = &s.composer.files;
    if files.is_empty() {
        return;
    }
    ui.scroll().w_fill().max_h(50).children(|ui| {
        ui.flow().w_fill().gap(4).children(|ui| {
            for path in files {
                let seen = matches!(media(path), Some(Media::Picture | Media::Video));
                let sight = if seen {
                    shelf.local(path, THUMB.0, ui.scale_factor())
                } else {
                    Sight::Missing
                };
                let (height, pad) = match sight {
                    Sight::Missing => (24., 8.),
                    _ => (THUMB.1 + 8., 4.),
                };
                ui.key(path, |ui| {
                    let (_, chip) = ui
                        .row()
                        .max_w(150)
                        .h(height)
                        .pl(pad)
                        .items_center()
                        .rounded(look.radius(7.))
                        .bg(look.color(MIST))
                        .children_with_response(|ui| {
                            match sight {
                                Sight::Picture(bitmap, (w, h)) => {
                                    let k = (THUMB.1 / h).min(1.);
                                    let frame = ui.row().size(w * k, h * k).overflow_hidden();
                                    frame.rounded(look.radius(5.)).children(|ui| {
                                        let image = ui.image(&bitmap).w(w * k).h(h * k);
                                        image.alt(folder_name(path));
                                    });
                                }
                                Sight::Loading(_) => {
                                    let room = ui.row().size(THUMB.0, THUMB.1).center();
                                    room.children(|ui| symbol(ui, look, "photo", 15., FAINT));
                                }
                                Sight::Missing => {
                                    caption(ui, look, folder_name(path), 12., Face::Regular, SOFT);
                                }
                            }
                            let r = ui
                                .row()
                                .size(22, 24)
                                .center()
                                .rounded(look.radius(7.))
                                .hover(|s| s.bg(look.color(HOVER)))
                                .active(|s| s.bg(look.color(look.chosen())))
                                .children(|ui| {
                                    symbol(ui, look, "xmark", 10., SOFT);
                                    action(ui, &t!("Remove attachment: {path}", path), false, 24.)
                                });
                            on(s, r, || {
                                Msg::Compose(Writing::Remove(Removal::File(path.clone())))
                            })
                        });
                    hint_label(ui, look, &chip, path, "");
                });
            }
        })
    })
}

/// The tools while a queued prompt is being edited.
pub fn revision_tools(ui: &mut Ui<'_>, s: &State, look: &Look, ticket: u64) {
    let Some(t) = s.at().map(|i| &s.stage.threads[i]) else {
        return;
    };
    if let Some(item) = t.queue.iter().find(|q| q.id == ticket) {
        let setup = &item.setup;
        face(ui, s, look, setup.conductor, 18.);
        let mut label = s.settings.label(setup.lead()).to_owned();
        if !setup.model.is_empty() {
            label += " · ";
            label += &setup.model
        }
        label += " · ";
        label += super::menus::mode_label(setup.mode, setup.conductor.auto_edit());
        ui.row().size(4, 1).children(|_| {});
        caption(ui, look, &label, 12., Face::Regular, SOFT).w_fill();
    } else {
        ui.spacer()
    }
    let r = icon_button(ui, look, "paperclip", t!("Attach files"));
    on(s, r, || Msg::Compose(Writing::Attach));
    if s.stage.busy(t.id) {
        let r = icon_button(ui, look, "stop.fill", t!("Stop"));
        on(s, r, || Msg::Stop)
    }
    let r = icon_button(ui, look, "xmark", t!("Cancel edit"));
    on(s, r, || Msg::Prompt(PromptMsg::Cancel));
    let r = icon_button(ui, look, "checkmark", t!("Save queued prompt"));
    on(s, r, || Msg::Send)
}
