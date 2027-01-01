use super::{
    blocks::{self, code_line, content, instruction, piece, plain_block},
    parts::*,
};
use crate::session::{LOCK, Piece, Session, Way, filled, pieces};
use cpui::{Font, IconName, Motion, Response, Sizing, Ui};
use nimbeam_link::{Block, Card, Filled, Item, Kind, Reply};
use nimbeam_locale::t;
use nimbeam_style::palettes::*;
use std::time::Duration;

/// The lines of a text and of a change on the first page.
const LINES: usize = 6;
const CHANGES: usize = 8;

pub enum Tap {
    None,
    Open,
    Reply(Reply),
}

/// Whether a card that left at `from` still closes. Draws again once it is gone.
pub fn folding(ui: &mut Ui<'_>, from: Duration) -> bool {
    let end = from + Duration::from_secs_f32(MOTION);
    let closes = ui.theme().motion > 0. && ui.elapsed() < end;
    if closes {
        ui.request_repaint_after(end - ui.elapsed())
    }
    closes
}

pub fn fold(ui: &mut Ui<'_>, sent: Option<Way>, body: impl FnOnce(&mut Ui<'_>)) {
    let visible = sent != Some(Way::Done);
    let fraction = ui.animate_with("fold", f32::from(visible), Motion::new(MOTION));
    let height = ui.local("height", || 0.);
    if fraction > 0. {
        let (_, r) = ui
            .column()
            .w_fill()
            .when(!visible, |a| {
                a.overflow_hidden()
                    .h(height * fraction)
                    .opacity(fraction)
                    .disabled(true)
            })
            .children_with_response(body);
        if visible && r.rect().h > 0. {
            ui.local_mut("height", || 0., |h| *h = r.rect().h)
        }
    }
}

/// Whether a button was tapped that has kept its place in the page, which starts at `top`.
fn tapped(ui: &mut Ui<'_>, response: Response, card: &Card, index: usize, top: f32) -> bool {
    let now = ui.elapsed();
    let mut rect = response.rect();
    rect.y = (rect.y - top).round();
    let held = ui.input().down;
    let ready = ui.local_mut(
        ("lock", &card.ask, &card.seen, index),
        || (rect, now, false, now),
        |state| {
            // The place is that of the frame before, so it has been on the screen since then.
            if state.0 != rect {
                (state.0, state.1, state.2) = (rect, state.3, false)
            }
            state.3 = now;
            if held && now < state.1 + LOCK {
                state.2 = true
            }
            let ready = now >= state.1 + LOCK && !state.2;
            if !held {
                state.2 = false
            }
            ready
        },
    );
    response.clicked() && ready
}
fn sending(ui: &mut Ui<'_>, l: &Look, way: Way) {
    let text = match way {
        Way::Going => t!("Sending…"),
        Way::Open => t!("Checking…"),
        Way::Done => t!("Received"),
    };
    ui.row().w_fill().min_h(TOUCH).center().children(|ui| {
        words(ui, l, text, TEXT, SOFT).aria_role(cpui::accesskit::Role::Status);
    })
}
fn choices(ui: &mut Ui<'_>, c: &Card, form: &[Filled], on: bool, top: f32) -> Option<Reply> {
    let width = ui.available_width();
    let room = (width + GAP) / c.choices.len().max(1) as f32 - GAP;
    let font = Font::ui(TEXT * ui.theme().text_scale).weight(cpui::FontWeight::SEMIBOLD);
    let below = room < TOUCH
        || c.choices
            .iter()
            .any(|x| ui.font_system().measure(font, &x.name) + EDGE > room);
    let buttons = if below { ui.column() } else { ui.row() };
    let mut answer = None;
    buttons.w_fill().gap(GAP).children(|ui| {
        for (i, choice) in c.choices.iter().enumerate() {
            let valid = !matches!(choice.reply, Reply::Send { .. }) || filled(c, form);
            let r = button(ui, &choice.name, choice.main, on && valid);
            if tapped(ui, r, c, i, top) && on && valid {
                answer = Some(choice.reply.clone())
            }
        }
    });
    answer
}
pub fn preview(ui: &mut Ui<'_>, l: &Look, c: &Card, on: bool, sent: Option<Way>, top: f32) -> Tap {
    if c.changed {
        words(ui, l, t!("Changed"), SUB, WAIT);
    }
    let mut tap = Tap::None;
    let width = ui.available_width();
    if let [item] = c.form.as_slice() {
        let count = item.options.len();
        let room = (width + SMALL) / count.max(1) as f32 - SMALL;
        let simple = (1..=3).contains(&count)
            && room >= TOUCH
            && !item.multiple
            && !item.custom
            && !item.optional
            && item.header.is_empty()
            && c.detail.is_empty()
            && matches!(c.choices.as_slice(),[choice] if matches!(choice.reply,Reply::Send{..}))
            && item.options.iter().all(|p| {
                p.description.is_empty()
                    && p.preview.is_empty()
                    && !p.label.contains('\n')
                    && ui
                        .font_system()
                        .measure(Font::ui(ui.theme().font_size), &p.label)
                        + EDGE
                        <= room
            });
        if simple {
            words(ui, l, &item.text, TEXT, INK).w_fill();
            if let Some(way) = sent {
                sending(ui, l, way)
            } else {
                ui.row().w_fill().gap(SMALL).children(|ui| {
                    for (i, p) in item.options.iter().enumerate() {
                        let r = button(ui, &p.label, false, on);
                        if tapped(ui, r, c, i, top) && on {
                            tap = Tap::Reply(Reply::Send {
                                items: vec![Filled {
                                    selected: vec![i],
                                    own: String::new(),
                                }],
                            })
                        }
                    }
                })
            }
            return tap;
        }
    }
    if !c.form.is_empty() {
        let text = c
            .form
            .first()
            .map(|f| &f.text)
            .filter(|t| !t.is_empty())
            .unwrap_or(&c.title);
        words(ui, l, text, TEXT, INK).w_fill().line_clamp(6);
        if button(ui, t!("Answer"), true, on).clicked() {
            return Tap::Open;
        }
        return tap;
    }
    let (detail, note) = content(c);
    let more = if detail.iter().any(|b| matches!(b.kind, Kind::Diff { .. })) {
        let area = ui.column().w_fill().mx(-PAD);
        area.children(|ui| changes(ui, l, detail, CHANGES, false))
    } else {
        text(ui, l, c, detail)
    };
    if more
        && ui.row().w_fill().min_h(TOUCH).center().children(|ui| {
            words(ui, l, t!("Show all"), CODE, SOFT);
            press(ui, t!("Show all")).clicked() && on
        })
    {
        return Tap::Open;
    }
    if let Some(note) = note {
        instruction(ui, l, note)
    }
    if let Some(way) = sent {
        sending(ui, l, way)
    } else if let Some(reply) = choices(ui, c, &[], on, top) {
        tap = Tap::Reply(reply)
    }
    tap
}

