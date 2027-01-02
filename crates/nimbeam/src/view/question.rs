use super::{
    code::{code_line, command, shell},
    inline::{Inline, inline_text},
    markdown::{Block, Kind, Reply},
    palettes::Tone,
    reply::render_row,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Color, Shortcut, Sizing, Ui};
use nimbeam_core::{Answer, FormAction, Question};
use nimbeam_locale::t;

/// The changes a request shows, with the text they were read from.
#[derive(Default)]
pub struct Asked {
    detail: String,
    reply: Reply,
    added: usize,
    removed: usize,
    script: Option<(String, Inline)>,
    marked: bool,
}
impl Asked {
    /// The lines of the request.
    pub fn read(&mut self, detail: &str) -> &[Block] {
        if self.script.is_none() && self.detail == detail {
            return &self.reply.blocks;
        }
        *self = Self {
            detail: detail.into(),
            ..Self::default()
        };
        let mut language = "";
        let (mut old, mut new) = (LexState::default(), LexState::default());
        for line in detail.trim_end_matches('\n').split('\n') {
            let side = |tone: Tone, state: &mut LexState| {
                Block::one(Kind::Diff(tone), code_line(line, language, state, false))
            };
            let block = match line.as_bytes().first() {
                Some(b'+') => {
                    self.added += 1;
                    side(ADDED, &mut new)
                }
                Some(b'-') => {
                    self.removed += 1;
                    side(REMOVED, &mut old)
                }
                Some(b' ') => side(MIST, &mut new),
                Some(b'@') => side(MIST, &mut LexState::default()),
                _ => {
                    language = file_language(line.split("  (").next().unwrap_or_default());
                    let text = inline_text(line, &Files::default(), INK);
                    let mut block = Block::one(Kind::Line(INK), text);
                    block.inset = 12.;
                    block
                }
            };
            self.reply.blocks.push(block)
        }
        &self.reply.blocks
    }
}

/// The oldest request of the open thread that waits for an answer. Returns the height of its card.
pub fn question(
    ui: &mut Ui<'_>,
    s: &State,
    thread: u64,
    look: &Look,
    asked: &mut Asked,
    shelf: &mut Shelf,
) -> f32 {
    let Some(at) = s.stage.question(thread) else {
        return 0.;
    };
    let q = &s.stage.questions[at];
    if s.focus == Some(Focus::Question(question_key(q))) {
        ui.clear_focus()
    }
    let form = q.ask.form || !q.ask.questions.is_empty();
    if form && !is_covered(s) {
        for (k, digit) in ('1'..='9').enumerate() {
            if ui.shortcut_pressed(Shortcut::new(digit)) {
                s.send(Msg::Activity(ActivityMsg::Digit(k)))
            }
        }
    }
    let (_, card) = ui.key(question_key(q), |ui| {
        let alpha = arriving(ui);
        surface(ui.column(), look, 14., alpha)
            .w_fill()
            .max_w(look.column)
            .when(form, |card| card.p(12).gap(8))
            .shadow(18, 4, Color::hex(0).alpha(0.1))
            .children_with_response(|ui| {
                if form {
                    enquiries(ui, s, q, look, shelf)
                } else {
                    approval(ui, s, q, look, asked)
                }
            })
    });
    card.rect().h
}

