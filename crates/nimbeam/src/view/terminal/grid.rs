//! 网格的绘制：终端颜色换算、按样式分段绘制一行、光标、输入法组字。

use cpui::{CellSpan, Color, Font, FontKind, FontWeight, Frame, Metrics, Rect, Stroke};
use winc_pty::protocol::{Attrs, Color as TermColor, CursorShape, Line, Run, Style, Underline};
use winc_pty::width::{cells, is_emoji_tail};

use super::box_drawing::draw_box_drawing;
use super::colors::{TerminalPalette, readable};
use super::powerline::draw_powerline;
use crate::terminal::tab::TermTab;

const CURLY_STEP: f32 = 3.0;
const TEXT_LINE_WIDTH: f32 = 1.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct GridFont {
    pub size: f32,
    pub cell: f32,
    pub line_height: f32,
    pub metrics: Metrics,
}

impl GridFont {
    pub(super) fn mono(&self) -> Font {
        Font::new(FontKind::Mono, self.size)
    }

    pub(super) fn baseline(&self, row: Rect) -> f32 {
        (row.y + (row.h - (self.metrics.ascent + self.metrics.descent)) / 2.0 + self.metrics.ascent)
            .round()
    }
}

/// 一段文字绘制用的颜色（见 [`Colors::style`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Paint {
    pub(super) fg: Color,
    pub(super) shape: Color,
    pub(super) bg: Option<Color>,
}

pub(super) fn is_shape(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259f}' | '\u{e0b0}'..='\u{e0d7}')
}

fn is_private_use(c: char) -> bool {
    !is_shape(c)
        && matches!(
            c,
            '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}'
        )
}

#[allow(clippy::too_many_arguments)]
fn spare_cell(
    c: char,
    w: usize,
    col: usize,
    part_idx: usize,
    after: &str,
    parts: &[Segment<'_>],
    styles: &[Paint],
    marks: &[(usize, usize, Color)],
    cell: f32,
    row_width: f32,
) -> usize {
    if w != 1 || !is_private_use(c) {
        return 0;
    }
    let next = col + 1;
    if (next as f32 + 1.0) * cell > row_width + 0.5 {
        return 0;
    }
    if marks
        .iter()
        .any(|&(s, e, _)| (s..e).contains(&col) != (s..e).contains(&next))
    {
        return 0;
    }
    if let Some((next_ch, _)) = cells(after).find(|&(_, w)| w > 0) {
        return usize::from(next_ch == ' ');
    }
    let current_bg = styles[part_idx].bg;
    if let Some((next_part, next_style)) = parts.get(part_idx + 1).zip(styles.get(part_idx + 1))
        && next_part.start == next
    {
        let clean = next_style.bg == current_bg
            && next_part.style.attrs.underline() == Underline::None
            && !next_part.style.attrs.has(Attrs::STRIKE);
        return usize::from(
            clean
                && cells(next_part.text)
                    .find(|&(_, w)| w > 0)
                    .is_some_and(|(ch, _)| ch == ' '),
        );
    }
    usize::from(current_bg.is_none())
}

pub(super) struct Colors<'a> {
    pub(super) p: &'a TerminalPalette,
    pub(super) reverse: bool,
    pub(super) min: f32,
}