/// Shows changed files from edge to edge, each under its path. With a limit it shows `most` lines
/// and the start of long ones, and says whether there is more.
pub(super) fn changes(
    ui: &mut Ui<'_>,
    l: &Look,
    blocks: &[Block],
    most: usize,
    sheet: bool,
) -> bool {
    let edge = if sheet { EDGE } else { PAD };
    let (mut left, mut more) = (most, false);
    let signed = !sheet
        || blocks.iter().all(|b| {
            let sign = match b.kind {
                Kind::Diff { added: true, .. } => '+',
                Kind::Diff { removed: true, .. } => '-',
                Kind::Diff { .. } => ' ',
                _ => return true,
            };
            b.cells
                .iter()
                .flatten()
                .next()
                .is_some_and(|s| s.text.starts_with(sign))
        });
    for (i, b) in blocks.iter().enumerate() {
        let Kind::Diff { added, removed } = b.kind else {
            let line = plain_block(b);
            if !line.is_empty() && left > 0 {
                if i > 0 {
                    ui.row().h(PAD).children(|_| {});
                }
                path(ui, l, &line, &blocks[i + 1..], edge)
            }
            continue;
        };
        if left == 0 {
            return true;
        }
        left -= 1;
        let spans = b.cells.iter().flatten();
        let mut spans: Vec<_> = spans
            .map(|x| (x.text.as_str(), l.named(&x.tone).unwrap_or(l.color(INK))))
            .collect();
        if !signed {
            let sign = if added {
                "+"
            } else if removed {
                "-"
            } else {
                " "
            };
            spans.insert(0, (sign, l.color(INK)));
        }
        more |= code_line(ui, l, (edge, MONO), "", &spans, most < usize::MAX);
    }
    more
}

