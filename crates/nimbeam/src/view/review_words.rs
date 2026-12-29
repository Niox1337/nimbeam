use super::{
    code::pigment,
    common::*,
    diff_pick::{DiffPick, DiffPiece},
    palettes::*,
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Color, Key, Ui};
use nimbeam_core::LineKind;

struct DiffSpan<'a> {
    text: &'a str,
    tone: Tone,
    bg: Option<Color>,
}

/// Draws a diff cell with line number, styled code, inline comments and note input.
pub fn diff_cell(
    ui: &mut Ui<'_>,
    s: &State,
    path: &str,
    row: DiffRow,
    (ix, right): (usize, bool),
    look: &Look,
    pick: &mut DiffPick,
) {
    let Some(thread) = s.current else { return };
    let source = &s.review.grid.lines[ix];
    let number = if s.review.grid.split && !right {
        source.old
    } else {
        source.number()
    };
    let ground = match source.kind {
        LineKind::Added => ADDED,
        LineKind::Removed => REMOVED,
        _ => PAPER,
    };
    let step = s.code_step();
    let comment = number != 0 && (right || source.kind == LineKind::Removed);
    ui.key((ix, row.part, right), |ui| {
        ui.column()
            .w_fill()
            .h(row.height)
            .bg(look.color(ground))
            .overflow_hidden()
            .children(|ui| {
                let (from, part) = piece(&source.raw, row, s.review.grid.columns);
                let piece = DiffPiece {
                    line: ix,
                    right,
                    from,
                    text: part,
                    font: look.font(12., Face::Mono, false),
                };
                let code = ui.row().w_fill().h(step).items_center();
                let ((clicked, text), line) = code.children_with_response(|ui| {
                    ui.row().size(20, 18).children(|_| {});
                    let label = if row.part == 0 && number != 0 {
                        number.to_string()
                    } else {
                        String::new()
                    };
                    ui.row().w(52).pr(12).justify_end().children(|ui| {
                        digits(ui, look, &label, 11., Face::Mono, SOFT).w_fill();
                    });
                    let (_, text) = ui.row().w_fill().children_with_response(|ui| {
                        draw_diff_line(ui, look, &s.review, row, ix, step);
                        pick.mark(ui, look, &piece, step);
                    });
                    let clicked = if comment {
                        let side = if source.kind == LineKind::Removed {
                            "removed "
                        } else {
                            ""
                        };
                        let r = action(
                            ui,
                            &format!("Comment on {side}line {number}, {part}"),
                            false,
                            step,
                        );
                        if r.hovered() || r.focused() {
                            ui.row()
                                .absolute()
                                .left(0)
                                .top(0)
                                .bottom(0)
                                .w(20)
                                .center()
                                .children(|ui| symbol(ui, look, "plus", 11., ACCENT));
                        }
                        Some(r)
                    } else {
                        None
                    };
                    (clicked, text.rect())
                });
                if line.hovered() && ui.pointer().is_some_and(|(x, _)| x >= text.x) {
                    ui.set_cursor(cpui::CursorIcon::Text);
                }
                pick.observe(ui, &piece, &line, text);
                if let Some(r) = clicked
                    && !pick.dragged(ui)
                {
                    on(s, r, || {
                        Msg::Review(ReviewMsg::Write {
                            thread,
                            ix,
                            part: row.part,
                        })
                    });
                }
                if row.last && comment {
                    for (k, c) in s.history.comments.iter().enumerate() {
                        if !c.line.matches(thread, path, source) {
                            continue;
                        }
                        ui.key(("note", k), |ui| {
                            let alpha = arriving(ui);
                            ui.row()
                                .w_fill()
                                .h(28)
                                .px(10)
                                .py(2)
                                .gap(6)
                                .items_center()
                                .rounded(look.radius(6.))
                                .bg(look.color(HOVER))
                                .opacity(alpha)
                                .children(|ui| {
                                    symbol(ui, look, "text.bubble", 13., SOFT);
                                    let note = caption(ui, look, &c.text, 13., Face::Regular, INK)
                                        .w_fill()
                                        .response();
                                    hint_label(ui, look, &note, &c.text, "");
                                    let r = icon_button(ui, look, "xmark", "Remove comment");
                                    on(s, r, || Msg::Review(ReviewMsg::Remove(k)));
                                });
                        });
                    }
                }
                if comment
                    && let Some(note) = &s.review.writing
                    && (note.part == row.part || row.last && row.part < note.part)
                    && note.line.matches(thread, path, source)
                {
                    let r = ui
                        .row()
                        .w_fill()
                        .h(28)
                        .px(8)
                        .items_center()
                        .rounded(look.radius(7.))
                        .border(1, look.color(LINE))
                        .bg(look.color(PAPER))
                        .gap(6)
                        .focus_within(|st| st.border(1, look.color(ACCENT)))
                        .children(|ui| {
                            symbol(ui, look, "text.bubble", 13., SOFT);
                            field(ui, look, "Comment", &note.field, |text| {
                                s.send(Msg::Review(ReviewMsg::Edit(text)))
                            })
                        });
                    claim(ui, s, &r, Focus::Menu("comment"));
                    if r.focused() {
                        if pressed(ui, s, "field_confirm") {
                            s.send(Msg::Review(ReviewMsg::Keep));
                        }
                        if ui.take_key(Key::Escape) {
                            s.send(Msg::Review(ReviewMsg::Cancel));
                        }
                    }
                }
            });
    });
}

fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let start = i;
        let Some(c) = text[i..].chars().next() else {
            break;
        };
        i += c.len_utf8();
        if c.is_alphanumeric() || c == '_' {
            while let Some(next) = text[i..].chars().next() {
                if !next.is_alphanumeric() && next != '_' {
                    break;
                }
                i += next.len_utf8();
            }
        }
        out.push(&text[start..i]);
    }
    out
}

fn changed_words(a: &[&str], b: &[&str]) -> Vec<bool> {
    let stride = b.len() + 1;
    let mut lengths = vec![0usize; (a.len() + 1) * stride];
    for (i, a_word) in a.iter().enumerate() {
        for (j, b_word) in b.iter().enumerate() {
            let at = i * stride + j;
            lengths[at + stride + 1] = if a_word == b_word {
                lengths[at] + 1
            } else {
                lengths[at + 1].max(lengths[at + stride])
            };
        }
    }
    let mut marked = vec![true; a.len()];
    let (mut i, mut j) = (a.len(), b.len());
    while i > 0 && j > 0 {
        if a[i - 1] == b[j - 1] {
            i -= 1;
            j -= 1;
            marked[i] = false;
        } else if lengths[(i - 1) * stride + j] >= lengths[i * stride + j - 1] {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    marked
}

fn piece(text: &str, row: DiffRow, columns: usize) -> (usize, &str) {
    let cols = columns.max(1);
    let from = text.floor_char_boundary(row.part.saturating_mul(cols).min(text.len()));
    let end = text.floor_char_boundary(
        row.part
            .saturating_add(1)
            .saturating_mul(cols)
            .min(text.len()),
    );
    (from, &text[from..end])
}

fn diff_spans<'a>(
    ui: &mut Ui<'_>,
    r: &'a Review,
    row: DiffRow,
    ix: usize,
    look: &Look,
) -> Vec<DiffSpan<'a>> {
    let line = &r.grid.lines[ix];
    let tone = match line.kind {
        LineKind::Added => DONE,
        LineKind::Removed => FAULT,
        _ => INK,
    };
    let (offset, part) = piece(&line.raw, row, r.grid.columns);
    let selected = r.find.hits.get(r.find.current).copied();
    let highlight = r.find.open
        && !r.find.field.is_empty()
        && selected
            .is_some_and(|hit| hit.line as usize == ix && r.selected == Some(hit.file as usize));
    if !highlight && line.mate.is_none() && line.spans.is_empty() {
        return vec![DiffSpan {
            text: part,
            tone,
            bg: None,
        }];
    }
    let mark_color = look.color(tone);
    let marked = mark_color.alpha(mark_color.a * 0.16);
    let wait_color = look.color(WAIT);
    let found = wait_color.alpha(wait_color.a * 0.38);
    let tokens = words(part);
    let changed = if let Some(j) = line.mate
        && let Some(mate) = r.grid.lines.get(j)
    {
        let (_, other) = piece(&mate.raw, row, r.grid.columns);
        ui.local(("changed", part, other), || {
            changed_words(&tokens, &words(other))
        })
    } else {
        vec![false; tokens.len()]
    };
    let mut ranges: Vec<(usize, usize, Tone, Option<Color>)> = Vec::new();
    let mut at = offset;
    let mut next = 0;
    for (i, token) in tokens.iter().enumerate() {
        let mut pos = 0;
        while pos < token.len() {
            let mut end = token.len();
            let mut span_tone = tone;
            while next < line.spans.len() && line.spans[next].to < at {
                next += 1;
            }
            if at == 0 {
                end = end.min(1);
            } else if next < line.spans.len() {
                if line.spans[next].from < at {
                    end = end.min(pos + line.spans[next].to + 1 - at);
                    span_tone = pigment(line.spans[next].colour);
                } else {
                    end = end.min(pos + line.spans[next].from + 1 - at);
                }
            }
            let mut bg = (changed[i] && at != 0 && !token.trim().is_empty()).then_some(marked);
            if bg.is_some() {
                span_tone = INK;
            }
            if highlight && let Some(hit) = selected {
                let hit_at = hit.at as usize;
                let finish = hit_at.saturating_add(r.find.field.len());
                if at < hit_at {
                    end = end.min(pos + hit_at - at);
                } else if at < finish {
                    span_tone = INK;
                    bg = Some(found);
                    end = end.min(pos + finish - at);
                }
            }
            if !token.is_char_boundary(end) {
                end = token.len();
            }
            let raw_start = at;
            let raw_end = at + (end - pos);
            if let Some(last) = ranges.last_mut()
                && last.1 == raw_start
                && last.2 == span_tone
                && last.3 == bg
            {
                last.1 = raw_end;
            } else {
                ranges.push((raw_start, raw_end, span_tone, bg));
            }
            at = raw_end;
            pos = end;
        }
    }
    ranges
        .into_iter()
        .filter_map(|(from, to, span_tone, bg)| {
            line.raw.get(from..to).map(|text| DiffSpan {
                text,
                tone: span_tone,
                bg,
            })
        })
        .collect()
}

fn draw_diff_line(ui: &mut Ui<'_>, look: &Look, r: &Review, row: DiffRow, ix: usize, step: f32) {
    let spans = diff_spans(ui, r, row, ix, look);
    let f = look.font(12., Face::Mono, false);
    ui.rich_text::<()>(|t| {
        for span in &spans {
            let mut run = t.text(span.text).mono().text_color(look.color(span.tone));
            if let Some(bg) = span.bg {
                run = run.bg(bg);
            }
        }
    })
    .w_fill()
    .text_size(f.size)
    .line_height(step)
    .truncate();
}
