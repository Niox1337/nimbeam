use super::{
    icons::draw,
    inline::{Inline, Marks, spans},
    markdown::{Block, Kind, Reply},
    palettes::*,
    theme::{Face, Look},
    typeset::{self, Drawing},
    widgets::text_button,
};
use crate::select::{Drawn, Node, Pick};
use cpui::{CursorIcon, Font, FontSystem, Rect, Sizing, Ui};
use plinth_markdown::Align;
use std::{ops::Range, rc::Rc};

struct Row<'a, 'b> {
    look: &'b Look,
    pick: &'b mut Pick,
    node: Node,
    reply: &'a Reply,
    segment: Option<(f32, usize)>,
    align: Align,
    opened: Option<&'a str>,
}

fn line_text<'a>(
    ui: &mut Ui<'_>,
    look: &Look,
    body: &'a Inline,
    t: &Drawn<'_>,
    tone: Tone,
    height: f32,
) -> (Option<&'a str>, bool) {
    let (opened, r) = ui
        .rich_text(|rich| {
            if body.runs.is_empty() {
                rich.text(body.text.get(t.range.clone()).unwrap_or_default());
            } else {
                let start = body
                    .runs
                    .partition_point(|run| run.range.end <= t.range.start);
                for run in &body.runs[start..] {
                    if run.range.start >= t.range.end {
                        break;
                    }
                    let lo = run.range.start.max(t.range.start);
                    let hi = run.range.end.min(t.range.end);
                    let Some(piece) = body.text.get(lo..hi) else {
                        continue;
                    };
                    let span = if run.link.is_empty() {
                        rich.text(piece)
                    } else {
                        rich.link(piece, run.link.as_str())
                    };
                    let mut span = span.text_color(look.color(run.style));
                    if run.marks != Marks::default() {
                        let font = run.marks.font(t.font);
                        span = span.font_weight(font.weight);
                        if run.marks.italic {
                            span = span.italic()
                        }
                        if run.marks.strike {
                            span = span.line_through()
                        }
                        if run.marks.code {
                            span.mono().bg(look.color(MIST));
                        }
                    }
                }
            }
        })
        .w_fill()
        .text_size(t.font.size)
        .line_height(height)
        .text_color(look.color(tone))
        .key_with_response();
    (opened, r.hovered())
}
/// The formulas of a line with their drawings, and the room they need above and below the text.
struct Formulas {
    drawn: Vec<(Range<usize>, Rc<Drawing>)>,
    baseline: f32,
    above: f32,
    below: f32,
}
impl Formulas {
    fn of(fonts: &FontSystem, t: &Drawn<'_>, height: f32) -> Self {
        let m = fonts.metrics(t.font);
        let baseline = (height - m.ascent - m.descent) / 2. + m.ascent;
        let drawn = spans(t.runs, t.range.clone(), t.font).filter_map(|part| {
            let drawing = part.formula?.formula(fonts, t.text, part.font);
            Some((part.range, drawing))
        });
        let drawn: Vec<_> = drawn.collect();
        let most = |room: fn(&Drawing) -> f32, has: f32| {
            let most = drawn.iter().map(|(_, d)| room(d) - has).fold(0., f32::max);
            most.ceil()
        };
        Self {
            above: most(|d| d.above, baseline),
            below: most(|d| d.below, height - baseline),
            baseline,
            drawn,
        }
    }
}
/// Draws the text and the formulas of a line next to each other.
fn rich_line<'a>(
    ui: &mut Ui<'_>,
    look: &Look,
    body: &'a Inline,
    t: &Drawn<'_>,
    tone: Tone,
    height: f32,
    formulas: &Formulas,
) -> (Option<&'a str>, bool) {
    if formulas.drawn.is_empty() {
        return line_text(ui, look, body, t, tone, height);
    }
    let fonts = ui.font_system().clone();
    let (mut opened, mut hovered, mut x) = (None, false, 0.);
    let mut from = t.range.start;
    let end = (t.range.end..t.range.end, Rc::default());
    for (range, drawing) in formulas.drawn.iter().chain([&end]) {
        let text = Drawn {
            range: from..range.start,
            ..*t
        };
        if !text.range.is_empty() {
            let width = text.width(&fonts);
            let place = ui.row().absolute().left(x).top(formulas.above);
            let (link, over) = place
                .w(width + 8.)
                .h(height)
                .children(|ui| line_text(ui, look, body, &text, tone, height));
            opened = link.or(opened);
            hovered |= over;
            x += width
        }
        if !range.is_empty() {
            let run = body.runs.iter().find(|r| r.range.start == range.start);
            let ink = look.color(run.map_or(tone, |r| r.style));
            ui.row().absolute().left(x - 2.).top(0).children(|ui| {
                let baseline = formulas.above + formulas.baseline;
                ui.canvas(drawing.width + 4., baseline + height + formulas.below)
                    .aria_label(&body.text[range.clone()])
                    .paint(|p| drawing.paint(p, (2., baseline), 1., Some(ink)));
            });
            x += drawing.width
        }
        from = range.end
    }
    (opened, hovered)
}
impl<'a> Row<'a, '_> {
    fn cell(&mut self, ui: &mut Ui<'_>, body: &'a Inline, font: Font, tone: Tone) {
        let look = self.look;
        let height = look.line_height(ui.font_system(), font);
        let (width, part) = self.segment.unwrap_or_else(|| (ui.available_width(), 0));
        let fonts = ui.font_system().clone();
        let rows = body.layout(&fonts, font, width, look.revision);
        let count = if self.segment.is_some() {
            GROUP
        } else {
            rows.len()
        };
        for range in rows.iter().skip(part * GROUP).take(count).cloned() {
            let t = Drawn {
                node: self.node,
                text: &body.text,
                font,
                range,
                runs: body.styled(),
            };
            let formulas = Formulas::of(&fonts, &t, height);
            let tall = formulas.above + height + formulas.below;
            let line = |ui: &mut Ui<'_>| {
                let row = match self.align {
                    Align::Center | Align::Right => ui.row().w(t.width(&fonts).ceil().min(width)),
                    _ => ui.row().w_fill(),
                };
                row.h(tall)
                    .font(font.kind)
                    .font_weight(font.weight)
                    .children_with_response(|ui| {
                        let r = rich_line(ui, look, body, &t, tone, height, &formulas);
                        self.pick.marks(ui, look, &t, tall);
                        r
                    })
            };
            let ((opened, link), line) = match self.align {
                Align::Center => ui.row().w_fill().justify_center().children(line),
                Align::Right => ui.row().w_fill().justify_end().children(line),
                _ => line(ui),
            };
            if line.hovered() && !link {
                ui.set_cursor(CursorIcon::Text)
            }
            self.pick.observe(&fonts, &t, line.rect());
            if opened.is_some() && (!self.pick.held || !self.pick.moved) {
                self.opened = opened
            }
        }
    }
    fn render(&mut self, ui: &mut Ui<'_>, block: &'a Block) {
        let look = self.look;
        let font = look.font(look.size, Face::Regular, true);
        let Some(body) = block.cells.first() else {
            rule(ui, look);
            return;
        };
        match block.kind {
            Kind::Rule => rule(ui, look),
            Kind::Paragraph => self.cell(ui, body, font, INK),
            Kind::Line(tone) => self.cell(ui, body, font, tone),
            Kind::Diff(side) => {
                let font = look.font(look.size - 1., Face::Mono, false);
                ui.column()
                    .w_fill()
                    .px(8)
                    .bg(look.color(side))
                    .children(|ui| self.cell(ui, body, font, INK))
            }
            Kind::Heading(level) => {
                let larger = [5., 3., 1.]
                    .get(usize::from(level).saturating_sub(1))
                    .unwrap_or(&0.);
                let font = look.font(look.size + larger, Face::Semibold, true);
                self.cell(ui, body, font, INK)
            }
            Kind::Task(done) => ui.row().w_fill().gap(6).items_start().children(|ui| {
                let height = look.line_height(ui.font_system(), font);
                let (mark, tone, name) = if done {
                    ("checkmark.square.fill", ACCENT, "Done")
                } else {
                    ("square", FAINT, "Open")
                };
                ui.row().size(14, height).center().children(|ui| {
                    ui.canvas(14, 14)
                        .aria_label(name)
                        .paint(|p| draw(p, mark, 14., look.color(tone), look.color(PAPER)));
                });
                if let Some(item) = block.cells.get(1) {
                    self.node.cell = 1;
                    ui.column()
                        .w_fill()
                        .children(|ui| self.cell(ui, item, font, INK))
                }
            }),
            Kind::List => ui.row().w_fill().gap(6).items_start().children(|ui| {
                let width = if body.text == "•" {
                    8.
                } else {
                    let widest = body.text.replace(|c: char| c.is_ascii_digit(), "0");
                    ui.font_system().measure(font, &widest).ceil()
                };
                ui.column()
                    .w(width)
                    .children(|ui| self.cell(ui, body, font, SOFT));
                if let Some(item) = block.cells.get(1) {
                    self.node.cell = 1;
                    ui.column()
                        .w_fill()
                        .children(|ui| self.cell(ui, item, font, INK))
                }
            }),
            Kind::Table { head, ref align } => {
                let face = if head { Face::Semibold } else { Face::Regular };
                let font = look.font(look.size - 1., face, true);
                ui.row().w_fill().items_start().gap(14).children(|ui| {
                    for (i, cell) in block.cells.iter().enumerate() {
                        self.node.cell = i;
                        self.align = align.get(i).copied().unwrap_or_default();
                        ui.column()
                            .w_fill()
                            .min_w(0)
                            .children(|ui| self.cell(ui, cell, font, INK))
                    }
                });
                ui.column().w_fill().pt(6).children(|ui| rule(ui, look));
            }
            Kind::Formula | Kind::Diagram => {
                let source = body.text.as_str();
                let width = ui.available_width();
                let fonts = ui.font_system().clone();
                let formula = matches!(block.kind, Kind::Formula);
                let (drawing, ink, name) = if formula {
                    let tex = source.trim_start_matches("$$\n").trim_end_matches("\n$$");
                    let ink = if block.quotes > 0 { SOFT } else { INK };
                    let ink = Some(look.color(ink));
                    (typeset::display(&fonts, tex, font), ink, "Copy formula")
                } else {
                    let drawing = typeset::diagram(&fonts, look, source, font, width);
                    (drawing, None, "Copy diagram source")
                };
                let k = (width / drawing.width.max(1.)).min(1.);
                let left = (width - drawing.width * k) / 2.;
                let code = (self.node.id, self.node.row);
                let tint = self.pick.tint(look, self.node, source);
                let (_, area) = ui.column().w_fill().children_with_response(|ui| {
                    ui.canvas(Sizing::FILL, (drawing.height * k).ceil())
                        .aria_label(source)
                        .paint(|p| {
                            if let Some(tint) = tint {
                                let (w, h) = p.size();
                                p.rounded(Rect::new(0., 0., w, h), look.radius(4.), tint)
                            }
                            drawing.paint(p, (left, 0.), k, ink)
                        });
                    if copy_button(ui, look, self.pick, code, name) {
                        ui.copy_text(source)
                    }
                });
                if area.hovered() {
                    self.pick.next_code = Some(code)
                }
                self.pick.observe_drawing(self.node, source, area.rect())
            }
            Kind::Code { first } => {
                let row = self.node.row;
                let top = first == row;
                let last = !continues(self.reply, row + 1, first);
                let radius = look.radius(8.);
                let font = look.font(13., Face::Mono, false);
                let code = (self.node.id, first);
                let (_, area) = ui
                    .column()
                    .w_fill()
                    .bg(look.color(MIST))
                    .when(top, |s| s.rounded_t(radius).pt(10))
                    .when(last, |s| s.rounded_b(radius).pb(10))
                    .pl(12)
                    .pr(36)
                    .children_with_response(|ui| {
                        self.cell(ui, body, font, INK);
                        if top && copy_button(ui, look, self.pick, code, "Copy code") {
                            ui.copy_text(self.reply.code_source(first))
                        }
                    });
                if area.hovered() {
                    self.pick.next_code = Some(code)
                }
            }
        }
    }
}
/// The button at the corner of a block that shows while the pointer is over it.
fn copy_button(ui: &mut Ui<'_>, look: &Look, pick: &Pick, code: (u64, usize), name: &str) -> bool {
    let shown = pick.hovered_code == Some(code);
    ui.row()
        .absolute()
        .right(4)
        .top(4)
        .opacity(if shown { 1. } else { 0. })
        .hover(|s| s.opacity(1.))
        .focus_within(|s| s.opacity(1.))
        .children(|ui| text_button(ui, look, "doc.on.doc", name).clicked())
}
fn continues(reply: &Reply, row: usize, first: usize) -> bool {
    reply
        .blocks
        .get(row)
        .is_some_and(|b| matches!(b.kind,Kind::Code{first:i} if first==i))
}
fn rule(ui: &mut Ui<'_>, look: &Look) {
    ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
}

