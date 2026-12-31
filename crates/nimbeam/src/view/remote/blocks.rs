//! Draws the blocks of a conversation on another computer.

use crate::view::{
    steps::{fold_mark, step_counts, step_mark, step_words},
    theme::{Face, Look, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Color, Sizing, Ui};
use nimbeam_link::{
    Block, Kind, Span, Status,
    session::{Piece, plain, plain_block},
};
use nimbeam_locale::t;

const INDENT: f32 = 14.;

/// The colour of a theme by its name.
fn named(look: &Look, name: &str) -> Option<Color> {
    let slot = COLOR_NAMES.iter().position(|n| *n == name)?;
    Some(look.color(Tone { slot: slot as u8 }))
}

pub enum Source {
    Thread,
    Step,
    Request,
}

/// Draws one piece, and returns the link that was clicked.
pub fn piece(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    blocks: &[Block],
    piece: Piece,
    pick: &mut crate::select::Pick,
    source: Source,
) -> Option<String> {
    match piece {
        Piece::One(at) => block(ui, look, &blocks[at], digits(blocks, at)),
        Piece::Steps(from, to) => {
            for (at, one) in blocks[from..to].iter().enumerate() {
                ui.key(at, |ui| step(ui, look, one, false));
            }
            None
        }
        Piece::Code(from, to)
            if blocks[from..to]
                .iter()
                .any(|b| matches!(b.kind, Kind::Diff { .. })) =>
        {
            code(ui, look, &blocks[from..to], true);
            None
        }
        Piece::Code(from, to) | Piece::Table(from, to) => {
            let rows = &blocks[from..to];
            let grid = matches!(piece, Piece::Table(..));
            let block = (source as u64, from);
            let (link, area) = ui.column().w_fill().children_with_response(|ui| {
                let (link, copy, save) = if grid {
                    (table(ui, look, rows), t!("Copy table"), t!("Save CSV"))
                } else {
                    code(ui, look, rows, false);
                    (None, t!("Copy code"), t!("Save code"))
                };
                let buttons = [("doc.on.doc", copy), ("square.and.arrow.down", save)];
                if let Some(which) = block_corner(ui, look, pick.over(block), &buttons) {
                    let (name, text) = if grid {
                        ("table.csv", table_text(rows, which == 1))
                    } else {
                        (
                            "code.txt",
                            rows.iter().map(plain_block).collect::<Vec<_>>().join("\n"),
                        )
                    };
                    if which == 0 {
                        ui.copy_text(text)
                    } else {
                        s.send(Msg::Export(Export {
                            name: name.into(),
                            bytes: text.into_bytes(),
                        }))
                    }
                }
                link
            });
            if area.hovered() {
                pick.next_code = Some(block)
            }
            link
        }
    }
}

fn table_text(rows: &[Block], csv: bool) -> String {
    let mut out = String::new();
    let sep = if csv { ',' } else { '\t' };
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            out.push_str(if csv { "\r\n" } else { "\n" });
        }
        for (j, cell) in row.cells.iter().enumerate() {
            if j > 0 {
                out.push(sep)
            }
            let value = plain(cell);
            if value.contains([sep, '"', '\r', '\n']) {
                out.push('"');
                out.push_str(&value.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(&value);
            }
        }
    }
    out
}

/// A step of the agent. Says whether it was clicked, when there is more to see.
pub fn step(ui: &mut Ui<'_>, look: &Look, block: &Block, nested: bool) -> bool {
    let Kind::Step {
        running,
        failed,
        step,
    } = block.kind
    else {
        return false;
    };
    let text = plain_block(block);
    let words = step_words(&text);
    let tone = match (failed, running) {
        (true, _) => FAULT,
        (_, true) => SOFT,
        _ => FAINT,
    };
    let height = look.font(12., Face::Mono, false).size + 10.;
    let left = if nested { 18. } else { 0. };
    ui.row().w_fill().pl(left).children(|ui| {
        let line = if step.is_some() {
            menu_item(ui, look, false, 0.)
        } else {
            ui.row().items_center()
        };
        line.w_fill().h(height).gap(6).children(|ui| {
            lead_mark(ui, |ui| {
                if running {
                    spinner(ui, look, 11., ACCENT, t!("Working"))
                } else if failed {
                    symbol(ui, look, "xmark.circle.fill", 12., tone)
                } else {
                    symbol(ui, look, step_mark(&text), 12., tone)
                }
            });
            caption(ui, look, &words, 12., Face::Mono, tone).w_fill();
            step.is_some() && action(ui, &t!("Show {text}", text = words), false, height).clicked()
        })
    })
}

