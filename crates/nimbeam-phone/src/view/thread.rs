use super::{
    blocks::{bubble, piece, plain_block, step_words},
    card, changes,
    parts::*,
    task,
};
use crate::{
    app::{Ask, Remote},
    session::{Draft, LOCK, Panel, Piece, Session},
};
use cpui::{Align, Font, IconName, Ui};
use nimbeam_link::{Block, Changes, Kind, Mode};
use nimbeam_locale::{t, tr};
use nimbeam_style::palettes::*;

pub fn page(ui: &mut Ui<'_>, app: &mut Remote) -> Option<Ask> {
    let (l, s) = (&app.look, &mut app.session);
    let thread = s.thread()?;
    let empty = nimbeam_link::Row::default();
    let row = s.row(thread).unwrap_or(&empty);
    let run = row.run.clone();
    let place = if s.up() && !row.activity.is_empty() {
        &row.activity
    } else if s.up() {
        row.project.as_str()
    } else {
        away(ui, s)
    };
    let (back, menu) = header(ui, l, &row.title, Some(place));
    if back {
        s.show(None);
        return None;
    }
    if menu && s.up() {
        s.present(Panel::Menu)
    }
    let open = s.open.as_ref()?;
    let diff = open.changes.is_some();
    let mut switch = false;
    ui.column().w_fill().px(EDGE).pt(SMALL).children(|ui| {
        ui.row()
            .w_fill()
            .min_h(TITLE + SECOND)
            .p(UNIT)
            .bg(l.color(MIST))
            .rounded(GAP)
            .items_stretch()
            .children(|ui| {
                for (name, on) in [(t!("Chat"), !diff), (t!("Changes"), diff)] {
                    ui.row()
                        .w_fill()
                        .min_h(CHIP - UNIT)
                        .center()
                        .rounded(SMALL)
                        .when(on, |a| a.bg(l.color(HOVER)))
                        .children(|ui| {
                            words(ui, l, name, CODE, if on { INK } else { SOFT })
                                .font_medium()
                                .w_fill()
                                .text_align(Align::Center);
                            if ui
                                .row()
                                .absolute()
                                .top(-6)
                                .bottom(-6)
                                .left(0)
                                .right(0)
                                .children(|ui| {
                                    described(ui, name, if on { t!("Selected") } else { "" })
                                        .clicked()
                                })
                                && !on
                            {
                                switch = true
                            }
                        });
                }
            });
    });
    if switch && s.up() {
        s.open.as_mut()?.changes = (!diff).then(Changes::default);
        s.open.as_mut()?.files.clear();
        s.subscribe();
    }
    if let Some(text) = s.mismatch {
        centre(ui, l, tr(text));
        return None;
    }
    if s.open.as_ref()?.changes.is_some() {
        changes::page(ui, l, s);
        return None;
    }
    let link = ui.stack().fill().children(|ui| conversation(ui, l, s));
    note(ui, l, s);
    let dock = ui.local("dock", || 128.);
    ui.key("request", |ui| card::show(ui, l, s, dock));
    let pick = app.host.picker();
    let (ask, area) = ui
        .column()
        .w_fill()
        .children_with_response(|ui| ui.key("compose", |ui| write(ui, l, s, thread, &run, pick)));
    if area.rect().h > 0. && (dock - area.rect().h).abs() > 0.5 {
        ui.local_mut("dock", || dock, |v| *v = area.rect().h);
        ui.request_repaint()
    }
    ask.or(link)
}

