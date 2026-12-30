//! Draws the blocks of a conversation and of a request.

use super::parts::*;
pub use crate::session::plain_block;
use crate::session::{Piece, plain};
use cpui::{Align, Color, Font, FontWeight, IconName, Scrollbar, Sizing, Ui, accesskit::Role};
use nimbeam_link::{Block, Kind, Span, Status};
use nimbeam_locale::{mark, t, tr};
use nimbeam_style::palettes::*;

/// Draws one piece, with code on `ground`, and returns the link that was tapped.
pub fn piece(
    ui: &mut Ui<'_>,
    look: &Look,
    blocks: &[Block],
    piece: Piece,
    ground: Tone,
) -> Option<String> {
    match piece {
        Piece::One(at) => block(ui, look, &blocks[at]),
        Piece::Steps(from, to) => {
            for step in &blocks[from..to] {
                block(ui, look, step);
            }
            None
        }
        Piece::Code(from, to) => {
            code(ui, look, &blocks[from..to], ground);
            None
        }
        Piece::Table(from, to) => table(ui, look, &blocks[from..to]),
    }
}

pub(super) fn spacing(before: Option<&Block>, current: Option<&Block>) -> f32 {
    use Kind::*;
    match (before.map(|b| &b.kind), current.map(|b| &b.kind)) {
        (_, None | Some(Prompt)) | (Some(Prompt), _) => BREAK,
        (None | Some(Heading(_)), Some(Heading(_))) => EDGE,
        (_, Some(Heading(_))) => BREAK,
        (Some(Rule), _) | (_, Some(Rule)) => EDGE,
        (Some(Heading(_)), _) | (Some(Item), Some(Item)) => SMALL,
        (Some(Step { .. }), _) | (_, Some(Step { .. })) | (Some(Part(_)), Some(Part(_))) => GAP,
        _ => PAD,
    }
}