/// The path of a changed file with the numbers of its lines, or a plain line before no change.
fn path(ui: &mut Ui<'_>, l: &Look, line: &str, after: &[Block], edge: f32) {
    let lines = || {
        after.iter().map_while(|b| match b.kind {
            Kind::Diff { added, removed } => Some((added, removed)),
            _ => None,
        })
    };
    let counts = [
        ("+", lines().filter(|x| x.0).count(), DONE),
        ("−", lines().filter(|x| x.1).count(), FAULT),
    ];
    let scale = ui.theme().text_scale;
    let font = Font::mono(SUB * scale);
    let reserve = counts
        .iter()
        .filter(|(_, n, _)| *n > 0)
        .map(|(sign, n, _)| ui.font_system().measure(font, &format!("{sign}{n}")).ceil() + SMALL)
        .sum::<f32>();
    let row = ui.column().w_fill().pl(edge).pr(edge + reserve).pb(SMALL);
    row.children(|ui| {
        if line.starts_with('\\') || lines().next().is_none() {
            words(ui, l, line, CODE, SOFT).w_fill();
            return;
        }
        let (name, note) = line.split_at(line.find("  (").unwrap_or(line.len()));
        let at = name.rfind(['/', '\\']).map_or(0, |at| at + 1);
        ui.rich_text::<()>(|t| {
            for (text, tone) in [(&name[..at], SOFT), (&name[at..], INK), (note, SOFT)] {
                t.text(text).mono().text_color(l.color(tone));
            }
        })
        .text_size(CODE)
        .line_height(MONO)
        .w_fill();
        ui.row()
            .absolute()
            .top(0)
            .right(edge)
            .gap(SMALL)
            .h(MONO * scale)
            .items_center()
            .children(|ui| {
                for (sign, n, tone) in counts {
                    if n > 0 {
                        words(ui, l, &format!("{sign}{n}"), SUB, tone).mono();
                    }
                }
            });
    })
}

/// Shows the start of what is asked and says whether there is more.
fn text(ui: &mut Ui<'_>, l: &Look, c: &Card, detail: &[Block]) -> bool {
    let code = detail.iter().any(|b| matches!(b.kind, Kind::Code { .. }));
    let line = if code { MONO } else { TITLE };
    let scale = ui.theme().text_scale;
    let (_, area) = ui
        .column()
        .w_fill()
        .when(code, |a| a.bg(l.color(PAPER)).rounded(SMALL).p(GAP))
        .children_with_response(|ui| {
            let start = &detail[..detail.len().min(LINES)];
            if code {
                blocks::code_text(ui, l, start, CODE, MONO)
                    .w_fill()
                    .line_clamp(LINES as u32);
                return;
            }
            let text = if detail.is_empty() {
                c.title.clone()
            } else {
                start.iter().map(plain_block).collect::<Vec<_>>().join("\n")
            };
            words(ui, l, &text, TEXT, INK)
                .w_fill()
                .line_clamp(LINES as u32);
        });
    let content = area.rect().h - if code { GAP * 2. } else { 0. };
    if ui.local_mut(("preview", &c.ask, &c.seen), || true, std::mem::take) {
        ui.request_repaint()
    }
    detail.len() > LINES || content > line * scale * (LINES as f32 - 0.5)
}