fn summary(blocks: &[Block]) -> String {
    let mut counts = [0; 5];
    for b in blocks {
        let kind = match plain_block(b).split_whitespace().next() {
            Some("Read") => 0,
            Some("Edit" | "Write") => 1,
            Some("Run") => 2,
            Some("Search") => 3,
            _ => 4,
        };
        counts[kind] += 1;
    }
    let mut parts = Vec::new();
    for (kind, n) in counts.into_iter().enumerate() {
        let part: String = match (kind, n) {
            (_, 0) => continue,
            (0, 1) => t!("read 1 file").into(),
            (0, _) => t!("read {n} files", n),
            (1, 1) => t!("edited 1 file").into(),
            (1, _) => t!("edited {n} files", n),
            (2, 1) => t!("ran 1 command").into(),
            (2, _) => t!("ran {n} commands", n),
            (3, 1) => t!("searched 1 time").into(),
            (3, _) => t!("searched {n} times", n),
            (_, 1) => t!("1 other step").into(),
            _ => t!("{n} other steps", n),
        };
        parts.push(part)
    }
    let mut line = parts.join(", ");
    if let Some(first) = line.chars().next() {
        let upper = first.to_uppercase().to_string();
        line.replace_range(..first.len_utf8(), &upper)
    }
    line
}
fn step(
    ui: &mut Ui<'_>,
    l: &Look,
    text: &str,
    running: bool,
    failed: usize,
    arrow: Option<IconName>,
    group: bool,
) -> bool {
    let fault = !group && failed > 0;
    let tone = if fault { FAULT } else { SOFT };
    let text = &step_words(text);
    let state = if running {
        format!("{}, ", t!("Running"))
    } else if fault {
        format!("{}, ", t!("Failed"))
    } else {
        String::new()
    };
    let suffix = if group && !running && failed > 0 {
        format!(" · {}", t!("{count} failed", count = failed))
    } else {
        String::new()
    };
    let label = format!("{state}{text}{suffix}");
    ui.row()
        .w_fill()
        .gap(SMALL)
        .items_center()
        .min_h(TOUCH)
        .children(|ui| {
            let room = ui.available_width() - 2. * (PAD + SMALL);
            if running {
                ring(ui, l, None)
            } else {
                ui.icon(if fault {
                    IconName::Close
                } else {
                    IconName::Check
                })
                .size(PAD)
                .text_color(l.color(tone));
            }
            let value = text.split_once("  ");
            if let Some((verb, value)) = value {
                ui.rich_text::<()>(|t| {
                    t.text(format!("{verb} "));
                    t.text(value).mono();
                })
                .text_size(CODE)
                .text_color(l.color(tone))
                .line_height(MONO)
                .w_fill()
                .truncate()
                .aria_label(&label);
            } else {
                ui.rich_text::<()>(|t| {
                    t.text(text);
                    t.text(&suffix).text_color(l.color(FAULT));
                })
                .text_size(CODE)
                .text_color(l.color(tone))
                .line_height(MONO)
                .w_fill()
                .when(group, |w| w.w(room))
                .when(!group, |w| w.truncate())
                .aria_label(&label);
            }
            if let Some(icon) = arrow {
                ui.icon(icon).size(PAD).text_color(l.color(tone));
                press(ui, &label).clicked()
            } else {
                false
            }
        })
}
fn conversation(ui: &mut Ui<'_>, l: &Look, s: &mut Session) -> Option<Ask> {
    let o = s.open.as_mut()?;
    if !o.loaded {
        centre(ui, l, t!("Loading…"));
        return None;
    }
    let first = usize::from(o.more);
    let count = first + o.pieces.len() + o.queue.len();
    if count == 0 {
        centre(ui, l, t!("No messages"));
        return None;
    }
    let (mut link, mut earlier, mut unfold, mut panel) = (None, false, None, None);
    let key = |at: usize| match at.checked_sub(first) {
        None => isize::MIN,
        Some(at) => o.pieces.get(at).map_or_else(
            || isize::MAX.wrapping_sub(o.queue[at - o.pieces.len()].ticket as isize),
            |p| p.start() as isize - o.shift as isize,
        ),
    };
    let width = ui.available_width();
    let builder = ui
        .list(count)
        .fill()
        .stick_to_end()
        .estimated_row_height(ACTION)
        .row_key(key);
    let draw_row = |ui: &mut Ui<'_>, at: usize| {
        let index = at.checked_sub(first);
        let part = index.and_then(|i| o.pieces.get(i)).copied();
        let previous = index
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| o.pieces.get(i));
        let before = previous.map(|p| &o.blocks[p.start()]);
        let current = part.map(|p| &o.blocks[p.start()]);
        let top = super::blocks::spacing(before, current) * ui.theme().text_scale;
        let depth = current.map_or(0, |b| b.quotes.min(6));
        let shared = before.map_or(0, |b| b.quotes.min(depth));
        let indent = current.map_or(0, |b| b.inset.min(6));
        let scale = ui.theme().text_scale;
        let left = ((depth as f32 * 15. + indent as f32 * EDGE) * scale)
            .min((width - 2. * EDGE - 5. * TEXT * scale).max(0.));
        ui.column()
            .w(width)
            .pl(EDGE + left)
            .pr(EDGE)
            .pt(top)
            .when(at + 1 == count, |a| a.pb(BREAK))
            .children(|ui| {
                for level in 0..depth {
                    if (level + 1) as f32 * 15. * scale > left {
                        break;
                    }
                    ui.row()
                        .absolute()
                        .left(EDGE + level as f32 * 15. * scale)
                        .top(if level < shared { 0. } else { top })
                        .bottom(if at + 1 == count { BREAK } else { 0. })
                        .w(3. * scale)
                        .bg(l.color(LINE))
                        .children(|_| {});
                }
                let Some(i) = index else {
                    earlier = button(ui, t!("Earlier"), false, !o.earlier).clicked();
                    return;
                };
                let Some(part) = part else {
                    let w = &o.queue[i - o.pieces.len()];
                    let mut text = w.text.clone();
                    for name in &w.files {
                        text.push('\n');
                        text.push_str(name)
                    }
                    if bubble(ui, l, &text, true) {
                        panel = Some(Panel::Queue(w.ticket))
                    }
                    return;
                };
                if let Piece::Steps(from, to) = part {
                    let name = from as isize - o.shift as isize;
                    let expanded = o.unfolded.contains(&name);
                    let steps = &o.blocks[from..to];
                    if steps.len() > 1 {
                        let running = steps
                            .iter()
                            .find(|b| matches!(b.kind, Kind::Step { running: true, .. }));
                        let failed = steps
                            .iter()
                            .filter(|b| matches!(b.kind, Kind::Step { failed: true, .. }))
                            .count();
                        let arrow = if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        };
                        let text = running.map_or_else(|| summary(steps), plain_block);
                        if step(ui, l, &text, running.is_some(), failed, Some(arrow), true) {
                            unfold = Some(name)
                        }
                        if !expanded {
                            return;
                        }
                    }
                    ui.column()
                        .w_fill()
                        .when(steps.len() > 1, |a| a.pl(GROUP))
                        .children(|ui| {
                            for b in steps {
                                if let Kind::Step {
                                    running,
                                    failed,
                                    step: id,
                                } = b.kind
                                    && step(
                                        ui,
                                        l,
                                        &plain_block(b),
                                        running,
                                        usize::from(failed),
                                        id.map(|_| IconName::ChevronRight),
                                        false,
                                    )
                                    && let Some(id) = id
                                {
                                    panel = Some(Panel::Step(id))
                                }
                            }
                        });
                } else if let Some(address) = piece(ui, l, &o.blocks, part, MIST) {
                    link = Some(Ask::Link(address))
                }
            })
    };
    let list = builder.show(draw_row);
    if o.added > 0 {
        let (row, offset) = ui.top_row(&list);
        ui.set_top_row(&list, row + o.added, offset);
        o.added = 0
    }
    if let Some(name) = unfold
        && !o.unfolded.remove(&name)
    {
        o.unfolded.insert(name);
    }
    if list.rect().h >= TOUCH + GAP && !ui.is_scrolled_to_end(&list) {
        let down = ui
            .row()
            .absolute()
            .right(EDGE)
            .bottom(GAP)
            .rounded(TOUCH / 2.)
            .bg(l.color(MIST))
            .children(|ui| icon_button(ui, l, IconName::ArrowDown, t!("To the end"), INK));
        if down.clicked() {
            ui.scroll_to_end(&list)
        }
    }
    if earlier {
        s.show_earlier()
    }
    if let Some(p) = panel
        && s.up()
    {
        s.present(p)
    }
    link
}