fn block(ui: &mut Ui<'_>, look: &Look, block: &Block) -> Option<String> {
    let cell = |at: usize| block.cells.get(at).map_or(&[][..], Vec::as_slice);
    let scale = ui.theme().text_scale;
    let body = if block.quotes > 0 { SOFT } else { INK };
    match &block.kind {
        Kind::Prompt => {
            bubble(ui, look, &plain(cell(0)), false);
        }
        Kind::Fault => {
            ui.column()
                .w_fill()
                .pl(PAD + BREAK * scale)
                .pr(PAD)
                .py(GAP)
                .rounded(GAP)
                .bg(look.color(REMOVED))
                .children(|ui| {
                    ui.row()
                        .absolute()
                        .top(GAP)
                        .left(PAD)
                        .h(TITLE * scale)
                        .items_center()
                        .children(|ui| {
                            ui.icon(IconName::Warning)
                                .size(ROUND * scale)
                                .text_color(look.color(FAULT));
                        });
                    words(ui, look, &plain(cell(0)), 15., FAULT)
                        .w_fill()
                        .line_height(TITLE)
                        .selectable()
                        .aria_role(Role::Alert);
                });
        }
        Kind::Step {
            running, failed, ..
        } => {
            ui.row()
                .w_fill()
                .min_h(TOUCH)
                .gap(SMALL)
                .items_center()
                .children(|ui| {
                    if *running {
                        ring(ui, look, None)
                    }
                    let tone = if *failed { FAULT } else { SOFT };
                    words(ui, look, &step_words(&plain(cell(0))), CODE, tone)
                        .w_fill()
                        .truncate();
                });
        }
        Kind::Rule => hairline(ui, look),
        Kind::Media => {
            ui.row()
                .w_fill()
                .gap(SMALL)
                .min_h(TOUCH)
                .px(PAD)
                .py(SMALL)
                .rounded(GAP)
                .bg(look.color(MIST))
                .items_center()
                .children(|ui| {
                    ui.icon(IconName::Image)
                        .size(ROUND * scale)
                        .text_color(look.color(SOFT));
                    let name = plain(cell(0));
                    words(ui, look, &name, CODE, INK)
                        .w_fill()
                        .truncate()
                        .aria_label(name);
                });
        }
        Kind::Part(status) => {
            let (icon, tone, state) = match status {
                Status::Working => (None, ACCENT, t!("Running")),
                Status::Unread => (Some(IconName::Check), DONE, t!("Done")),
                Status::Failed => (Some(IconName::Close), FAULT, t!("Failed")),
                Status::Asks => (Some(IconName::Circle), WAIT, t!("Needs you")),
                Status::Idle => (Some(IconName::Circle), FAINT, t!("Waiting")),
            };
            ui.column().w_fill().pl(BREAK * scale).children(|ui| {
                ui.row()
                    .absolute()
                    .left(0)
                    .top(0)
                    .size(EDGE * scale, TITLE * scale)
                    .center()
                    .children(|ui| {
                        if let Some(icon) = icon {
                            ui.icon(icon)
                                .size(EDGE * scale)
                                .text_color(look.color(tone));
                        } else {
                            ui.row()
                                .size(PAD * scale, PAD * scale)
                                .scale(scale)
                                .children(|ui| ring(ui, look, None));
                        }
                    });
                let text = plain(cell(0));
                words(ui, look, &text, TEXT, INK)
                    .w_fill()
                    .aria_label(format!("{text}, {state}"));
                let doing = plain(cell(1));
                if !doing.is_empty() {
                    words(ui, look, &doing, SUB, SOFT)
                        .w_fill()
                        .truncate()
                        .aria_label(doing);
                }
            });
        }
        Kind::Item => {
            let mark = plain(cell(0));
            let room = (ui.font_system().measure(Font::ui(TEXT * scale), "99.") + UNIT * scale)
                .ceil()
                .max(BREAK * scale);
            return ui.column().w_fill().pl(room).children(|ui| {
                ui.row()
                    .absolute()
                    .left(0)
                    .top(0)
                    .h(READING * scale)
                    .items_center()
                    .children(|ui| match mark.as_str() {
                        "☐" | "☑" => {
                            let done = mark == "☑";
                            let size = ROUND * scale;
                            let tone = if done { DONE } else { FAINT };
                            ui.row()
                                .size(size, size)
                                .rounded(UNIT * scale)
                                .border(1.5, look.color(tone))
                                .center()
                                .children(|ui| {
                                    if done {
                                        ui.icon(IconName::Check)
                                            .size(PAD * scale)
                                            .text_color(look.color(tone));
                                    }
                                    ui.row().absolute().inset(0).children(|ui| {
                                        ui.canvas(Sizing::FILL, Sizing::FILL)
                                            .aria_role(Role::Label)
                                            .aria_label(if done {
                                                t!("Done")
                                            } else {
                                                t!("Open" @ "state")
                                            })
                                            .paint(|_| {});
                                    });
                                });
                        }
                        "•" => ui
                            .row()
                            .w(ROUND * scale)
                            .center()
                            .children(|ui| dot(ui, look, SOFT, 5. * scale)),
                        _ => {
                            words(ui, look, &mark, TEXT, SOFT).line_height(READING);
                        }
                    });
                spans(ui, look, cell(1), TEXT, body, false, Align::Start)
            });
        }
        Kind::Heading(level) => {
            let size = match level {
                1 => LARGE,
                2 => ROUND,
                _ => TEXT,
            };
            return spans(ui, look, cell(0), size, INK, true, Align::Start);
        }
        _ => return spans(ui, look, cell(0), TEXT, body, false, Align::Start),
    }
    None
}

fn hairline(ui: &mut Ui<'_>, look: &Look) {
    let width = 1. / ui.scale_factor();
    ui.row()
        .w_fill()
        .h(width)
        .bg(look.color(LINE))
        .children(|_| {});
}

