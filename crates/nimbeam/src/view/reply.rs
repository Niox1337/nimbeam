use super::{
    icons::draw,
    inline::{Inline, Marks, spans},
    markdown::{Block, Kind, Marker, Reply, Table, Text, spreadsheet},
    media::draw_media,
    palettes::*,
    theme::{Face, Look, caption},
    typeset::{self, Drawing},
    widgets::corner,
};
use crate::Export;
use crate::select::{Drawn, Node, Pick};
use cpui::{CursorIcon, Font, FontSystem, Rect, Sizing, Ui};
use nimbeam_locale::t;
use plinth_markdown::{Alert, Align};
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
                        rich.link(piece, &*run.link).underline()
                    };
                    let mut span = span.text_color(look.foreground(run.style));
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
                            span.mono().bg(look.color(HOVER));
                        }
                    }
                }
            }
        })
        .w_fill()
        .text_size(t.font.size)
        .line_height(height)
        .text_color(look.foreground(tone))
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
        // The line is already cut to its room, so a slightly wider drawing must not wrap it again.
        let width = ui.available_width() + height;
        let place = ui.row().absolute().left(0).top(0).w(width).h(height);
        return place.children(|ui| line_text(ui, look, body, t, tone, height));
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
                .w(width + height)
                .h(height)
                .children(|ui| line_text(ui, look, body, &text, tone, height));
            opened = link.or(opened);
            hovered |= over;
            x += width
        }
        if !range.is_empty() {
            let run = body.runs.iter().find(|r| r.range.start == range.start);
            let ink = look.foreground(run.map_or(tone, |r| r.style));
            let k = ((ui.available_width() - x).max(1.) / drawing.width.max(1.)).min(1.);
            ui.row().absolute().left(x - 2.).top(0).children(|ui| {
                let baseline = formulas.above + formulas.baseline;
                ui.canvas(
                    drawing.width * k + 4.,
                    formulas.above + height + formulas.below,
                )
                .aria_label(&body.text[range.clone()])
                .paint(|p| drawing.paint(p, (2., baseline), k, Some(ink)));
            });
            x += drawing.width * k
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
    fn table(&mut self, ui: &mut Ui<'_>, first: usize, head: bool) {
        let Kind::Table {
            table: Some(table), ..
        } = &self.reply.blocks[first].kind
        else {
            return;
        };
        let rows = &self.reply.blocks[first..first + table.count];
        let top = self.node.row == first;
        let look = self.look;
        let id = (self.node.id, first);
        let plotted = table.plotted.get();
        if plotted && !top && table.chart.as_ref().is_some_and(|chart| chart.lines()) {
            return;
        }
        let width = ui.available_width();
        let (_, area) = ui.column().w_fill().min_w(0).children_with_response(|ui| {
            if let Some(chart) = table.chart.as_ref().filter(|_| plotted) {
                chart.draw(ui, look, rows, self.node.row - first);
            } else {
                let layout = table.columns(ui.font_system(), look, width, rows);
                let gap = table.gap(look, width);
                let y = look.spacing(if top { 8. } else { 6. });
                let row_index = self.node.row - first;
                let row = &rows[row_index];
                let stacked = layout.is_empty();
                ui.column()
                    .w_fill()
                    .py(y)
                    .when(head && !stacked, |s| {
                        s.bg(look.color(MIST)).rounded_t(look.radius(6.))
                    })
                    .px(look.spacing(8.))
                    .children(|ui| {
                        if stacked {
                            let labelled = matches!(rows[0].kind, Kind::Table { head: true, .. });
                            for (i, cell) in row.cells.iter().enumerate() {
                                if head && i > 0 {
                                    break;
                                }
                                self.node.cell = i;
                                self.align = table.align[i];
                                ui.row()
                                    .w_fill()
                                    .gap(gap)
                                    .items_start()
                                    .py(2)
                                    .children(|ui| {
                                        if !head && labelled && i > 0 {
                                            let title = &rows[0].cells[i];
                                            ui.column().w((width * 0.35).floor()).children(|ui| {
                                                self.node.source = first;
                                                self.align = Align::Left;
                                                self.cell(
                                                    ui,
                                                    title,
                                                    table.font(look, i, true),
                                                    SOFT,
                                                );
                                                self.node.source = first + row_index;
                                                self.align = table.align[i];
                                            });
                                        }
                                        ui.column().w_fill().min_w(0).children(|ui| {
                                            self.cell(
                                                ui,
                                                cell,
                                                table.font(look, i, head || (labelled && i == 0)),
                                                INK,
                                            )
                                        });
                                    });
                            }
                        } else {
                            ui.row().w_fill().items_start().gap(gap).children(|ui| {
                                for (i, cell) in row.cells.iter().enumerate() {
                                    self.node.cell = i;
                                    self.align = table.align[i];
                                    let share = Sizing::Percent(layout[i]);
                                    ui.column().w(share).min_w(0).children(|ui| {
                                        self.cell(ui, cell, table.font(look, i, head), INK)
                                    });
                                }
                            })
                        }
                    });
                rule(ui, look);
            }
            if top {
                let toggle = if plotted {
                    ("tablecells", t!("Show table"))
                } else {
                    ("chart.bar", t!("Show chart"))
                };
                let buttons = [
                    ("doc.on.doc", t!("Copy table")),
                    ("square.and.arrow.down", t!("Save CSV")),
                    toggle,
                ];
                let count = if table.chart.is_some() { 3 } else { 2 };
                let shown = self.pick.over(id);
                let cover = if shown && !plotted { 1. } else { 0. };
                ui.row()
                    .absolute()
                    .right(0)
                    .top(0)
                    .size(8. + 28. * count as f32, 32)
                    .rounded(look.radius(6.))
                    .bg(look.color(MIST).alpha(cover))
                    .children(|_| {});
                match corner(ui, look, shown, &buttons[..count]) {
                    Some(0) => ui.copy_text(spreadsheet(rows, '\t')),
                    Some(1) => {
                        self.pick.export = Some(Export {
                            name: "table.csv".into(),
                            bytes: spreadsheet(rows, ',').into_bytes(),
                        })
                    }
                    Some(2) => {
                        table.plotted.set(!plotted);
                        ui.request_repaint();
                    }
                    _ => {}
                }
            }
        });
        if area.hovered() && (top || plotted) {
            self.pick.next_code = Some(id)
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
            Kind::Paragraph => {
                if let Marker::Alert(alert) = block.marker {
                    let icon = match alert {
                        Alert::Note => "info.circle",
                        Alert::Tip => "checkmark.circle.fill",
                        Alert::Important => "star",
                        Alert::Warning | Alert::Caution => "exclamationmark.circle.fill",
                    };
                    let tone = body.runs[0].style;
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(look.spacing(5.))
                        .children(|ui| {
                            super::icons::symbol(ui, look, icon, 14., tone);
                            ui.column()
                                .w_fill()
                                .children(|ui| self.cell(ui, body, font, tone))
                        });
                } else {
                    self.cell(ui, body, font, INK)
                }
            }
            Kind::Line(tone) => self.cell(ui, body, font, tone),
            Kind::Diff(side) => {
                let font = look.font(look.size - 1., Face::Mono, false);
                let (row, radius) = (self.node.row, look.radius(8.));
                let diff = |k: Option<usize>| {
                    let block = k.and_then(|k| self.reply.blocks.get(k));
                    block.is_some_and(|b| matches!(b.kind, Kind::Diff(_)))
                };
                ui.column()
                    .w_fill()
                    .px(12)
                    .when(!diff(row.checked_sub(1)), |s| s.rounded_t(radius).pt(8))
                    .when(!diff(Some(row + 1)), |s| s.rounded_b(radius).pb(8))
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
            Kind::Task(done) => ui
                .row()
                .w_fill()
                .gap(look.spacing(6.))
                .items_start()
                .children(|ui| {
                    let height = look.line_height(ui.font_system(), font);
                    let (mark, tone, name) = if done {
                        ("checkmark.square.fill", ACCENT, t!("Done"))
                    } else {
                        ("square", FAINT, t!("Open" @ "state"))
                    };
                    ui.row()
                        .size(font.size.ceil(), height)
                        .center()
                        .children(|ui| {
                            ui.canvas(14, 14).aria_label(name).paint(|p| {
                                draw(p, mark, 14., look.foreground(tone), look.color(PAPER))
                            });
                        });
                    if let Some(item) = block.cells.get(1) {
                        self.node.cell = 1;
                        ui.column()
                            .w_fill()
                            .children(|ui| self.cell(ui, item, font, INK))
                    }
                }),
            Kind::List => ui
                .row()
                .w_fill()
                .gap(look.spacing(6.))
                .items_start()
                .children(|ui| {
                    let note = matches!(block.marker, Marker::Footnote);
                    let font = if note {
                        look.font(look.size - 1., Face::Regular, true)
                    } else {
                        font
                    };
                    let width = match block.marker {
                        Marker::Ordered(n) => {
                            ui.font_system()
                                .measure(font, &format!("{}.", "0".repeat(n as usize)))
                                .ceil()
                                + 2.
                        }
                        Marker::Footnote => ui.font_system().measure(font, &body.text).ceil() + 2.,
                        _ => font.size,
                    }
                    .max(font.size);
                    self.align = if body.text == "•" {
                        Align::Center
                    } else {
                        Align::Right
                    };
                    ui.column()
                        .w(width)
                        .children(|ui| self.cell(ui, body, font, SOFT));
                    self.align = Align::None;
                    if let Some(item) = block.cells.get(1) {
                        self.node.cell = 1;
                        ui.column()
                            .w_fill()
                            .min_w(0)
                            .children(|ui| self.cell(ui, item, font, INK))
                    }
                }),
            Kind::Table { head, first, .. } => self.table(ui, first, head),
            Kind::Formula | Kind::Diagram(_) => {
                let source = body.text.as_str();
                let width = ui.available_width();
                let fonts = ui.font_system().clone();
                let formula = matches!(block.kind, Kind::Formula);
                let chart = match &block.kind {
                    Kind::Diagram(view) => view.chart.as_ref(),
                    _ => None,
                };
                let (drawing, ink, name) = if formula {
                    let tex = source.trim_start_matches("$$\n").trim_end_matches("\n$$");
                    let ink = if block.quotes > 0 { SOFT } else { INK };
                    let ink = Some(look.color(ink));
                    (
                        Some(typeset::display(&fonts, tex, font)),
                        ink,
                        t!("Copy formula"),
                    )
                } else {
                    let drawing = chart
                        .is_none()
                        .then(|| typeset::diagram(&fonts, look, source, font, width));
                    (drawing, None, t!("Copy diagram source"))
                };
                let code = (self.node.id, self.node.row);
                let plain = self.pick.sources.contains(&code);
                let tint = self.pick.tint(look, self.node, source);
                let (_, area) = ui.column().w_fill().children_with_response(|ui| {
                    if plain {
                        let font = look.font(13., Face::Mono, false);
                        ui.column()
                            .w_fill()
                            .bg(look.color(MIST))
                            .rounded(look.radius(8.))
                            .py(look.spacing(10.))
                            .pl(look.spacing(12.))
                            .pr(100)
                            .children(|ui| self.cell(ui, body, font, INK));
                    } else if let Some(chart) = chart {
                        ui.column()
                            .w_fill()
                            .when_some(tint, |c, tint| c.bg(tint))
                            .children(|ui| chart.draw(ui, look))
                    } else if let Some(drawing) = &drawing {
                        let k = (width / drawing.width.max(1.)).min(1.);
                        let left = (width - drawing.width * k) / 2.;
                        ui.canvas(Sizing::FILL, (drawing.height * k).ceil().max(32.))
                            .aria_label(source)
                            .paint(|p| {
                                if let Some(tint) = tint {
                                    let (w, h) = p.size();
                                    p.rounded(Rect::new(0., 0., w, h), look.radius(4.), tint)
                                }
                                drawing.paint(p, (left, 0.), k, ink)
                            });
                    }
                    let toggle = match (plain, formula) {
                        (false, _) => ("curlybraces", t!("Show source")),
                        (_, true) => ("eye", t!("Show formula")),
                        _ => ("eye", t!("Show diagram")),
                    };
                    let buttons = [
                        ("doc.on.doc", name),
                        toggle,
                        ("square.and.arrow.down", t!("Save diagram as PNG")),
                    ];
                    match corner(
                        ui,
                        look,
                        self.pick.over(code),
                        &buttons[..if formula || chart.is_some() { 2 } else { 3 }],
                    ) {
                        Some(0) => ui.copy_text(source),
                        Some(1) => {
                            if !self.pick.sources.remove(&code) {
                                self.pick.sources.insert(code);
                            }
                            ui.request_repaint();
                        }
                        Some(2) => {
                            if let Some(bytes) = drawing.and_then(|d| d.png(look)) {
                                self.pick.export = Some(Export {
                                    name: "diagram.png".into(),
                                    bytes,
                                });
                            }
                        }
                        _ => {}
                    }
                });
                if area.hovered() {
                    self.pick.next_code = Some(code)
                }
                if !plain {
                    if chart.is_some()
                        && ui.input().pressed
                        && self.pick.clicks == 1
                        && area.rect().contains(self.pick.x, self.pick.y)
                    {
                        self.pick.held = false
                    }
                    self.pick.observe_drawing(self.node, source, area.rect())
                }
            }
            Kind::Media(kind, ref link) => {
                let name = body.text.as_str();
                let tint = self.pick.tint(look, self.node, name);
                let at = (self.node.id, self.node.row);
                let shelf = &mut self.pick.media;
                let width = ui.available_width();
                let (opened, area) = ui.row().w_fill().children_with_response(|ui| {
                    let opened = draw_media(ui, look, shelf, at, kind, (link, name), width);
                    if let Some(tint) = tint {
                        ui.row().absolute().inset(0).children(|ui| {
                            ui.canvas(Sizing::FILL, Sizing::FILL)
                                .pointer_events_none()
                                .paint(|p| {
                                    let (w, h) = p.size();
                                    let area = Rect::new(0., 0., w, h);
                                    p.rounded(area, look.radius(8.), tint)
                                });
                        })
                    }
                    opened
                });
                if opened {
                    self.opened = Some(link)
                }
                self.pick.observe_drawing(self.node, name, area.rect())
            }
            Kind::Code { first } => {
                let row = self.node.row;
                let top = first == row;
                let last = !continues(self.reply, row + 1, first);
                let radius = look.radius(8.);
                let font = look.font(13., Face::Mono, false);
                let code = (self.node.id, first);
                let language = self
                    .reply
                    .languages
                    .binary_search_by_key(&first, |&(i, _)| i)
                    .map_or("", |i| self.reply.languages[i].1.as_ref());
                let label = look.font(11., Face::Medium, false);
                let tag = if top && !language.is_empty() {
                    ui.font_system()
                        .measure(label, language)
                        .ceil()
                        .min(look.spacing(80.))
                        + look.spacing(24.)
                } else {
                    0.
                };
                let (_, area) = ui
                    .column()
                    .w_fill()
                    .bg(look.color(MIST))
                    .when(top, |s| s.rounded_t(radius).pt(look.spacing(10.)))
                    .when(last, |s| s.rounded_b(radius).pb(look.spacing(10.)))
                    .pl(look.spacing(12.))
                    .pr(if top { tag.max(64.) } else { look.spacing(12.) })
                    .children_with_response(|ui| {
                        self.cell(ui, body, font, INK);
                        if top {
                            if tag > 0. {
                                ui.row()
                                    .absolute()
                                    .right(look.spacing(12.))
                                    .top(4)
                                    .h(26)
                                    .max_w(look.spacing(80.))
                                    .opacity(if self.pick.over(code) { 0. } else { 1. })
                                    .items_center()
                                    .children(|ui| {
                                        caption(ui, look, language, 11., Face::Medium, SOFT);
                                    });
                            }
                            match corner(
                                ui,
                                look,
                                self.pick.over(code),
                                &[
                                    ("doc.on.doc", t!("Copy code")),
                                    ("square.and.arrow.down", t!("Save code")),
                                ],
                            ) {
                                Some(0) => ui.copy_text(self.reply.code_source(first)),
                                Some(1) => {
                                    self.pick.export = Some(Export {
                                        name: snippet(language),
                                        bytes: self.reply.code_source(first).into_bytes(),
                                    })
                                }
                                _ => {}
                            }
                        }
                    });
                if area.hovered() {
                    self.pick.next_code = Some(code)
                }
            }
        }
    }
}
impl Table {
    fn gap(&self, look: &Look, width: f32) -> f32 {
        if width / (self.align.len() as f32) < look.size * 6. {
            look.spacing(7.)
        } else {
            look.spacing(14.)
        }
    }

    fn font(&self, look: &Look, i: usize, head: bool) -> Font {
        if head {
            look.font(look.size - 1., Face::Semibold, true)
        } else if self.numeric[i] {
            look.font(13., Face::Mono, false)
        } else {
            look.font(look.size - 1., Face::Regular, true)
        }
    }

    /// The share of the row that each column takes, or nothing when they do not fit side by side.
    fn columns(
        &self,
        fonts: &FontSystem,
        look: &Look,
        width: f32,
        rows: &[Block],
    ) -> std::cell::Ref<'_, [f32]> {
        let key = (width, look.size, look.revision);
        let mut cache = self.widths.borrow_mut();
        if cache.as_ref().is_none_or(|(at, _)| *at != key) {
            let n = self.align.len();
            let available = width - look.spacing(8.) * 2. - (n - 1) as f32 * self.gap(look, width);
            let mut ideal = vec![0f32; n];
            for row in rows.iter().take(64) {
                let head = matches!(row.kind, Kind::Table { head: true, .. });
                for (i, cell) in row.cells.iter().enumerate() {
                    let font = self.font(look, i, head);
                    let w: f32 = spans(cell.styled(), 0..cell.text.len(), font)
                        .map(|part| part.width(fonts, &cell.text))
                        .sum();
                    ideal[i] = ideal[i].max((w.ceil() + 3.).min(width));
                }
            }
            let mut widths: Vec<_> = ideal
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    let max = if self.numeric[i] {
                        9.
                    } else if self.gap(look, width) < 10. {
                        4.25
                    } else {
                        6.
                    };
                    w.min(look.size * max).max(look.size * 2.)
                })
                .collect();
            let mut extra = available - widths.iter().sum::<f32>();
            if extra < 0. {
                widths.clear()
            } else {
                let stretch: f32 = ideal
                    .iter()
                    .zip(&widths)
                    .map(|(w, m)| (w - m).max(0.))
                    .sum();
                let scale = (extra / stretch.max(1.)).min(1.);
                extra = (extra - stretch).max(0.);
                for (w, target) in widths.iter_mut().zip(ideal) {
                    *w = (*w + (target - *w).max(0.) * scale + extra / n as f32).floor();
                }
            }
            let inner = (width - look.spacing(8.) * 2.).max(1.);
            widths.iter_mut().for_each(|w| *w /= inner);
            *cache = Some((key, widths))
        }
        drop(cache);
        std::cell::Ref::map(self.widths.borrow(), |layout| {
            layout.as_ref().unwrap().1.as_slice()
        })
    }
}