fn approval(ui: &mut Ui<'_>, s: &State, q: &Question, look: &Look, asked: &mut Asked) {
    if q.ask.changes {
        asked.read(&q.ask.detail);
    }
    let script = !q.ask.changes
        && [
            "bash",
            "sh",
            "shell",
            "zsh",
            "powershell",
            "pwsh",
            "Background service",
        ]
        .iter()
        .any(|name| q.ask.tool.eq_ignore_ascii_case(name));
    let (wanted, notes) = match q.ask.command_end {
        0 => (q.ask.detail.as_str(), ""),
        end => q.ask.detail.split_at(end),
    };
    if script {
        let folder = s.at().map_or("", |i| s.stage.threads[i].folder.as_str());
        if asked
            .script
            .as_ref()
            .is_none_or(|(path, body)| path != folder || body.text != wanted)
        {
            let body = shell(wanted, Some(folder));
            *asked = Asked {
                marked: body.runs.iter().any(|r| r.marks.strong),
                script: Some((folder.into(), body)),
                ..Asked::default()
            };
        }
    }
    let script = asked
        .script
        .as_ref()
        .filter(|_| script)
        .map(|(_, body)| body);
    let waiting = s
        .stage
        .questions
        .iter()
        .filter(|other| other.seat.thread == q.seat.thread)
        .count();
    let small = |ui: &mut Ui<'_>, text: &str| {
        caption(ui, look, text, 12., Face::Regular, FAINT);
    };
    let rule = |ui: &mut Ui<'_>| ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
    let head = ui.row().w_fill().h(42).px(12).gap(8).items_center();
    head.children(|ui| {
        face(ui, s, look, q.seat.agent, 18.);
        let tool = asked_tool(&q.ask);
        let label = if script.is_some() && asked.marked {
            t!("{tool}, review the underlined command parts", tool)
        } else {
            tool.to_owned()
        };
        caption(ui, look, tool, 13., Face::Medium, INK).aria_label(label);
        if script.is_some() && asked.marked {
            let (_, r) = ui.row().size(20, 20).center().children_with_response(|ui| {
                symbol(ui, look, "exclamationmark.circle.fill", 14., WAIT)
            });
            hint_label(ui, look, &r, t!("Review the underlined command parts"), "");
        } else {
            halo(ui, look, WAIT);
        }
        if q.changed_ns.is_some() {
            caption(ui, look, t!("Changed"), 12., Face::Medium, WAIT);
        }
        ui.row()
            .w(Sizing::FILL)
            .children(|ui| small(ui, &q.ask.child));
        if q.ask.changes {
            for (sign, count, tone) in [('+', asked.added, DONE), ('-', asked.removed, FAULT)] {
                if count > 0 {
                    let text = format!("{sign}{count}");
                    caption(ui, look, &text, 12., Face::Mono, tone);
                }
            }
        }
        if waiting > 1 {
            small(ui, &format!("1/{waiting}"))
        }
    });
    rule(ui);
    if q.ask.changes {
        // The room is the same for every patch, so that a later one does not move the buttons.
        let most = (ui.window_size().1 * 0.35).clamp(120., 320.);
        let line = look.line_height(
            ui.font_system(),
            look.font(look.size - 1., Face::Mono, false),
        );
        let rows = asked.reply.blocks.len();
        let height = if q.ask.patch.is_some() {
            most
        } else {
            (rows as f32 * line + 32.).min(most)
        };
        ui.column().w_fill().h(height).children(|ui| {
            ui.key((&q.ask.id, q.changed_ns), |ui| {
                ui.list(rows)
                    .estimated_row_height(line)
                    .fill()
                    .show(|ui, row| {
                        ui.column()
                            .w_fill()
                            .when(row == 0, |s| s.pt(8))
                            .children(|ui| {
                                let pick = &mut crate::select::Pick::default();
                                render_row(ui, look, pick, 0, &asked.reply, row, None);
                            });
                    });
            })
        });
    } else {
        let allowance = if q.ask.scope.is_empty() { 300. } else { 345. };
        let room = (ui.window_size().1 - allowance).clamp(90., 260.);
        let block = ui.scroll().w_fill().max_h(room);
        block.px(12).py(10).children(|ui| {
            if let Some(body) = script {
                command(ui, look, body, false);
                if !notes.is_empty() {
                    ink(ui, look, notes.trim(), 13., Face::Regular, SOFT, false)
                        .mt(8)
                        .w_fill()
                        .selectable();
                }
            } else {
                ink(ui, look, &q.ask.detail, 12.5, Face::Mono, INK, false)
                    .w_fill()
                    .selectable();
            }
        });
    }
    if !q.ask.scope.is_empty() && (!q.ask.by_tool || q.confirming) {
        let (scope, confirmation) = (&q.ask.scope, &q.ask.confirmation);
        let text = if q.confirming && !confirmation.is_empty() {
            confirmation.clone()
        } else if confirmation == scope {
            scope.clone()
        } else {
            t!("Always: {scope}", scope)
        };
        let tone = if q.confirming { INK } else { FAINT };
        ui.scroll().w_fill().max_h(62).px(12).pb(8).children(|ui| {
            ink(ui, look, &text, 12., Face::Regular, tone, false);
        })
    }
    rule(ui);
    let foot = ui.row().w_fill().p(8).gap(6).items_center().justify_end();
    let answer = |answer| Msg::Answer {
        seat: q.seat,
        id: q.ask.id.clone(),
        answer,
    };
    if !q.ask.permits.is_empty() {
        foot.flex_wrap().children(|ui| {
            if !(q.ask.permits.iter()).any(|p| p.kind.starts_with("reject")) {
                let r = answer_button(ui, look, "", t!("Deny"), false);
                on(s, r, || answer(Answer::Deny))
            }
            for (k, permit) in q.ask.permits.iter().enumerate() {
                let main = permit.kind == "allow_once";
                let r = ui.key(k, |ui| answer_button(ui, look, "", &permit.name, main));
                if permit.name.chars().count() > 60 {
                    // The button cuts a long name.
                    hint_label(ui, look, &r, &permit.name, "");
                }
                on(s, r, || {
                    Msg::Activity(ActivityMsg::Permit(q.seat, q.ask.id.clone(), k))
                })
            }
        });
        return;
    }
    let always = if q.ask.by_tool {
        t!("Allow in this thread")
    } else {
        t!("Always allow")
    };
    let confirm = |on| Msg::ConfirmAlways(q.seat, q.ask.id.clone(), on);
    foot.children(|ui| {
        if q.confirming {
            if q.ask.confirmation.is_empty() {
                let text = t!("The agent did not say how long this lasts");
                caption(ui, look, text, 12., Face::Regular, INK).w_fill();
            }
            let r = answer_button(ui, look, "", t!("Back"), false);
            on(s, r, || confirm(false));
            let r = answer_button(ui, look, "", always, true);
            on(s, r, || answer(Answer::Always));
            return;
        }
        let r = answer_button(ui, look, "deny", t!("Deny"), false);
        on(s, r, || answer(Answer::Deny));
        if !q.ask.rules.is_empty() {
            let r = answer_button(ui, look, "", always, false);
            on(s, r, || confirm(true))
        }
        let r = answer_button(ui, look, "allow", t!("Allow"), true);
        on(s, r, || answer(Answer::Allow))
    })
}