/// A message of the user. One that still waits for its turn has a menu, and the result says
/// whether it was tapped.
pub fn bubble(ui: &mut Ui<'_>, look: &Look, text: &str, waits: bool) -> bool {
    let beside = if waits {
        TOUCH + PAD + SMALL * 2.
    } else {
        ACTION
    };
    let width = ui.available_width() - beside;
    ui.row()
        .w_fill()
        .justify_end()
        .gap(SMALL)
        .items_center()
        .children(|ui| {
            let menu = waits
                && icon_button(ui, look, IconName::More, t!("Waiting prompt"), SOFT).clicked();
            if waits {
                ui.icon(IconName::Clock)
                    .size(PAD)
                    .text_color(look.color(FAINT));
            }
            let area = ui.column().max_w(width).px(PAD).py(GAP).rounded(EDGE);
            area.bg(look.color(HOVER)).children(|ui| {
                let tone = if waits { SOFT } else { INK };
                let (body, last) = text.rsplit_once('\n').unwrap_or(("", text));
                let photos = if waits {
                    None
                } else if last == "1 picture" {
                    Some(t!("1 picture").to_owned())
                } else {
                    let n = last.strip_suffix(" pictures");
                    let n = n.and_then(|n| n.parse::<usize>().ok());
                    n.filter(|n| *n > 1).map(|n| t!("{n} pictures", n))
                };
                if photos.is_none() || !body.is_empty() {
                    words(
                        ui,
                        look,
                        if photos.is_some() { body } else { text },
                        TEXT,
                        tone,
                    )
                    .line_height(PROMPT_LINE)
                    .w_fill()
                    .selectable();
                }
                if let Some(photos) = &photos {
                    ui.row()
                        .pt(if body.is_empty() { 0. } else { UNIT })
                        .gap(UNIT)
                        .items_center()
                        .children(|ui| {
                            ui.icon(IconName::Image)
                                .size(PAD)
                                .text_color(look.color(SOFT));
                            words(ui, look, photos, SUB, SOFT);
                        });
                }
            });
            menu
        })
}

fn spans(
    ui: &mut Ui<'_>,
    look: &Look,
    spans: &[Span],
    size: f32,
    tone: Tone,
    strong: bool,
    align: Align,
) -> Option<String> {
    let code_only = !strong && spans.iter().all(|s| s.look.contains('c'));
    let area = ui
        .column()
        .w_fill()
        .text_size(if code_only { CODE } else { size })
        .line_height(match size {
            SUB => SECOND,
            CODE => MONO,
            LARGE => BREAK,
            _ if strong => GROUP,
            _ => READING,
        });
    let area = area.text_color(look.color(tone));
    let tapped = area.children(|ui| {
        let text = ui.rich_text(|t| {
            for (i, span) in spans.iter().enumerate() {
                let web = ["https://", "http://"]
                    .iter()
                    .any(|s| span.link.starts_with(s));
                let mut run = if web {
                    t.link(&span.text, i).text_color(look.color(ACCENT))
                } else if span.look.contains('c') {
                    t.code(&span.text)
                } else {
                    t.text(&span.text)
                };
                for mark in span.look.chars() {
                    run = match mark {
                        'b' if !strong => run.font_bold(),
                        'i' if tone != SOFT => run.italic(),
                        's' => run.line_through(),
                        'c' => run.mono().bg(look.color(HOVER)),
                        _ => run,
                    }
                }
                if span.look.contains('c') {
                    run = run.font_weight(FontWeight::NORMAL);
                } else if strong {
                    run = run.font_weight(FontWeight::SEMIBOLD)
                }
                if !web
                    && !strong
                    && tone != SOFT
                    && let Some(color) = look.named(&span.tone)
                {
                    run.text_color(color);
                }
            }
        });
        text.w_fill()
            .text_align(align)
            .selectable()
            .aria_role(match size {
                SUB => Role::ColumnHeader,
                CODE => Role::Cell,
                _ if strong => Role::Heading,
                _ => Role::Label,
            })
            .clicked_key()
    });
    tapped.map(|i: usize| spans[i].link.clone())
}