/// Draws a row of a reply and returns the opened link.
pub fn render_row<'a>(
    ui: &mut Ui<'_>,
    look: &Look,
    pick: &mut Pick,
    entry: usize,
    reply: &'a Reply,
    row: usize,
    segment: Option<(f32, usize)>,
) -> Option<&'a str> {
    let block = reply.blocks.get(row)?;
    let node = Node {
        entry,
        id: reply.id,
        row,
        cell: 0,
    };
    let spaced = match block.kind {
        Kind::Heading(1 | 2) => 14.,
        Kind::Heading(_) => 10.,
        _ => 6.,
    };
    let gap = if segment.is_some_and(|(_, i)| i > 0)
        || row == 0
        || matches!(block.kind, Kind::Line(_) | Kind::Diff(_))
        || matches!(block.kind,Kind::Code{first} if first<row)
    {
        0.
    } else {
        look.spacing(spaced)
    };
    let bars = |ui: &mut Ui<'_>| {
        for _ in 0..block.quotes {
            ui.column()
                .w(2)
                .h_fill()
                .bg(look.color(LINE))
                .children(|_| {});
        }
    };
    let body = |ui: &mut Ui<'_>| {
        let mut view = Row {
            look,
            pick,
            node,
            reply,
            segment,
            align: Align::None,
            opened: None,
        };
        view.render(ui, block);
        view.opened
    };
    if block.quotes == 0 {
        return ui.column().w_fill().pt(gap).pl(block.inset).children(body);
    }
    ui.row().w_fill().gap(10).items_stretch().children(|ui| {
        bars(ui);
        ui.column()
            .w_fill()
            .min_w(0)
            .pt(gap)
            .pl(block.inset)
            .children(body)
    })
}