/// The line that opens and closes a run of steps.
pub fn steps(ui: &mut Ui<'_>, look: &Look, blocks: &[Block], open: bool) -> bool {
    let has = |wanted: fn(&Kind) -> bool| blocks.iter().any(|b| wanted(&b.kind));
    let running = has(|k| matches!(k, Kind::Step { running: true, .. }));
    let count = |wanted: fn(&Kind) -> bool| blocks.iter().filter(|b| wanted(&b.kind)).count();
    let failed = count(|k| matches!(k, Kind::Step { failed: true, .. }));
    let ended = count(|k| matches!(k, Kind::Step { running: false, .. }));
    let count = blocks.len();
    let label = t!("{count} steps", count);
    let mut marks: Vec<&str> = vec![];
    for block in blocks {
        let mark = step_mark(
            block
                .cells
                .first()
                .map_or("", |c| c.first().map_or("", |s| &s.text)),
        );
        if !marks.contains(&mark) {
            marks.push(mark)
        }
    }
    let line = menu_item(ui, look, false, 0.).h(26).gap(6).pr(6);
    line.children(|ui| {
        lead_mark(ui, |ui| {
            if running {
                spinner(ui, look, 11., ACCENT, t!("Working"))
            } else {
                symbol(ui, look, fold_mark(open), 11., FAINT)
            }
        });
        caption(ui, look, &label, 12., Face::Regular, FAINT);
        step_counts(ui, look, ended.saturating_sub(failed), failed);
        for mark in marks {
            symbol(ui, look, mark, 12., FAINT)
        }
        let label = if open {
            t!("Collapse {count} steps", count)
        } else {
            t!("Expand {count} steps", count)
        };
        action(ui, &label, open, 26.).clicked()
    })
}

/// The digits of the number of an item, 0 when it has none.
fn number(item: &Block) -> usize {
    let mark = item.cells.first().map_or(String::new(), |cell| plain(cell));
    let number = mark.strip_suffix('.').unwrap_or_default();
    let digits = number.bytes().all(|b| b.is_ascii_digit());
    if digits { number.len() } else { 0 }
}

/// The digits of the longest number in the list of the item at `at`.
fn digits(blocks: &[Block], at: usize) -> usize {
    let own = &blocks[at];
    let same = |b: &&Block| {
        let item = b.kind == Kind::Item && b.quotes == own.quotes && number(b) > 0;
        b.inset > own.inset || item && b.inset == own.inset
    };
    if !same(&own) {
        return 0;
    }
    let before = blocks[..at].iter().rev().take_while(same);
    let list = before.chain(blocks[at..].iter().take_while(same));
    let list = list.filter(|b| b.inset == own.inset);
    list.map(number).max().unwrap_or(0)
}