fn chip(ui: &mut Ui<'_>, l: &Look, text: &str, mark: Option<&str>, tone: Tone, pad: f32) -> bool {
    let width = ui.available_width();
    ui.column()
        .max_w(width)
        .min_h(TOUCH)
        .justify_center()
        .children(|ui| {
            ui.row()
                .min_h(CHIP)
                .px(pad)
                .rounded(ROUND)
                .bg(l.color(HOVER))
                .gap(UNIT)
                .items_center()
                .children(|ui| {
                    if let Some(name) = mark {
                        logo(ui, l, name, text, PAD)
                    } else {
                        shield(ui, l, tone == BYPASS, tone, PAD)
                    }
                    let room = (width - 2. * pad - PAD - UNIT).max(TOUCH);
                    ui.column().max_w(room).children(|ui| {
                        words(ui, l, text, SUB, tone).font_medium();
                    });
                });
            press(ui, text).clicked()
        })
}

#[derive(PartialEq)]
enum End {
    None,
    Send,
    Stop,
}

/// The button at the end of the box, which sends what is typed or stops the run.
fn end(ui: &mut Ui<'_>, l: &Look, draft: &Draft, run: &str, sending: bool) -> End {
    let typed = !draft.text.trim().is_empty() || !draft.photos.is_empty();
    ui.row().size(TOUCH, TOUCH).center().children(|ui| {
        if sending {
            ring(ui, l, None);
            return End::None;
        }
        if !typed && !run.is_empty() {
            let edge = ui.row().size(EDGE, EDGE).rounded(GAP).center();
            edge.border(1.8, l.color(INK)).children(|ui| {
                let square = ui.row().size(9, 9).rounded(2);
                square.bg(l.color(INK)).children(|_| {});
            });
            let stop = press(ui, t!("Stop")).clicked();
            return if stop { End::Stop } else { End::None };
        }
        let (ground, sign) = if typed {
            (ACCENT, PAPER)
        } else {
            (HOVER, SOFT)
        };
        let round = ui.row().size(CHIP, CHIP).rounded(ROUND).center();
        round.bg(l.color(ground)).children(|ui| {
            let icon = ui.icon(IconName::ArrowUp).size(ICON);
            icon.text_color(l.color(sign));
        });
        if press(ui, t!("Send message")).clicked() && typed {
            End::Send
        } else {
            End::None
        }
    })
}