// Groups keep long paragraphs virtual even when a reply has no hard line breaks.
const GROUP: usize = 8;

/// Splits a reply into rows for a virtual list. A long paragraph gives one row for each group of its lines.
pub fn pieces(
    ui: &Ui<'_>,
    look: &Look,
    reply: &Reply,
    width: f32,
    mut push: impl FnMut(usize, Option<(f32, usize)>),
) {
    let font = look.font(look.size, Face::Regular, true);
    let mut long = reply.long.iter().peekable();
    for (row, block) in reply.blocks.iter().enumerate() {
        if long.next_if_eq(&&row).is_none() {
            push(row, None);
            continue;
        }
        let Some(body) = block.cells.first() else {
            continue;
        };
        let lines = body
            .layout(ui.font_system(), font, width, look.revision)
            .len();
        for part in 0..lines.div_ceil(GROUP) {
            push(row, Some((width, part)))
        }
    }
}
/// The group of lines that holds the byte `at` of a long paragraph.
pub fn piece_at(
    ui: &Ui<'_>,
    look: &Look,
    reply: &Reply,
    row: usize,
    width: f32,
    at: usize,
) -> usize {
    let font = look.font(look.size, Face::Regular, true);
    let body = reply.blocks.get(row).and_then(|b| b.cells.first());
    body.map_or(0, |body| {
        body.layout(ui.font_system(), font, width, look.revision)
            .partition_point(|r| r.end <= at)
            / GROUP
    })
}