fn block(ui: &mut Ui<'_>, look: &Look, block: &Block, digits: usize) -> Option<String> {
    let cell = |at: usize| block.cells.get(at).map_or(&[][..], Vec::as_slice);
    match &block.kind {
        Kind::Prompt => {
            ui.row().w_fill().justify_end().children(|ui| {
                let most = (ui.available_width() - 90.).clamp(80., 560.);
                let bubble = ui.column().max_w(most).px(14).py(10);
                let bubble = bubble.rounded(look.radius(14.)).bg(look.color(MIST));
                bubble.children(|ui| {
                    let text = plain(cell(0));
                    ink(ui, look, &text, look.size, Face::Regular, INK, true).selectable();
                })
            });
            None
        }
        Kind::Fault => {
            let area = ui.column().w_fill().px(12).py(10);
            let area = area.rounded(look.radius(8.)).bg(look.color(REMOVED));
            area.children(|ui| spans(ui, look, cell(0), 0., FAULT, false))
        }
        Kind::Step { .. } => {
            step(ui, look, block, false);
            None
        }
        Kind::Rule => {
            let rule = ui.row().w_fill().h(1).bg(look.color(LINE));
            rule.children(|_| {});
            None
        }
        Kind::Media => {
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                symbol(ui, look, "paperclip", 12., SOFT);
                caption(ui, look, &plain(cell(0)), 12.5, Face::Regular, SOFT).w_fill();
            });
            None
        }
        Kind::Part(status) => {
            part(ui, look, *status, &plain(cell(0)), &plain(cell(1)));
            None
        }
        kind => {
            let quotes = block.quotes.min(6);
            let area = ui.column().w_fill().pl(quotes as f32 * INDENT);
            area.children(|ui| {
                for at in 0..quotes {
                    let bar = ui.row().absolute().top(0).bottom(0);
                    let bar = bar.left(at as f32 * INDENT).w(2);
                    bar.bg(look.color(LINE)).children(|_| {});
                }
                let tone = if quotes > 0 { SOFT } else { INK };
                let inset = block.inset.min(6) as f32 * INDENT;
                ui.column().w_fill().pl(inset).children(|ui| match kind {
                    Kind::Heading(level) => {
                        let at = usize::from(*level).saturating_sub(1);
                        let larger = [5., 3., 1.].get(at).unwrap_or(&0.);
                        spans(ui, look, cell(0), *larger, INK, true)
                    }
                    Kind::Item => {
                        let mark = plain(cell(0));
                        let font = look.font(look.size, Face::Regular, true);
                        let widest = match digits {
                            0 => mark.clone(),
                            n => format!("{}.", "0".repeat(n)),
                        };
                        let room = ui.font_system().measure(font, &widest).ceil().max(8.);
                        ui.column().w_fill().pl(room + 6.).children(|ui| {
                            let column = ui.row().absolute().top(0).left(0).w(room);
                            let column = column.when(digits > 0, |c| c.justify_end());
                            column.children(|ui| {
                                ink(ui, look, &mark, look.size, Face::Regular, SOFT, true);
                            });
                            spans(ui, look, cell(1), 0., tone, false)
                        })
                    }
                    _ => spans(ui, look, cell(0), 0., tone, false),
                })
            })
        }
    }
}

/// A part of a score with its state.
fn part(ui: &mut Ui<'_>, look: &Look, status: Status, title: &str, doing: &str) {
    let row = ui.row().w_fill().min_h(28).gap(8).items_center();
    row.children(|ui| {
        let mark = ui.row().size(16, 16).center();
        mark.children(|ui| {
            if status == Status::Idle {
                dot(ui, look, OFF, 6.)
            } else {
                state_mark(ui, look, status)
            }
        });
        ink(ui, look, title, 13., Face::Regular, INK, false);
        caption(ui, look, doing, 12., Face::Regular, FAINT).w_fill();
    })
}

/// The state of a thread or a part, with nothing for an idle one.
pub fn state_mark(ui: &mut Ui<'_>, look: &Look, status: Status) {
    match status {
        Status::Asks => halo(ui, look, WAIT),
        Status::Working => pulse(ui, look, ACCENT, 6.),
        Status::Failed => dot(ui, look, FAULT, 6.),
        Status::Unread => dot(ui, look, ACCENT, 6.),
        Status::Idle => {}
    }
}