/// Shows the symbol `mark`, or the label when there is none.
fn answer_button(
    ui: &mut Ui<'_>,
    look: &Look,
    mark: &str,
    label: &str,
    main: bool,
) -> cpui::Response {
    let (rest, over, down, tone) = match (main, mark) {
        (true, _) => (INK, INK_HOVER, SOFT, PAPER),
        (_, "deny") => (HOVER, REMOVED, MIST, SOFT),
        _ => (HOVER, look.chosen(), MIST, INK),
    };
    let keys = look.shortcuts.get(match mark {
        "allow" => "Allow request",
        "deny" => "Deny request",
        _ => "",
    });
    let keys = keys.map_or("", String::as_str);
    let round = !mark.is_empty() && keys.is_empty();
    let button = ui.row().h(28).gap(6).center().rounded(look.radius(14.));
    let r = if round { button.w(28) } else { button.px(12) }
        .bg(look.color(rest))
        .hover(|s| s.bg(look.color(over)))
        .active(|s| s.bg(look.color(down)))
        .children(|ui| {
            if mark.is_empty() {
                caption(ui, look, label, 12., Face::Medium, tone);
            } else {
                symbol(ui, look, mark, 14., tone);
                if !round {
                    caption(ui, look, keys, 11., Face::Medium, tone);
                }
            }
            action(ui, label, false, 28.)
        });
    if !mark.is_empty() {
        hint_label(ui, look, &r, label, keys);
    }
    r
}

fn enquiries(ui: &mut Ui<'_>, s: &State, q: &Question, look: &Look, shelf: &mut Shelf) {
    let room = (ui.window_size().1 - 286.).clamp(100., 300.);
    ui.scroll().w_fill().max_h(room).gap(14).children(|ui| {
        if q.ask.form {
            ink(ui, look, &q.ask.detail, 13., Face::Medium, INK, false);
        }
        for i in 0..q.ask.questions.len() {
            ui.key(i, |ui| {
                ui.column()
                    .w_fill()
                    .gap(4)
                    .children(|ui| enquiry(ui, s, q, i, look, shelf))
            })
        }
    });
    ui.row().w_fill().gap(6).items_center().children(|ui| {
        face(ui, s, look, q.seat.agent, 18.);
        ui.spacer();
        let send = |action| Msg::Activity(ActivityMsg::Send(q.seat, q.ask.id.clone(), action));
        if q.ask.form {
            let r = answer_button(ui, look, "", t!("Decline"), false);
            on(s, r, || send(FormAction::Decline));
            let r = answer_button(ui, look, "", t!("Cancel"), false);
            on(s, r, || send(FormAction::Cancel))
        } else if q.cancels() {
            let r = answer_button(ui, look, "", t!("Cancel"), false);
            on(s, r, || send(FormAction::Cancel))
        }
        // Without a text field, a single choice is sent as it is made.
        if !q.ask.takes_one_choice() || q.ask.questions[0].custom {
            let ready = q.ask.questions.iter().all(|item| item.ready());
            let r = answer_button(ui, look, "", t!("Send"), ready);
            on(s, r, || send(FormAction::Accept))
        }
    })
}