/// What the agent suggests to say next. A tap puts it in the box.
fn suggestion(ui: &mut Ui<'_>, l: &Look, text: &str, draft: &mut String) {
    let row = ui.row().w_fill().min_h(TOUCH).px(PAD).py(SMALL);
    let row = row.rounded(ICON).bg(l.color(HOVER));
    row.center().children(|ui| {
        let words = words(ui, l, text, TEXT, INK).font_medium();
        words.w_fill().text_align(Align::Center);
        if press(ui, text).clicked() {
            *draft = text.into()
        }
    })
}

fn write(
    ui: &mut Ui<'_>,
    l: &Look,
    s: &mut Session,
    thread: u64,
    run: &str,
    pick: bool,
) -> Option<Ask> {
    let o = s.open.as_ref()?;
    let loaded = o.loaded;
    let locked = !o.asked.is_zero() && ui.elapsed() < o.asked + LOCK;
    let sending = s.sending(Some(thread));
    let draft = s.drafts.entry(Some(thread)).or_default();
    let mut panel = None;
    let mut ask = None;
    let mut pressed = End::None;
    // While a request waits, an empty box takes one line.
    let slim =
        o.ask.is_some() && l.keyboard == 0. && draft.text.is_empty() && draft.photos.is_empty();
    ui.key("photos", |ui| previews(ui, l, draft));
    ui.column()
        .w_fill()
        .px(EDGE)
        .pt(GAP)
        .pb(UNIT)
        .children(|ui| {
            ui.column()
                .w_fill()
                .pt(UNIT)
                .px(UNIT)
                .pb(UNIT)
                .rounded(26)
                .bg(l.color(MIST))
                .border(1, l.color(LINE))
                .children(|ui| {
                    if !o.suggestion.is_empty()
                        && !sending
                        && draft.text.is_empty()
                        && draft.photos.is_empty()
                    {
                        suggestion(ui, l, &o.suggestion, &mut draft.text)
                    }
                    ui.row().w_fill().items_center().children(|ui| {
                        let (field, target) = ui
                            .column()
                            .w_fill()
                            .px(GAP)
                            .pt(GAP)
                            .pb(GAP)
                            .min_h(TOUCH)
                            .children_with_response(|ui| {
                                let rows = (l.height / (TITLE * ui.theme().text_scale * 3.))
                                    .clamp(1., 6.)
                                    as u32;
                                ui.textarea(&mut draft.text)
                                    .multiline(1)
                                    .max_rows(rows)
                                    .placeholder(t!("Message"))
                                    .aria_label(t!("Message"))
                                    .w_fill()
                                    .unframed()
                                    .response()
                            });
                        if target.clicked() {
                            ui.focus(&field)
                        }
                        if slim {
                            pressed = end(ui, l, draft, run, sending)
                        }
                    });
                    if slim {
                        return;
                    }
                    let (mark, model) = crate::session::model(&s.offer, &o.setup, false);
                    let label = task::mode(o.setup.mode, s.offer.auto_edit(&o.setup));
                    let tone = if o.setup.mode == Mode::Bypass {
                        BYPASS
                    } else {
                        INK
                    };
                    let photos = pick && draft.photos.len() < 4;
                    let scale = ui.theme().text_scale;
                    let font = Font::ui(SUB * scale).weight(cpui::FontWeight::MEDIUM);
                    let pad = if scale > 1. { SMALL } else { GAP };
                    let bar = if scale > 1. { GROUP } else { CHIP };
                    let controls = TOUCH
                        + UNIT
                        + if photos { TOUCH + UNIT } else { 0. }
                        + if o.context.is_some() { bar + UNIT } else { 0. };
                    let wide = ui.font_system().measure(font, &model).ceil()
                        + ui.font_system().measure(font, label).ceil()
                        + 2. * (PAD + UNIT + 2. * pad + UNIT)
                        + controls
                        > ui.available_width();
                    let mut chips = |ui: &mut Ui<'_>| {
                        if chip(ui, l, &model, Some(mark), INK, pad) {
                            panel = Some(Panel::Agent)
                        }
                        if chip(ui, l, label, None, tone, pad) {
                            panel = Some(Panel::Access)
                        }
                    };
                    if wide {
                        ui.flow().w_fill().px(GAP).gap(SMALL).children(&mut chips)
                    }
                    ui.row().w_fill().items_center().gap(UNIT).children(|ui| {
                        if photos && icon_button(ui, l, IconName::Plus, t!("Photos"), INK).clicked()
                        {
                            ask = Some(Ask::Photos)
                        }
                        if !wide {
                            chips(ui)
                        }
                        ui.spacer();
                        if let Some(pct) = o.context {
                            ui.column()
                                .w(bar)
                                .children(|ui| meter(ui, l, pct, None, SOFT, t!("Context")));
                        }
                        pressed = end(ui, l, draft, run, sending)
                    })
                })
        });
    if pressed == End::Stop && !locked {
        panel = Some(Panel::Stop(run.into()))
    }
    if let Some(panel) = panel
        && loaded
        && s.up()
    {
        s.present(panel)
    }
    if pressed == End::Send && !locked && loaded {
        s.send()
    }
    ask
}