fn snippet(language: &str) -> String {
    let extension = match language {
        "rust" => "rs",
        "python" => "py",
        "javascript" => "js",
        "typescript" => "ts",
        "bash" | "shell" => "sh",
        "ruby" => "rb",
        "kotlin" => "kt",
        "csharp" | "c#" => "cs",
        "c++" => "cpp",
        "markdown" => "md",
        "yaml" => "yaml",
        "mermaid" => "mmd",
        "dockerfile" | "docker" => return "Dockerfile".into(),
        "makefile" | "make" => return "Makefile".into(),
        name if !name.is_empty()
            && name.len() <= 10
            && name.bytes().all(|c| c.is_ascii_alphanumeric())
            && (matches!(name, "csv" | "tsv" | "txt")
                || limn::lang::all().lookup(name).is_some()) =>
        {
            name
        }
        _ => "txt",
    };
    format!("snippet.{extension}")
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

/// The room between two blocks. Rows of one list, table, code block or change stay together.
fn distance(before: &Kind, kind: &Kind, row: usize) -> f32 {
    use Kind::*;
    match (before, kind) {
        (_, Code { first }) if *first < row => 0.,
        (Line(_), Line(_)) | (Diff(_), Diff(_)) => 0.,
        (List | Task(_), List | Task(_)) => 4.,
        (_, Table { first, .. }) if *first < row => 0.,
        (_, Rule) => 14.,
        (_, Line(_) | Diff(_)) | (Heading(_), _) => 6.,
        (_, Heading(1 | 2)) => 20.,
        (_, Heading(_)) => 16.,
        _ => 10.,
    }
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
        source: row,
    };
    let inset = (block.inset / 16. * (look.size + look.spacing(6.)))
        .round()
        .min((ui.available_width() - look.spacing(140.)).max(0.));
    let before = row.checked_sub(1).and_then(|k| reply.blocks.get(k));
    let gap = match before {
        Some(before) if segment.is_none_or(|(_, i)| i == 0) => {
            if matches!(before.marker, Marker::Alert(_)) && block.quotes == before.quotes {
                look.spacing(3.)
            } else if block.quotes > 0 && before.quotes < block.quotes && before.quotes > 0 {
                look.spacing(4.)
            } else {
                look.spacing(distance(&before.kind, &block.kind, row))
            }
        }
        _ => 0.,
    };
    // A quote starts below the gap, so that its line does not touch the block above.
    let starts =
        matches!(block.marker, Marker::Alert(_)) || before.is_none_or(|b| b.quotes < block.quotes);
    let (above, gap) = if starts { (gap, 0.) } else { (0., gap) };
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
        return ui
            .column()
            .w_fill()
            .pt(above + gap)
            .pl(inset)
            .children(body);
    }
    let quote = ui
        .row()
        .w_fill()
        .mt(above)
        .gap(look.spacing(10.))
        .items_stretch();
    quote.children(|ui| {
        bars(ui);
        ui.column()
            .w_fill()
            .min_w(0)
            .pt(gap)
            .pl(inset)
            .children(body)
    })
}

// Groups keep long paragraphs virtual even when a reply has no hard line breaks.
pub const GROUP: usize = 8;

/// Splits a reply into rows for a virtual list. A long paragraph gives one row for each group of its lines.
pub fn pieces(
    ui: &Ui<'_>,
    look: &Look,
    text: Text<'_>,
    width: f32,
    mut push: impl FnMut(usize, Option<(f32, usize)>),
) {
    let font = look.font(look.size, Face::Regular, true);
    let at = (width, font.size, look.revision);
    let mut long = text.long(at, |body| {
        body.layout(ui.font_system(), font, width, look.revision)
            .len()
    });
    let mut next = long.next();
    for row in 0..text.count() {
        let Some((_, lines)) = next.filter(|(at, _)| *at == row) else {
            push(row, None);
            continue;
        };
        next = long.next();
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