fn enquiry(ui: &mut Ui<'_>, s: &State, q: &Question, i: usize, look: &Look, shelf: &mut Shelf) {
    let item = &q.ask.questions[i];
    if !item.header.is_empty() {
        caption(ui, look, &item.header, 12., Face::Medium, FAINT);
    }
    ink(ui, look, &item.text, 13., Face::Medium, INK, false);
    if item.options.iter().any(|option| option.picture().is_some()) {
        cards(ui, s, q, i, look, shelf)
    } else if item.options.iter().all(|option| option.preview.is_empty()) {
        options(ui, s, q, i, look);
    } else {
        ui.row().w_fill().gap(10).items_start().children(|ui| {
            let column = ui.column().w(Sizing::FILL).gap(4);
            let over = column.children(|ui| options(ui, s, q, i, look));
            // The preview stays while the pointer is on its way to it.
            let shown = ui.local_mut(
                "shown",
                || None,
                |shown| {
                    *shown = over.or(*shown);
                    *shown
                },
            );
            let shown = shown.or(item.selected.first().copied()).unwrap_or(0);
            let text = item.options.get(shown).map_or("", |option| &option.preview);
            ui.key(shown, |ui| {
                let block = ui.scroll().both_axes().w(Sizing::FILL).h(128);
                let block = block.rounded(look.radius(8.)).bg(look.color(MIST));
                block.px(10).py(8).children(|ui| {
                    let font = look.font(12., Face::Mono, false);
                    let fonts = ui.font_system();
                    let widths = text.lines().map(|line| fonts.measure(font, line).ceil());
                    let width = widths.fold(0., f32::max) + 1.;
                    let text = ink(ui, look, text, 12., Face::Mono, INK, false);
                    text.w(width).selectable();
                })
            })
        })
    }
    if !item.custom {
        return;
    }
    let hint = match item.kind.as_str() {
        "integer" => t!("Whole number"),
        "number" => t!("Number"),
        _ => t!("Your answer"),
    };
    let write = |text| {
        s.send(Msg::Activity(ActivityMsg::Write(
            q.seat,
            q.ask.id.clone(),
            i,
            text,
        )))
    };
    if item.lines {
        text_box(ui, look, hint, &item.own, 4, write);
        return;
    }
    let line = ui.row().w_fill().h(30).px(4).items_center();
    line.rounded(look.radius(7.))
        .bg(look.color(MIST))
        .children(|ui| field(ui, look, hint, &item.own, write));
}

/// The number of an option, or a check mark when it is chosen.
fn option_mark(ui: &mut Ui<'_>, look: &Look, k: usize, chosen: bool, multiple: bool) {
    let (ground, tone) = if chosen {
        (ACCENT, PAPER)
    } else {
        (HOVER, SOFT)
    };
    let corner = if multiple { 6. } else { 10. };
    let mark = ui.row().size(20, 20).center().rounded(look.radius(corner));
    mark.bg(look.color(ground)).children(|ui| {
        if chosen {
            symbol(ui, look, "checkmark", 11., tone)
        } else {
            digits(ui, look, &(k + 1).to_string(), 11., Face::Medium, tone);
        }
    });
}