fn code(ui: &mut Ui<'_>, l: &Look, lines: &[Block], ground: Tone) {
    let scale = ui.theme().text_scale;
    let font = Font::mono(CODE * scale);
    let text: Vec<_> = lines.iter().map(plain_block).collect();
    let width = text
        .iter()
        .map(|line| ui.font_system().measure(font, line))
        .fold(0., f32::max)
        .ceil();
    let diff = lines.iter().any(|x| matches!(x.kind, Kind::Diff { .. }));
    let digit = ui.font_system().measure(font, "0");
    let available = ui.available_width();
    let first = ui.font_system().measure(font, &text[0]);
    let end = if diff || first + PAD + TOUCH + UNIT <= available {
        PAD
    } else {
        TOUCH + UNIT
    };
    let room = (available - PAD - end).max(digit);
    let visible = (room / digit).floor() * digit;
    ui.column()
        .w_fill()
        .rounded(GAP)
        .bg(l.color(ground))
        .pl(PAD)
        .pr(end)
        .children(|ui| {
            ui.scroll()
                .flex_row()
                .scrollbar(Scrollbar::Never)
                .w(visible)
                .h(Sizing::Fit)
                .children(|ui| {
                    ui.column()
                        .w((width + UNIT).max(visible))
                        .py(GAP)
                        .children(|ui| {
                            for line in lines {
                                let tone = match line.kind {
                                    Kind::Diff { added: true, .. } => ADDED,
                                    Kind::Diff { removed: true, .. } => REMOVED,
                                    _ => ground,
                                };
                                ui.row()
                                    .w_fill()
                                    .min_h(MONO * scale)
                                    .bg(l.color(tone))
                                    .children(|ui| {
                                        ui.rich_text::<()>(|t| {
                                            for span in line.cells.iter().flatten() {
                                                t.text(&span.text).mono().text_color(
                                                    l.named(&span.tone).unwrap_or(l.color(INK)),
                                                );
                                            }
                                        })
                                        .text_size(CODE)
                                        .line_height(MONO)
                                        .aria_role(Role::Code)
                                        .selectable();
                                    });
                            }
                        })
                });
            if !diff && copy(ui, l) {
                ui.copy_text(text.join("\n"))
            }
        })
}

/// A line of a change that starts with its sign, on a band over the whole width with `edge` at its
/// sides. A line that is too long goes on below its own start, for three rows at most with `clip`.
/// Says whether some of it may be missing.
pub fn code_line(
    ui: &mut Ui<'_>,
    l: &Look,
    (edge, height): (f32, f32),
    number: &str,
    line: &[(&str, Color)],
    clip: bool,
) -> bool {
    let scale = ui.theme().text_scale;
    let font = cpui::Font::mono(CODE * scale);
    let digit = ui.font_system().measure(font, "0");
    let text: String = line.iter().map(|x| x.0).collect();
    let (sign, tone, ground) = match text.chars().next() {
        Some('+') => ("+", DONE, ADDED),
        Some('-') => ("−", FAULT, REMOVED),
        _ => ("", FAINT, MIST),
    };
    let mark = text.starts_with('@');
    let lead = text
        .get(1..)
        .map_or(0, |rest| text.len() - rest.trim_start().len());
    let mut skip = if mark { 0 } else { lead };
    let indent: usize = text[..skip]
        .chars()
        .skip(1)
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum();
    let first = if number.is_empty() {
        0.
    } else {
        number.len() as f32 * digit + SMALL
    };
    let start = first + if mark { 0. } else { digit + SMALL };
    let width = ui.available_width() - edge * 2. - start;
    let indent = (indent as f32 * digit).min(width / 2.);
    let band = ui.column().w_fill().min_h(height * scale).pr(edge);
    band.pl(edge + start + indent)
        .bg(l.color(ground))
        .children(|ui| {
            // Marks at the side take no part in the layout, so that a long word next to them wraps.
            for (at, text, tone) in [(0., number, FAINT), (first, sign, tone)] {
                ui.row().absolute().top(0).left(edge + at).children(|ui| {
                    words(ui, l, text, CODE, tone).mono().line_height(height);
                });
            }
            ui.rich_text::<()>(|t| {
                for (text, color) in line {
                    let from = skip.min(text.len());
                    skip -= from;
                    let color = if mark { l.color(FAINT) } else { *color };
                    t.text(&text[from..]).mono().text_color(color);
                }
            })
            .text_size(CODE)
            .line_height(height)
            .aria_role(cpui::accesskit::Role::Code)
            .w_fill()
            .when(clip, |t| t.line_clamp(3));
        });
    clip && text.len() as f32 * digit > (width - indent) * 2.
}

fn numeric(text: &str) -> bool {
    let text = text.trim().trim_start_matches(['+', '-', '−']);
    let number = text.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, ',' | '.'));
    let unit = number.trim_start();
    text.starts_with(|c: char| c.is_ascii_digit())
        && unit
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, '%' | '°' | '/' | '²' | '³' | '‰'))
}