impl Colors<'_> {
    pub(super) fn default_fg(&self) -> Color {
        if self.reverse { self.p.bg } else { self.p.fg }
    }

    pub(super) fn default_bg(&self) -> Color {
        if self.reverse { self.p.fg } else { self.p.bg }
    }

    fn resolve(&self, color: TermColor, default: Color) -> Color {
        match color {
            TermColor::Default => default,
            TermColor::Indexed(i @ 0..=15) => self.p.ansi[usize::from(i)],
            TermColor::Indexed(i) => {
                let [r, g, b] = winc_pty::protocol::Theme::default().color(i);
                rgb(r, g, b)
            }
            TermColor::Rgb(r, g, b) => rgb(r, g, b),
        }
    }

    pub(super) fn style(&self, style: &Style) -> Paint {
        let attrs = style.attrs;
        let mut fg = self.resolve(style.fg, self.default_fg());
        let mut bg = match style.bg {
            TermColor::Default => None,
            color => Some(self.resolve(color, self.default_bg())),
        };
        if attrs.has(Attrs::INVERSE) {
            let back = bg.unwrap_or_else(|| self.default_bg());
            bg = Some(fg);
            fg = back;
        }
        let under = bg.unwrap_or_else(|| self.default_bg());
        if attrs.has(Attrs::DIM) {
            fg = blend(fg, under, 0.5);
        }
        if attrs.has(Attrs::HIDDEN) {
            fg = under;
        }
        let shape = fg;
        if !attrs.has(Attrs::HIDDEN) && !attrs.has(Attrs::DIM) {
            fg = readable(fg, under, self.min);
        }
        Paint { fg, shape, bg }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::hex(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
}

fn blend(fg: Color, bg: Color, t: f32) -> Color {
    let mix = |a: f32, b: f32| a * t + b * (1.0 - t);
    Color {
        r: mix(fg.r, bg.r),
        g: mix(fg.g, bg.g),
        b: mix(fg.b, bg.b),
        a: 1.0,
    }
}

pub(super) struct Segment<'a> {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) text: &'a str,
    style: Style,
}

pub(super) fn segments(line: &Line) -> Vec<Segment<'_>> {
    let default = [Run {
        start: 0,
        style: Style::default(),
    }];
    let runs = if line.runs.is_empty() {
        &default[..]
    } else {
        &line.runs[..]
    };

    let mut out = Vec::with_capacity(runs.len());
    let (mut col, mut byte) = (0, 0);
    let mut chars = cells(&line.text).peekable();
    for (i, run) in runs.iter().enumerate() {
        let until = runs.get(i + 1).map_or(usize::MAX, |r| usize::from(r.start));
        let (start, from) = (col, byte);
        while let Some(&(c, w)) = chars.peek() {
            if w > 0 && col >= until {
                break;
            }
            col += w;
            byte += c.len_utf8();
            chars.next();
        }
        out.push(Segment {
            start,
            end: col,
            text: &line.text[from..byte],
            style: run.style,
        });
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_line(
    frame: &mut Frame<'_>,
    gf: &GridFont,
    colors: &Colors<'_>,
    line: &Line,
    row: Rect,
    baseline: f32,
    marks: &[(usize, usize, Color)],
    clip: Rect,
) {
    let (cell, size) = (gf.cell, gf.size);
    let parts = segments(line);
    let styles: Vec<Paint> = parts.iter().map(|p| colors.style(&p.style)).collect();
    let x_of = |col: usize| row.x + col as f32 * cell;

    for (part, paint) in parts.iter().zip(&styles) {
        if let Some(bg) = paint.bg
            && part.end > part.start
        {
            let rect = Rect::new(
                x_of(part.start),
                row.y,
                (part.end - part.start) as f32 * cell,
                row.h,
            );
            frame.rect_clipped(rect, 0.0, bg, clip);
        }
    }
    for &(start, end, color) in marks {
        let end = end.min(start + 10_000).max(start);
        let rect = Rect::new(x_of(start), row.y, (end - start) as f32 * cell, row.h);
        frame.rect_clipped(rect, 0.0, color, clip);
    }

    for (part_idx, (part, &Paint { fg, shape, .. })) in parts.iter().zip(&styles).enumerate() {
        let attrs = part.style.attrs;
        let mut font = Font::new(FontKind::Mono, size);
        if attrs.has(Attrs::BOLD) {
            font.weight = FontWeight::BOLD;
        }
        font.italic = attrs.has(Attrs::ITALIC);
        let mut col = part.start;
        let mut base: Option<(usize, usize)> = None;
        let (mut offset, mut joined) = (0, 0);
        if !attrs.has(Attrs::HIDDEN) {
            if !part.text.is_empty() && part.text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
                frame.cell_ascii_run(
                    font,
                    (x_of(part.start), baseline),
                    cell,
                    part.text,
                    fg,
                    clip,
                );
            } else {
                for (c, w) in cells(part.text) {
                    let rest = &part.text[offset..];
                    offset += c.len_utf8();
                    if offset <= joined {
                        col += w;
                        continue;
                    }
                    if w == 0 {
                        if !is_emoji_tail(c) {
                            let at = base.map(|(at, cells)| (x_of(at), cells));
                            draw_mark(frame, (font, cell), (at, x_of(col), baseline), c, fg, clip);
                        }
                        continue;
                    }
                    base = Some((col, w));
                    let at = Rect::new(x_of(col), row.y, w as f32 * cell, row.h);
                    let fg = if is_shape(c) { shape } else { fg };
                    let whole = sequence_prefix(rest).filter(|unit| {
                        let span = cells(unit).map(|(_, w)| w).sum();
                        let x = x_of(col);
                        frame.cell_sequence(size, (x, baseline), cell, span, unit, fg, clip)
                    });
                    if let Some(unit) = whole {
                        joined = offset - c.len_utf8() + unit.len();
                    } else if c != ' ' && !draw_cell_graphic(frame, c, at, fg, clip) {
                        let at = (x_of(col), baseline);
                        let spare = spare_cell(
                            c,
                            w,
                            col,
                            part_idx,
                            &part.text[offset..],
                            &parts,
                            &styles,
                            marks,
                            cell,
                            row.w,
                        );
                        let span = CellSpan::new(w).with_spare(spare);
                        frame.cell_char_in(font, at, cell, span, c, fg, clip);
                    }
                    col += w;
                }
            }
        }
        let span = |y: f32, h: f32| {
            Rect::new(
                x_of(part.start),
                y,
                (part.end - part.start) as f32 * cell,
                h,
            )
        };
        let underline = attrs.underline();
        if underline != Underline::None && part.end > part.start {
            let color = match part.style.underline_color {
                TermColor::Default => fg,
                c => colors.resolve(c, fg),
            };
            let (x0, x1) = (x_of(part.start), x_of(part.end));
            draw_underline(frame, underline, (x0, x1), baseline + 2.0, color, clip);
        }
        if attrs.has(Attrs::STRIKE) && part.end > part.start {
            let y = (baseline - gf.metrics.x_height / 2.0).round();
            frame.rect_clipped(span(y, 1.0), 0.0, fg, clip);
        }
    }
}