pub fn show(ui: &mut Ui<'_>, l: &Look, s: &mut Session, dock: f32) {
    let up = s.up();
    let sent = s
        .open
        .as_ref()
        .and_then(|o| o.ask.as_ref())
        .and_then(|c| s.answering(&c.ask));
    let Some(o) = s.open.as_mut() else { return };
    if o.leaving.as_ref().is_some_and(|(t, _)| !folding(ui, *t)) {
        o.leaving = None
    }
    let (c, sent) = if let Some(c) = &o.ask {
        (c, sent)
    } else if let Some((_, c)) = &o.leaving {
        (c, Some(Way::Done))
    } else {
        return;
    };
    let (detail, note) = content(c);
    let mut answer = None;
    let header = BAR.max((TITLE + SECOND) * ui.theme().text_scale) + TOUCH + UNIT;
    let own = (TITLE + TOUCH) * ui.theme().text_scale + PAD * 4.;
    let limit = l.height * if c.form.is_empty() { 0.5 } else { 0.55 };
    let room = (l.height - header - dock - GAP - own).clamp(TOUCH, limit.max(TOUCH));
    fold(ui, sent, |ui| {
        ui.column().w_fill().px(EDGE).children(|ui| {
            let card = ui.column().w_fill().rounded(ROUND).p(PAD).gap(PAD);
            card.bg(l.color(MIST)).children(|ui| {
                ui.row().w_fill().items_center().gap(GAP).children(|ui| {
                    logo(ui, l, &c.logo, &c.agent, LOGO);
                    words(ui, l, &c.title, TEXT, INK).font_semibold().w_fill();
                    if c.changed {
                        words(ui, l, t!("Changed"), SUB, WAIT);
                    }
                });
                if !detail.is_empty() || !c.form.is_empty() {
                    let area = ui.scroll().w_fill().h(Sizing::Fit).max_h(room);
                    let diff = detail.iter().any(|b| matches!(b.kind, Kind::Diff { .. }));
                    let area = if diff {
                        area.mx(-PAD)
                    } else if !c.form.is_empty() {
                        area.gap(PAD).mx(-PAD).px(PAD)
                    } else {
                        area.gap(PAD)
                    };
                    area.children(|ui| {
                        if diff {
                            changes(ui, l, detail, usize::MAX, false);
                        } else {
                            for part in pieces(detail) {
                                if let Piece::Code(from, to) = part {
                                    let lines = detail[from..to].iter().map(plain_block);
                                    let text = lines.collect::<Vec<_>>().join("\n");
                                    let area = ui.column().w_fill().p(GAP).rounded(SMALL);
                                    area.bg(l.color(PAPER)).children(|ui| {
                                        words(ui, l, &text, CODE, INK)
                                            .mono()
                                            .line_height(MONO)
                                            .w_fill()
                                            .selectable();
                                    })
                                } else {
                                    piece(ui, l, detail, part, PAPER);
                                }
                            }
                        }
                        for (i, (item, fill)) in c.form.iter().zip(&mut o.form).enumerate() {
                            ui.key(i, |ui| {
                                ui.column()
                                    .w_fill()
                                    .when(i > 0, |a| a.pt(SMALL))
                                    .children(|ui| question(ui, l, item, fill, sent.is_some()))
                            })
                        }
                    })
                }
                if let Some(note) = note {
                    instruction(ui, l, note)
                }
                if let Some(way) = sent {
                    sending(ui, l, way)
                } else {
                    answer = choices(ui, c, &o.form, up, 0.)
                }
            })
        })
    });
    if let Some(reply) = answer {
        s.answer(reply, ui.elapsed())
    }
}
fn question(ui: &mut Ui<'_>, look: &Look, item: &Item, fill: &mut Filled, locked: bool) {
    ui.column()
        .w_fill()
        .gap(UNIT)
        .disabled(locked)
        .children(|ui| {
            if !item.header.is_empty() {
                words(ui, look, &item.header, SUB, SOFT)
                    .font_semibold()
                    .w_fill();
            }
            if !item.text.is_empty() {
                words(ui, look, &item.text, TEXT, INK).w_fill();
            }
            for (i, pick) in item.options.iter().enumerate() {
                let on = fill.selected.contains(&i);
                let pressed = look.color(HOVER);
                let row = ui
                    .column()
                    .w_fill()
                    .min_h(TOUCH)
                    .justify_center()
                    .py(UNIT)
                    .pl(GROUP + SMALL);
                let tapped = row.rounded(8).active(|s| s.bg(pressed)).children(|ui| {
                    let height = TITLE * ui.theme().text_scale;
                    ui.column().w_fill().gap(UNIT).children(|ui| {
                        ui.row()
                            .absolute()
                            .left(-GROUP - SMALL)
                            .top(0)
                            .h(height)
                            .items_center()
                            .children(|ui| mark(ui, look, on, item.multiple));
                        words(ui, look, &pick.label, TEXT, INK).w_fill();
                        if !pick.description.is_empty() {
                            words(ui, look, &pick.description, SUB, SOFT).w_fill();
                        }
                        if !pick.preview.is_empty() {
                            words(ui, look, &pick.preview, SUB, SOFT).mono().w_fill();
                        }
                    });
                    let label = &pick.label;
                    let label = if on {
                        t!("{label}, selected", label)
                    } else {
                        t!("{label}, not selected", label)
                    };
                    press(ui, &label).clicked()
                });
                if tapped && on {
                    fill.selected.retain(|at| *at != i)
                } else if tapped {
                    if !item.multiple {
                        fill.selected.clear();
                        fill.own.clear()
                    }
                    fill.selected.push(i);
                    fill.selected.sort_unstable()
                }
            }
            if item.custom || item.options.is_empty() {
                let hint = if item.options.is_empty() {
                    t!("Answer" @ "noun")
                } else {
                    t!("Your own answer")
                };
                let label = if item.header.is_empty() {
                    hint
                } else {
                    &item.header
                };
                let field = ui.with_theme(field_theme(ui), |ui| {
                    if item.lines {
                        let area = ui.textarea(&mut fill.own).multiline(4).max_rows(8);
                        return area.w_fill().aria_label(label).response();
                    }
                    ui.text_input(&mut fill.own)
                        .placeholder(hint)
                        .w_fill()
                        .aria_label(label)
                        .response()
                });
                if look.shorter && field.focused() {
                    ui.scroll_into_view(&field)
                }
                if field.changed() && !item.multiple {
                    fill.selected.clear()
                }
            }
        })
}

fn mark(ui: &mut Ui<'_>, look: &Look, on: bool, many: bool) {
    let round = if many { 5. } else { 10. };
    let area = ui.row().size(20, 20).center().rounded(round);
    let area = if on {
        area.bg(look.color(ACCENT))
    } else {
        area.border(1.5, look.color(FAINT))
    };
    area.children(|ui| {
        if on && many {
            ui.icon(IconName::Check)
                .size(CODE)
                .text_color(look.color(PAPER));
        } else if on {
            dot(ui, look, PAPER, SMALL)
        }
    })
}