fn table(ui: &mut Ui<'_>, look: &Look, rows: &[Block]) -> Option<String> {
    let scale = ui.theme().text_scale;
    let count = rows.iter().map(|row| row.cells.len()).max().unwrap_or(0);
    if count == 0 {
        return None;
    }
    let mut widths = vec![48. * scale; count];
    let mut numbers = vec![
        rows.iter()
            .any(|row| matches!(row.kind, Kind::Table { head: false }));
        count
    ];
    for row in rows {
        let head = matches!(row.kind, Kind::Table { head: true });
        for (i, cell) in row.cells.iter().enumerate() {
            let mut width = 0.;
            for span in cell {
                let code = span.look.contains('c');
                let size = if head { SUB } else { CODE } * scale;
                let font = if code {
                    Font::mono(size)
                } else if head {
                    Font::ui(size).weight(FontWeight::SEMIBOLD)
                } else if span.look.contains('b') {
                    Font::ui(size).weight(FontWeight::BOLD)
                } else {
                    Font::ui(size)
                };
                width += ui.font_system().measure(font, &span.text);
                if code {
                    width += SMALL
                }
            }
            widths[i] = widths[i].max((width.ceil() + 1.).min(220. * scale));
            if !head {
                numbers[i] &= numeric(&plain(cell));
            }
        }
    }
    let gap = PAD * scale;
    let total = widths.iter().sum::<f32>() + gap * (count - 1) as f32;
    let extra = (ui.available_width() - total).max(0.);
    widths[count - 1] += extra;
    let mut tapped = None;
    ui.scroll()
        .flex_row()
        .scrollbar(Scrollbar::Never)
        .w_fill()
        .h(Sizing::Fit)
        .children(|ui| {
            ui.column().w(total + extra).children(|ui| {
                for (i, row) in rows.iter().enumerate() {
                    let head = matches!(row.kind, Kind::Table { head: true });
                    if i > 0 {
                        hairline(ui, look)
                    }
                    ui.row()
                        .w_fill()
                        .items_start()
                        .gap(gap)
                        .py(10. * scale)
                        .children(|ui| {
                            for (i, cell) in row.cells.iter().enumerate() {
                                ui.column().w(widths[i]).children(|ui| {
                                    let align = if numbers[i] { Align::End } else { Align::Start };
                                    let (size, tone) = if head { (SUB, SOFT) } else { (CODE, INK) };
                                    tapped = tapped
                                        .take()
                                        .or(spans(ui, look, cell, size, tone, head, align));
                                });
                            }
                        })
                }
            });
        });
    tapped
}

pub(super) fn content(card: &nimbeam_link::Card) -> (&[Block], Option<&str>) {
    if let Some((last, before)) = card.detail.split_last()
        && last.kind == Kind::Text
        && !card.choices.iter().any(|choice| choice.main)
        && let Some(note) = last.cells.iter().flatten().next()
        && matches!(
            note.text.as_str(),
            "Answer on the computer" | mark!("Answer this on the computer.")
        )
    {
        return (before, Some(tr(&note.text)));
    }
    (&card.detail, None)
}

pub(super) fn instruction(ui: &mut Ui<'_>, l: &Look, note: &str) {
    words(ui, l, note, SUB, SOFT)
        .w_fill()
        .text_align(Align::Center);
}

/// The kind of a step in one word, or all that it says.
pub(super) fn step_title(blocks: &[Block], id: u64) -> Option<&str> {
    blocks.iter().find_map(|block| {
        if let Kind::Step { step: Some(n), .. } = block.kind
            && n == id
        {
            Some(block.cells.first()?.first()?.text.as_str())
        } else {
            None
        }
    })
}

/// The kind of a step, which the computer writes in English, as the user reads it.
pub(super) fn step_kind(kind: &str) -> &str {
    match kind {
        "Read" => t!("Read"),
        "Edit" => t!("Edit"),
        "Write" => t!("Write"),
        "Run" => t!("Run"),
        "Search" => t!("Search"),
        "Fetch" => t!("Fetch"),
        "Tool" => t!("Tool"),
        "Agent" => t!("Agent"),
        "Skill" => t!("Skill"),
        "Ask" => t!("Ask"),
        "Settings" => t!("Settings"),
        "Computer" => t!("Computer"),
        "Service" => t!("Service"),
        "Confirmed" => t!("Confirmed"),
        "Cancelled" => t!("Cancelled"),
        "Allowed once" => t!("Allowed once"),
        _ => kind,
    }
}