fn sequence_prefix(text: &str) -> Option<&str> {
    let mut chars = text.chars();
    let (first, next) = (chars.next()?, chars.next()?);
    if !winc_emoji::may_join(first, next) {
        return None;
    }
    let len = winc_emoji::sequence_len(text.chars());
    let end = text
        .char_indices()
        .nth(len)
        .map_or(text.len(), |(at, _)| at);
    (len > 1).then(|| &text[..end])
}

fn draw_mark(
    frame: &mut Frame<'_>,
    (font, cell): (Font, f32),
    (base, end, baseline): (Option<(f32, usize)>, f32, f32),
    c: char,
    color: Color,
    clip: Rect,
) {
    let mut buf = [0; 4];
    let advance = frame.measure(font, c.encode_utf8(&mut buf));
    let (x, cells) = match base {
        Some(base) if advance > 0.0 => base,
        _ => (end, 0),
    };
    frame.cell_char(font, (x, baseline), cell, cells, c, color, clip);
}

pub(super) fn block_parts(c: char, mut part: impl FnMut([f32; 4], f32)) -> bool {
    const UPPER_LEFT: [f32; 4] = [0.0, 0.0, 0.5, 0.5];
    const UPPER_RIGHT: [f32; 4] = [0.5, 0.0, 1.0, 0.5];
    const LOWER_LEFT: [f32; 4] = [0.0, 0.5, 0.5, 1.0];
    const LOWER_RIGHT: [f32; 4] = [0.5, 0.5, 1.0, 1.0];
    const FULL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    let eighths = |n: u32| n as f32 / 8.0;
    let code = u32::from(c);
    let quadrants: &[[f32; 4]] = match c {
        '\u{2580}' => &[[0.0, 0.0, 1.0, 0.5]],
        '\u{2581}'..='\u{2588}' => {
            part([0.0, 1.0 - eighths(code - 0x2580), 1.0, 1.0], 1.0);
            return true;
        }
        '\u{2589}'..='\u{258F}' => {
            part([0.0, 0.0, eighths(0x2590 - code), 1.0], 1.0);
            return true;
        }
        '\u{2590}' => &[[0.5, 0.0, 1.0, 1.0]],
        '\u{2591}'..='\u{2593}' => {
            part(FULL, (code - 0x2590) as f32 * 0.25);
            return true;
        }
        '\u{2594}' => &[[0.0, 0.0, 1.0, 0.125]],
        '\u{2595}' => &[[0.875, 0.0, 1.0, 1.0]],
        '\u{2596}' => &[LOWER_LEFT],
        '\u{2597}' => &[LOWER_RIGHT],
        '\u{2598}' => &[UPPER_LEFT],
        '\u{2599}' => &[UPPER_LEFT, LOWER_LEFT, LOWER_RIGHT],
        '\u{259A}' => &[UPPER_LEFT, LOWER_RIGHT],
        '\u{259B}' => &[UPPER_LEFT, UPPER_RIGHT, LOWER_LEFT],
        '\u{259C}' => &[UPPER_LEFT, UPPER_RIGHT, LOWER_RIGHT],
        '\u{259D}' => &[UPPER_RIGHT],
        '\u{259E}' => &[UPPER_RIGHT, LOWER_LEFT],
        '\u{259F}' => &[UPPER_RIGHT, LOWER_LEFT, LOWER_RIGHT],
        _ => return false,
    };
    for &quadrant in quadrants {
        part(quadrant, 1.0);
    }
    true
}