/// The options of a question side by side, each with its picture above its name.
fn cards(ui: &mut Ui<'_>, s: &State, q: &Question, i: usize, look: &Look, shelf: &mut Shelf) {
    const GAP: f32 = 8.;
    let item = &q.ask.questions[i];
    let (room, count) = (ui.available_width(), item.options.len());
    let fitting = ((room + GAP) / (150. + GAP)).floor().max(1.) as usize;
    let columns = if count > fitting && count <= 4 && fitting > 1 {
        2
    } else {
        fitting.min(count).min(4)
    };
    let width = ((room - GAP * (columns - 1) as f32) / columns as f32).floor();
    let inner = width - 14.;
    let high = (inner * 0.625).round().clamp(80., 150.);
    for row in 0..count.div_ceil(columns) {
        let line = ui.row().w_fill().gap(GAP).pt(4).pb(4);
        line.items_stretch().children(|ui| {
            for k in (row * columns..count).take(columns) {
                let option = &item.options[k];
                let chosen = item.selected.contains(&k);
                let text = |text: &str| nimbeam_core::without_picture(text).into_owned();
                let (name, description) = (option.name(), text(&option.description));
                let preview = text(&option.preview);
                let (known, over) = ui.local(("card", k), || (high, false));
                let card = ui.column().w(width).p(6).gap(6).rounded(look.radius(10.));
                let line = look.color(if chosen { ACCENT } else { LINE });
                let card = card.border(1, line).bg(look.color(PAPER));
                let hover = look.color(HOVER);
                let (r, area) = card.hover(|s| s.bg(hover)).children_with_response(|ui| {
                    let stage = ui.row().w_fill().h(high).center().overflow_hidden();
                    let stage = stage.rounded(look.radius(6.)).bg(look.color(MIST));
                    let shown = stage.children(|ui| {
                        let link = option.picture()?;
                        let spot = (q.ask.id.as_str(), i);
                        match shelf.option(spot, k, link, inner, ui.scale_factor()) {
                            Sight::Picture(bitmap, (w, h)) => {
                                let part = (inner / w).min(high / h).min(1.);
                                let (w, h) = ((w * part).round(), (h * part).round());
                                ui.image(&bitmap).w(w).h(h).alt(&name);
                                Some(link)
                            }
                            _ => {
                                symbol(ui, look, "photo", 18., FAINT);
                                None
                            }
                        }
                    });
                    ui.row().w_fill().gap(8).items_start().children(|ui| {
                        option_mark(ui, look, k, chosen, item.multiple);
                        ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                            ink(ui, look, &name, 13., Face::Regular, INK, false);
                            for more in [&description, &preview] {
                                if !more.is_empty() {
                                    ink(ui, look, more, 12., Face::Regular, SOFT, false);
                                }
                            }
                        });
                    });
                    let label = format!("{name} {description}");
                    let label = if item.multiple {
                        t!("Toggle {text}", text = label.trim_end())
                    } else {
                        t!("Choose {text}", text = label.trim_end())
                    };
                    let r = action(ui, &label, chosen, known);
                    if let Some(link) = shown.filter(|_| over) {
                        let open = ui.row().absolute().right(10).top(10);
                        let open = open.rounded(look.radius(8.)).bg(look.color(PAPER));
                        let r = open.children(|ui| {
                            let label = t!("Open {name}", name);
                            icon_button(ui, look, "arrow.up.right", &label)
                        });
                        on(s, r, || {
                            Msg::Read(Read::Open(Destination::Link(link.into())))
                        })
                    }
                    r
                });
                let now = (area.rect().h, area.hovered() || r.focused());
                if now != (known, over) {
                    ui.local_mut(("card", k), || (high, false), |kept| *kept = now);
                    ui.request_repaint()
                }
                on(s, r, || {
                    Msg::Activity(ActivityMsg::Choose(q.seat, q.ask.id.clone(), i, k))
                })
            }
        });
    }
}

/// The options of a question. Returns the one under the pointer.
fn options(ui: &mut Ui<'_>, s: &State, q: &Question, i: usize, look: &Look) -> Option<usize> {
    let item = &q.ask.questions[i];
    let mut over = None;
    for (k, option) in item.options.iter().enumerate() {
        let chosen = item.selected.contains(&k);
        let height = if option.description.is_empty() {
            28.
        } else {
            46.
        };
        let r = ui.key(k, |ui| {
            let row = menu_item(ui, look, chosen, 6.).w_fill().gap(8).py(4);
            row.children(|ui| {
                let text = format!("{} {}", option.label, option.description);
                let label = if item.multiple {
                    t!("Toggle {text}", text)
                } else {
                    t!("Choose {text}", text)
                };
                let r = action(ui, label.trim_end(), chosen, height);
                option_mark(ui, look, k, chosen, item.multiple);
                ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                    ink(ui, look, &option.label, 13., Face::Regular, INK, false);
                    if !option.description.is_empty() {
                        ink(
                            ui,
                            look,
                            &option.description,
                            12.,
                            Face::Regular,
                            SOFT,
                            false,
                        );
                    }
                });
                r
            })
        });
        if r.hovered() || r.focused() {
            over = Some(k)
        }
        on(s, r, || {
            Msg::Activity(ActivityMsg::Choose(q.seat, q.ask.id.clone(), i, k))
        })
    }
    over
}