/// The text of a step with its kind as the user reads it.
pub(super) fn step_words(text: &str) -> String {
    match text.split_once("  ") {
        Some((kind @ ("Allowed once" | "Cancelled"), rest)) => {
            format!("{}  {}", step_kind(kind), step_words(rest))
        }
        Some((kind, rest)) => format!("{}  {rest}", step_kind(kind)),
        None => text.into(),
    }
}

pub(super) fn detail(
    ui: &mut Ui<'_>,
    l: &Look,
    blocks: &[Block],
    parts: &[Piece],
    title: &str,
) -> Option<String> {
    let mut link = None;
    let mut gap = 0.;
    for &part in parts {
        let at = part.start();
        let b = &blocks[at];
        let change = matches!(b.kind, Kind::Diff { .. })
            || b.kind == Kind::Text
                && blocks
                    .get(at + 1)
                    .is_some_and(|n| matches!(n.kind, Kind::Diff { .. }));
        if change {
            ui.column().w_fill().mx(-EDGE).pt(gap).children(|ui| {
                super::card::changes(ui, l, &blocks[at..], usize::MAX, true);
            });
            break;
        }
        ui.column().w_fill().pt(gap).children(|ui| {
            gap = GAP;
            match part {
                Piece::Code(from, to) => {
                    let lines = &blocks[from..to];
                    let command = from == 0 && title == "Run";
                    wrapped(ui, l, lines, command)
                }
                _ if b.kind == Kind::Fault => exit_line(ui, l, &plain_block(b)),
                _ if b.kind == Kind::Text => {
                    gap = UNIT;
                    words(ui, l, &plain_block(b), SUB, SOFT).w_fill();
                }
                _ => link = piece(ui, l, blocks, part, PAPER),
            }
        })
    }
    link
}

fn exit_line(ui: &mut Ui<'_>, l: &Look, text: &str) {
    ui.column().w_fill().pl(GROUP).children(|ui| {
        let height = SECOND * ui.theme().text_scale;
        ui.row()
            .absolute()
            .top(0)
            .left(0)
            .h(height)
            .items_center()
            .children(|ui| {
                ui.icon(IconName::Close)
                    .size(PAD)
                    .text_color(l.color(FAULT));
            });
        words(ui, l, text, SUB, FAULT).w_fill();
    });
}

/// Lines of code in their colours as one text.
pub(super) fn code_text<'u, 'a>(
    ui: &'u mut Ui<'a>,
    l: &Look,
    lines: &[Block],
    size: f32,
    height: f32,
) -> cpui::Element<'u, 'a, cpui::RichText<()>> {
    ui.rich_text(|t| {
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                t.text("\n").mono();
            }
            for span in line.cells.iter().flatten() {
                t.text(&span.text)
                    .mono()
                    .text_color(l.named(&span.tone).unwrap_or(l.color(INK)));
            }
        }
    })
    .text_size(size)
    .line_height(height)
    .aria_role(Role::Code)
}

fn wrapped(ui: &mut Ui<'_>, l: &Look, lines: &[Block], command: bool) {
    let text = lines.iter().map(plain_block).collect::<Vec<_>>().join("\n");
    let (size, line) = if command { (CODE, MONO) } else { (SUB, 19.) };
    let font = Font::mono(size * ui.theme().text_scale);
    let first = ui
        .font_system()
        .measure(font, text.lines().next().unwrap_or_default());
    let room = ui.available_width() - PAD - TOUCH - UNIT;
    let end = if first <= room { PAD } else { TOUCH + UNIT };
    ui.column()
        .w_fill()
        .rounded(GAP)
        .bg(l.color(PAPER))
        .py(GAP)
        .pl(PAD)
        .pr(end)
        .min_h(TOUCH)
        .children(|ui| {
            code_text(ui, l, lines, size, line).w_fill().selectable();
            if copy(ui, l) {
                ui.copy_text(&text)
            }
        });
}

fn copy(ui: &mut Ui<'_>, l: &Look) -> bool {
    let top = (GAP + MONO * ui.theme().text_scale / 2. - TOUCH / 2.).max(0.);
    ui.row()
        .absolute()
        .top(top)
        .right(0)
        .size(TOUCH, TOUCH)
        .center()
        .children(|ui| {
            ui.icon(IconName::Copy)
                .size(ROUND)
                .text_color(l.color(SOFT));
            press(ui, t!("Copy")).clicked()
        })
}
