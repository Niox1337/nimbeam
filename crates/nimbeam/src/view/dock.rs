use super::{
    mentions::mention_menu,
    menus::{ensemble, mode_button, model_button},
    queue::{attachments, pending_prompts, revision_tools},
    review::own_copy,
    theme::{Face, caption},
    usage::{METER_W, cue_button, meters, right_aligned},
    widgets::*,
};
use crate::{
    terminal::{service::ServiceRow, tab::TabEnd},
    *,
};
use cpui::{Color, Key, KeyCode, Response, Sizing, Ui};
use std::ops::Range;

/// The prompt field as it was in the last pass.
#[derive(Default)]
pub struct PromptField {
    field: Option<Response>,
    selection: Range<usize>,
}

pub fn dock(ui: &mut Ui<'_>, s: &mut State, scene: &mut Scene) {
    let Scene { look, prompt, .. } = scene;
    let look = &*look;
    let pad = column_pad(ui, look, 0., 20., 0.);
    let (_, card) = ui.row().w_fill().padding(pad).children(|ui| {
        ui.column()
            .w_fill()
            .p(10)
            .gap(6)
            .rounded(look.radius(18.))
            .border(1, look.color(LINE))
            .bg(look.color(PAPER))
            .shadow(18, 4, Color::hex(0).alpha(0.06))
            .children_with_response(|ui| {
                pending_prompts(ui, s, look);
                attachments(ui, s, look);
                prompt_field(ui, s, look, prompt);
                ui.row()
                    .w_fill()
                    .h(28)
                    .gap(2)
                    .items_center()
                    .children(|ui| tools(ui, s, look))
            })
    });
    if s.mentioning() {
        mention_menu(ui, s, look, card.rect())
    }
}

fn prompt_field(ui: &mut Ui<'_>, s: &mut State, look: &Look, last: &mut PromptField) {
    let mut messages = vec![];
    if last.field.is_some_and(|r| r.focused()) {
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
    let font = look.font(look.size, Face::Regular, true);
    let theme = cpui::Theme {
        font_size: font.size,
        ..ui.theme()
    };
    let mut text = std::mem::take(&mut s.composer.field);
    let r = ui.row().w_fill().px(5).pt(4).pb(6).children(|ui| {
        ui.with_theme(theme, |ui| {
            ui.textarea(&mut text)
                .multiline(1)
                .max_rows(8)
                .unframed()
                .placeholder(&hint)
                .aria_label("Prompt")
                .w_fill()
                .response()
        })
    });
    s.composer.field = text;
    let range = ui
        .text_selection(&r)
        .map_or(last.selection.clone(), |at| at.range());
    if r.changed() {
        s.send(Msg::Compose(Writing::Edited(range.clone())));
        last.selection = range
    } else if s.composer.selection != last.selection {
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

fn tools(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if let Some(r) = &s.sending.revision {
        revision_tools(ui, s, look, r.ticket);
        return;
    }
    let lead = s.setup.lead();
    let known = s.stage.available.contains(&lead)
        || s.current.is_none() && s.composer.has_prompt() && !s.stage.available.is_empty();
    if known {
        let r = square(ui, look, s.settings.label(lead), s.choosing, |ui| {
            face(ui, s, look, lead.agent, 18.);
        });
        on(s, r, || Msg::Ensemble);
        if s.choosing {
            ensemble(ui, s, look, r.rect())
        }
    } else {
        let r = toggle(ui, look, "plus", "Add agent", false, ACCENT);
        on(s, r, || Msg::Settings(true))
    }
    model_button(ui, s, look);
    ui.row()
        .px(4)
        .children(|ui| ui.row().size(1, 14).bg(look.color(LINE)).children(|_| {}));
    let orchestra = s.setup.orchestra;
    let tone = if orchestra { ACCENT } else { FAINT };
    let r = toggle(ui, look, "orchestra", "Orchestra", orchestra, tone);
    on(s, r, || Msg::Orchestra(!orchestra));
    mode_button(ui, s, look);
    let r = icon_button(ui, look, "paperclip", "Attach files");
    on(s, r, || Msg::Compose(Writing::Attach));
    if s.current.is_none() {
        let r = if s.setup.folder.is_empty() {
            toggle(ui, look, "folder", "Choose folder", false, ACCENT)
        } else {
            chip(ui, look, folder_name(&s.setup.folder), |ui| {
                symbol(ui, look, "folder", 13., SOFT)
            })
        };
        on(s, r, || Msg::Folder);
        own_copy(ui, s, look)
    }
    ui.row().w(Sizing::FILL).children(|_| {});
    cue_button(ui, s, look);
    services(ui, s, look);
    meters(ui, s, look);
    send_button(ui, s, look)
}

/// The services of the open conversation, as a count that opens their list.
fn services(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let mine = |row: &&ServiceRow| Some(row.thread) == s.current;
    if !s.services.iter().any(|row| mine(&row)) {
        return;
    }
    let count = s.running_services(s.current);
    let open = s.meters.open == Some(Meter::Services);
    let label = format!("Services, {count} running");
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
                        let running = row.end.is_none();
                        let tone = if running { INK } else { FAINT };
                        caption(ui, look, &row.command, 12.5, Face::Mono, tone).w_fill();
                        if let Some(TabEnd::Exited(code)) = row.end {
                            caption(ui, look, &format!("Exit {code}"), 12., Face::Regular, FAINT);
                        }
                        action(ui, &row.command, false, MENU_H)
                    });
                    on(s, r, || Msg::Meter(MeterMsg::ShowService(row.id)));
                    let (icon, label) = if row.end.is_none() {
                        ("stop.fill", "Stop service")
                    } else {
                        ("xmark", "Remove")
                    };
                    let r = text_button(ui, look, icon, label);
                    on(s, r, || Msg::Meter(MeterMsg::StopService(row.id)))
                })
            });
        }
    });
}

fn send_button(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let busy = s.current.is_some_and(|id| s.stage.busy(id));
    let waiting = !busy && s.at().is_some_and(|i| !s.stage.threads[i].queue.is_empty());
    if busy {
        let r = icon_button(ui, look, "stop.fill", "Stop");
        on(s, r, || Msg::Stop)
    }
    let label = match (busy, waiting && !s.ready()) {
        (true, _) => "Queue prompt",
        (_, true) => "Send next prompt",
        _ => "Send",
    };
    let (rest, over, down) = if s.ready() || waiting {
        (INK, INK_HOVER, SOFT)
    } else {
        (LINE, LINE, LINE)
    };
    let r = ui
        .row()
        .size(28, 28)
        .center()
        .rounded(look.radius(14.))
        .bg(look.color(rest))
        .hover(|s| s.bg(look.color(over)))
        .active(|s| s.bg(look.color(down)))
        .children(|ui| {
            symbol(ui, look, "arrow.up", 14., PAPER);
            action(ui, label, false, 28.)
        });
    hint_label(ui, look, &r, label, &shortcut(s, label));
    on(s, r, || Msg::Send)
}