fn spans(
    ui: &mut Ui<'_>,
    look: &Look,
    spans: &[Span],
    larger: f32,
    tone: Tone,
    strong: bool,
) -> Option<String> {
    let face = if strong {
        Face::Semibold
    } else {
        Face::Regular
    };
    let font = look.font(look.size + larger, face, true);
    let height = look.line_height(ui.font_system(), font);
    let area = ui.column().w_fill().font(font.kind);
    let clicked = area.font_weight(font.weight).children(|ui| {
        let text = ui.rich_text(|t| {
            for (i, span) in spans.iter().enumerate() {
                let web = ["https://", "http://"]
                    .iter()
                    .any(|s| span.link.starts_with(s));
                let mut run = if web {
                    t.link(&span.text, i).text_color(look.foreground(ACCENT))
                } else {
                    t.text(&span.text)
                };
                for mark in span.look.chars() {
                    run = match mark {
                        'b' => run.font_bold(),
                        'i' => run.italic(),
                        's' => run.line_through(),
                        'c' => run.mono().bg(look.color(MIST)),
                        _ => run,
                    }
                }
                if !web && let Some(color) = named(look, &span.tone) {
                    run.text_color(color);
                }
            }
        });
        let text = text.w_fill().text_size(font.size).line_height(height);
        text.text_color(look.foreground(tone))
            .selectable()
            .clicked_key()
    });
    clicked.map(|i: usize| spans[i].link.clone())
}

/// A line of code in its colours.
pub fn code_text<'u, 'a, 's>(
    ui: &'u mut Ui<'a>,
    look: &Look,
    spans: impl Iterator<Item = &'s Span>,
) -> cpui::Element<'u, 'a, cpui::RichText<()>> {
    ui.rich_text::<()>(|t| {
        for span in spans {
            let color = named(look, &span.tone);
            t.text(&span.text)
                .mono()
                .text_color(color.unwrap_or(look.color(INK)));
        }
    })
}

/// Lines of code or of a change, which scroll to the side together.
fn code(ui: &mut Ui<'_>, look: &Look, lines: &[Block], diff: bool) {
    let font = look.font(13., Face::Mono, false);
    let height = look.line_height(ui.font_system(), font);
    let widths = lines
        .iter()
        .map(|line| ui.font_system().measure(font, &plain_block(line)));
    let width = widths.fold(0., f32::max).ceil() + 24.;
    let tools = if diff { 0. } else { 60. };
    let width = width.max(ui.available_width() - tools);
    let area = ui
        .column()
        .w_fill()
        .rounded(look.radius(8.))
        .pr(tools)
        .bg(look.color(MIST));
    area.children(|ui| {
        let scroll = ui.scroll().flex_row().w_fill().h(Sizing::Fit);
        scroll.children(|ui| {
            ui.column().w(width).py(10).children(|ui| {
                for line in lines {
                    let ground = match line.kind {
                        Kind::Diff { added: true, .. } => ADDED,
                        Kind::Diff { removed: true, .. } => REMOVED,
                        _ => MIST,
                    };
                    let row = ui.row().w_fill().px(12).min_h(height);
                    row.bg(look.color(ground)).children(|ui| {
                        code_text(ui, look, line.cells.iter().flatten())
                            .text_size(font.size)
                            .line_height(height)
                            .selectable();
                    })
                }
            })
        });
    })
}

fn table(ui: &mut Ui<'_>, look: &Look, rows: &[Block]) -> Option<String> {
    let mut clicked = None;
    let columns = rows
        .iter()
        .map(|r| r.cells.len())
        .max()
        .unwrap_or_default()
        .max(1);
    let narrow = ui.available_width() / (columns as f32) < 120.;
    for (i, row) in rows.iter().enumerate() {
        let head = matches!(row.kind, Kind::Table { head: true });
        ui.key(i, |ui| {
            // A share of the width stays the same with a long word in the cell.
            let share = Sizing::Percent(1. / columns as f32);
            ui.row()
                .w_fill()
                .py(6)
                .when(narrow, |r| r.pr(60))
                .items_start()
                .children(|ui| {
                    for (k, cell) in row.cells.iter().enumerate() {
                        let inset = if !narrow && i == 0 && k + 1 == columns {
                            64.
                        } else {
                            14.
                        };
                        ui.column().w(share).min_w(0).pr(inset).children(|ui| {
                            clicked = spans(ui, look, cell, -1., INK, head).or(clicked.take())
                        })
                    }
                });
            let rule = ui.row().w_fill().h(1).bg(look.color(LINE));
            rule.children(|_| {})
        })
    }
    clicked
}