fn draw_cell_graphic(frame: &mut Frame<'_>, c: char, at: Rect, color: Color, clip: Rect) -> bool {
    draw_box_drawing(frame, c, at, color, clip)
        || draw_block_element(frame, c, at, color, clip)
        || draw_powerline(frame, c, at, color, clip)
}

fn draw_block_element(frame: &mut Frame<'_>, c: char, at: Rect, color: Color, clip: Rect) -> bool {
    block_parts(c, |[left, top, right, bottom], opacity| {
        let rect = Rect::new(
            at.x + left * at.w,
            at.y + top * at.h,
            (right - left) * at.w,
            (bottom - top) * at.h,
        );
        frame.rect_clipped(rect, 0.0, color.alpha(opacity), clip);
    })
}

fn draw_underline(
    frame: &mut Frame<'_>,
    underline: Underline,
    (x0, x1): (f32, f32),
    y: f32,
    color: Color,
    clip: Rect,
) {
    let line = |frame: &mut Frame<'_>, from: f32, to: f32, y: f32| {
        frame.rect_clipped(Rect::new(from, y, to.min(x1) - from, 1.0), 0.0, color, clip);
    };
    let start = x0.max(clip.x);
    let end = x1.min(clip.right());
    let steps = |period: f32| {
        let first = x0 + ((start - x0) / period).floor() * period;
        (0..)
            .map(move |i| first + i as f32 * period)
            .take_while(move |&x| x < end)
    };
    match underline {
        Underline::None => {}
        Underline::Single => line(frame, x0, x1, y),
        Underline::Double => {
            line(frame, x0, x1, y);
            line(frame, x0, x1, y + 2.0);
        }
        Underline::Dotted => steps(2.0).for_each(|x| line(frame, x, x + 1.0, y)),
        Underline::Dashed => steps(5.0).for_each(|x| line(frame, x, x + 3.0, y)),
        Underline::Curly => draw_curly_underline(frame, (x0, x1), y, color, clip),
    }
}

fn draw_curly_underline(
    frame: &mut Frame<'_>,
    (x0, x1): (f32, f32),
    y: f32,
    color: Color,
    clip: Rect,
) {
    let start = x0.max(clip.x);
    let end = x1.min(clip.right());
    let first = x0 + ((start - x0) / CURLY_STEP).floor() * CURLY_STEP;
    let wave: Vec<Stroke> = (0..)
        .map(|i| first + i as f32 * CURLY_STEP)
        .take_while(|&x| x < end)
        .map(|x| {
            let up = ((x - x0) / CURLY_STEP).round() as i64 % 2 == 0;
            let (a, b) = if up {
                (y + 1.5, y - 0.5)
            } else {
                (y - 0.5, y + 1.5)
            };
            Stroke::Line(x, a, (x + CURLY_STEP).min(x1), b)
        })
        .collect();
    frame.stroke(&wave, TEXT_LINE_WIDTH, color, clip);
}

pub(super) fn width_at(line: &Line, col: usize) -> usize {
    let mut at = 0;
    for (_, w) in cells(&line.text) {
        if w == 0 {
            continue;
        }
        if at == col {
            return w;
        }
        at += w;
        if at > col {
            break;
        }
    }
    1
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_cursor(
    frame: &mut Frame<'_>,
    gf: &GridFont,
    colors: &Colors<'_>,
    tab: &TermTab,
    at: Rect,
    focused: bool,
    clip: Rect,
) {
    let (caret, ink) = if colors.reverse {
        (colors.default_fg(), colors.default_bg())
    } else {
        (colors.p.cursor, colors.p.cursor_text)
    };
    let (ascent, descent) = (gf.metrics.ascent, gf.metrics.descent);
    let baseline = gf.baseline(at);
    let top = (baseline - ascent).round().clamp(at.y, at.bottom());
    let bottom = (baseline + descent).round().clamp(top, at.bottom());
    let body = Rect::new(at.x, top, at.w, bottom - top);
    if body.h == 0.0 {
        return;
    }
    if !focused {
        let mut edge = |r: Rect| frame.rect_clipped(r, 0.0, caret, clip);
        let thickness = body.h.min(1.0);
        edge(Rect::new(body.x, body.y, body.w, thickness));
        edge(Rect::new(body.x, bottom - thickness, body.w, thickness));
        edge(Rect::new(body.x, body.y, 1.0, body.h));
        edge(Rect::new(body.right() - 1.0, body.y, 1.0, body.h));
        return;
    }
    let shape = tab.cursor.shape.unwrap_or(CursorShape::Block);
    match shape {
        CursorShape::Bar => {
            frame.rect_clipped(Rect::new(body.x, body.y, 2.0, body.h), 0.0, caret, clip);
        }
        CursorShape::Underline => {
            let thickness = body.h.min(2.0);
            frame.rect_clipped(
                Rect::new(body.x, bottom - thickness, body.w, thickness),
                0.0,
                caret,
                clip,
            );
        }
        CursorShape::Block => {
            frame.rect_clipped(body, 0.0, caret, clip);
            let row = tab.rows.get(usize::from(tab.cursor.row));
            if let Some(cluster) =
                row.and_then(|line| cluster_at(line, usize::from(tab.cursor.col)))
            {
                let ink_clip = clip.intersect(Rect::new(clip.x, body.y, clip.w, body.h));
                draw_cluster(frame, gf, &cluster, at, ink, ink_clip);
            }
        }
    }
}

pub(super) struct Cluster {
    pub(super) base: char,
    pub(super) marks: Vec<char>,
    pub(super) text: String,
    pub(super) style: Style,
}

pub(super) fn cluster_at(line: &Line, col: usize) -> Option<Cluster> {
    let parts = segments(line);
    let part = parts.iter().find(|p| p.start <= col && col < p.end)?;
    let mut at = part.start;
    let mut found: Option<Cluster> = None;
    for (c, w) in cells(part.text) {
        match (&mut found, w) {
            (Some(cluster), 0) if !is_emoji_tail(c) => cluster.marks.push(c),
            (Some(cluster), 0) => cluster.text.push(c),
            (None, 0) => {}
            (Some(_), _) => break,
            (None, _) if at == col => {
                found = Some(Cluster {
                    base: c,
                    marks: Vec::new(),
                    text: c.to_string(),
                    style: part.style,
                });
            }
            (None, _) => at += w,
        }
    }
    found.filter(|cluster| cluster.base != ' ')
}

fn draw_cluster(
    frame: &mut Frame<'_>,
    gf: &GridFont,
    cluster: &Cluster,
    at: Rect,
    color: Color,
    clip: Rect,
) {
    let attrs = cluster.style.attrs;
    if attrs.has(Attrs::HIDDEN) || draw_cell_graphic(frame, cluster.base, at, color, clip) {
        return;
    }
    let (cell, size) = (gf.cell, gf.size);
    let mut font = Font::new(FontKind::Mono, size);
    if attrs.has(Attrs::BOLD) {
        font.weight = FontWeight::BOLD;
    }
    font.italic = attrs.has(Attrs::ITALIC);
    let cells = ((at.w / cell).round() as usize).max(1);
    let baseline = gf.baseline(at);
    if let Some(unit) = sequence_prefix(&cluster.text)
        && frame.cell_sequence(size, (at.x, baseline), cell, cells, unit, color, clip)
    {
        return;
    }
    frame.cell_char(
        font,
        (at.x, baseline),
        cell,
        cells,
        cluster.base,
        color,
        clip,
    );
    for &mark in &cluster.marks {
        draw_mark(
            frame,
            (font, cell),
            (Some((at.x, cells)), at.right(), baseline),
            mark,
            color,
            clip,
        );
    }
}

pub(super) fn draw_preedit(
    frame: &mut Frame<'_>,
    gf: &GridFont,
    palette: &TerminalPalette,
    preedit: &str,
    cursor: Option<std::ops::Range<usize>>,
    (x, y): (f32, f32),
    clip: Rect,
) {
    let cell = gf.cell;
    let total_cells: usize = cells(preedit).map(|(_, w)| w).sum();
    let width = total_cells as f32 * cell;
    let start_x = x.min(clip.right() - width).max(clip.x);
    let row = Rect::new(start_x, y, width, gf.line_height);
    frame.rect_clipped(row, 0.0, palette.bg, clip);
    let baseline = gf.baseline(row);
    let font = gf.mono();
    let mut col = 0usize;
    for (c, w) in cells(preedit) {
        if w > 0 {
            frame.cell_char(
                font,
                (start_x + col as f32 * cell, baseline),
                cell,
                w,
                c,
                palette.preedit,
                clip,
            );
            col += w;
        }
    }
    frame.rect_clipped(
        Rect::new(start_x, baseline + 2.0, width, 1.0),
        0.0,
        palette.accent,
        clip,
    );
    let caret_byte = cursor.map_or(preedit.len(), |r| r.end.min(preedit.len()));
    let prefix = preedit.get(..caret_byte).unwrap_or(preedit);
    let caret_cells: usize = cells(prefix).map(|(_, w)| w).sum();
    let caret_x = start_x + caret_cells as f32 * cell;
    frame.rect_clipped(
        Rect::new(caret_x.round(), y + 1.0, 2.0, gf.line_height - 2.0),
        1.0,
        palette.cursor,
        clip,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(bg: Option<Color>) -> Paint {
        Paint {
            fg: Color::hex(0xffffff),
            shape: Color::hex(0xffffff),
            bg,
        }
    }

    #[test]
    fn pua_icons_borrow_only_compatible_trailing_space() {
        let icon = '\u{f179}';
        let style = Style::default();
        let seg = |start, end, text, style| Segment {
            start,
            end,
            text,
            style,
        };

        let parts = [seg(0, 2, "\u{f179} ", style)];
        let styles = [paint(None)];
        assert_eq!(
            spare_cell(icon, 1, 0, 0, " ", &parts, &styles, &[], 10.0, 100.0),
            1
        );

        let parts_tight = [seg(0, 2, "\u{f179}a", style)];
        assert_eq!(
            spare_cell(icon, 1, 0, 0, "a", &parts_tight, &styles, &[], 10.0, 100.0),
            0
        );

        let parts_split = [seg(0, 1, "\u{f179}", style), seg(1, 2, " ", style)];
        assert_eq!(
            spare_cell(
                icon,
                1,
                0,
                0,
                "",
                &parts_split,
                &[paint(None), paint(None)],
                &[],
                10.0,
                100.0,
            ),
            1
        );
        assert_eq!(
            spare_cell(
                icon,
                1,
                0,
                0,
                "",
                &parts_split,
                &[paint(None), paint(Some(Color::hex(0x222222)))],
                &[],
                10.0,
                100.0,
            ),
            0
        );

        let mark = [(1, 2, Color::hex(0x336699))];
        assert_eq!(
            spare_cell(icon, 1, 0, 0, " ", &parts, &styles, &mark, 10.0, 100.0),
            0
        );

        assert_eq!(
            spare_cell('\u{e0b0}', 1, 0, 0, " ", &parts, &styles, &[], 10.0, 100.0),
            0
        );
        assert_eq!(
            spare_cell(icon, 1, 0, 0, " ", &parts, &styles, &[], 10.0, 10.0),
            0
        );
    }
}
