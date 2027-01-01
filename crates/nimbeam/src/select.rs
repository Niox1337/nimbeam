use crate::Shelf;
use crate::view::{
    inline::{Run, spans},
    markdown::{Kind, Text},
    palettes::{ACCENT, WAIT},
    theme::Look,
    widgets::{icon_button, panel},
};
use cpui::{Color, Font, FontSystem, Key, Rect, Response, Sizing, TextDirection, Ui};
use nimbeam_locale::t;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    pub entry: usize,
    pub id: u64,
    pub row: usize,
    pub cell: usize,
    /// The original row of the cell. Stacked labels sort before the value beside them.
    pub source: usize,
}
impl Node {
    fn text<'a>(self, entries: &[Text<'a>]) -> Option<&'a str> {
        let e = entries.get(self.entry)?;
        if e.id() != self.id {
            return None;
        }
        Some(
            &e.reply()
                .blocks
                .get(self.source)?
                .cells
                .get(self.cell)?
                .text,
        )
    }
    fn original(self) -> Self {
        Self {
            row: self.source,
            ..self
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub node: Node,
    pub at: usize,
}

pub struct Drawn<'a> {
    pub node: Node,
    pub text: &'a str,
    pub font: Font,
    pub range: Range<usize>,
    /// The runs of the text if they differ in their fonts.
    pub runs: &'a [Run],
}
impl Drawn<'_> {
    fn row(&self) -> &str {
        self.text.get(self.range.clone()).unwrap_or_default()
    }
    pub fn width(&self, fonts: &FontSystem) -> f32 {
        spans(self.runs, self.range.clone(), self.font)
            .map(|part| part.width(fonts, self.text))
            .sum()
    }
    fn at(&self, fonts: &FontSystem, x: f32) -> Place {
        if !self.runs.is_empty() {
            let mut left = 0.;
            let mut at = self.range.start;
            for part in spans(self.runs, self.range.clone(), self.font) {
                let piece = self.text.get(part.range.clone()).unwrap_or_default();
                let width = part.width(fonts, self.text);
                at = if part.formula.is_none() {
                    let dir = TextDirection::of(piece);
                    part.range.start + fonts.index_at(part.font, piece, dir, x - left)
                } else if x < left + width / 2. {
                    part.range.start
                } else {
                    part.range.end
                };
                left += width;
                if x < left {
                    break;
                }
            }
            return Place {
                node: self.node,
                at,
            };
        }
        let row = self.row();
        let at = self.range.start + fonts.index_at(self.font, row, TextDirection::of(row), x);
        Place {
            node: self.node,
            at,
        }
    }
    fn boxes(
        &self,
        fonts: &FontSystem,
        part: Range<usize>,
        height: f32,
        mut draw: impl FnMut(Rect),
    ) {
        let lo = part.start.max(self.range.start);
        let hi = part.end.min(self.range.end);
        if hi <= lo {
            return;
        }
        if !self.runs.is_empty() {
            let width = |to: usize| -> f32 {
                spans(self.runs, self.range.start..to, self.font)
                    .map(|part| part.width(fonts, self.text))
                    .sum()
            };
            let lo = self
                .runs
                .iter()
                .find(|r| r.marks.math && r.range.contains(&lo))
                .map_or(lo, |r| r.range.start);
            let left = width(self.text.floor_char_boundary(lo));
            let right = width(self.text.floor_char_boundary(hi));
            draw(Rect::new(left, 0., right - left, height));
            return;
        }
        let row = self.row();
        let start = row.floor_char_boundary(lo - self.range.start);
        let end = row.floor_char_boundary(hi - self.range.start);
        fonts.selection_spans(
            self.font,
            row,
            TextDirection::of(row),
            start..end,
            |left, right| draw(Rect::new(left, 0., right - left, height)),
        )
    }
}

#[derive(Default)]
pub struct Pick {
    pub from: Option<Place>,
    pub to: Option<Place>,
    pub x: f32,
    pub y: f32,
    pub clicks: u32,
    pub held: bool,
    pub moved: bool,
    pub outside: bool,
    pub copy: bool,
    pub hits: Vec<(Node, Range<usize>)>,
    /// The hit and end byte of a match continuing at the start of a section.
    continued: HashMap<usize, (usize, usize)>,
    pub current: usize,
    pub current_line: Option<Rect>,
    pub(crate) export: Option<crate::Export>,
    pub(crate) hovered_code: Option<(u64, usize)>,
    pub(crate) next_code: Option<(u64, usize)>,
    pub(crate) sources: HashSet<(u64, usize)>,
    nearest: Option<((f32, f32), Place)>,
    formula: Option<(Node, Range<usize>)>,
    /// The first and the last text drawn, with the top of one and the bottom of the other.
    ends_at: Option<[(f32, Place); 2]>,
    last: Option<(Duration, f32, f32)>,
    /// The end of the selection in the window, and the button beside it.
    tail: Option<Rect>,
    button: Option<Rect>,
    /// The pictures in the text.
    pub media: Shelf,
}
impl Pick {
    /// Whether the pointer is over the block whose first row is given.
    pub fn over(&self, block: (u64, usize)) -> bool {
        self.hovered_code == Some(block)
    }
    pub fn press(&mut self, x: f32, y: f32, clicks: u32) {
        self.from = None;
        self.to = None;
        self.x = x;
        self.y = y;
        self.clicks = clicks;
        self.moved = false;
        self.held = true;
    }
    pub fn drag(&mut self, x: f32, y: f32) {
        if !self.moved && (x - self.x).abs() + (y - self.y).abs() < 3. {
            return;
        }
        self.moved = true;
        self.x = x;
        self.y = y
    }
    pub fn release(&mut self) -> bool {
        self.held = false;
        self.outside = false;
        if self.moved || self.clicks > 1 {
            return false;
        }
        self.from = None;
        self.to = None;
        true
    }
    pub fn begin(&mut self, ui: &Ui<'_>) {
        self.current_line = None;
        self.nearest = None;
        self.formula = None;
        self.ends_at = None;
        self.next_code = None;
        self.tail = None;
        let button = self.button.take();
        if ui.input().pressed {
            let (x, y) = ui.pointer().unwrap_or_default();
            if button.is_some_and(|r| r.contains(x, y)) {
                return;
            }
            let now = ui.elapsed();
            let repeat = self.last.is_some_and(|(t, a, b)| {
                now.saturating_sub(t) <= Duration::from_millis(500)
                    && (x - a).abs() + (y - b).abs() < 4.
            });
            self.last = Some((now, x, y));
            self.press(
                x,
                y,
                if repeat {
                    self.clicks.saturating_add(1)
                } else {
                    1
                },
            )
        } else if self.held
            && let Some((x, y)) = ui.pointer()
        {
            self.drag(x, y)
        }
    }
    pub fn observe(&mut self, fonts: &FontSystem, t: &Drawn<'_>, mut r: Rect) {
        if r.h > 0.
            && self.current_line.is_none()
            && self.hits.get(self.current).is_some_and(|(node, hit)| {
                *node == t.node.original() && t.range.contains(&hit.start)
            })
        {
            self.current_line = Some(r)
        }
        if self.held && (r.y..=r.bottom()).contains(&self.y) {
            r.w = r.w.min(t.width(fonts));
            if self.clicks == 2 && r.contains(self.x, self.y) && !t.runs.is_empty() {
                let mut x = r.x;
                for part in spans(t.runs, t.range.clone(), t.font) {
                    x += part.width(fonts, t.text);
                    if x > self.x {
                        if part.formula.is_some() {
                            self.formula = Some((t.node, part.range))
                        }
                        break;
                    }
                }
            }
        }
        if !t.row().is_empty() {
            let of = |at| Place { node: t.node, at };
            let ends = (of(t.range.start), of(t.range.end));
            self.near(r, ends, |x| t.at(fonts, x));
            if let Some((_, end)) = self.ends()
                && end.node == t.node
                && (t.range.start..=t.range.end).contains(&end.at)
            {
                let mut right = 0f32;
                t.boxes(fonts, t.range.start..end.at, r.h, |part| {
                    right = right.max(part.right())
                });
                self.tail = Some(Rect::new(r.x + right, r.y, 0., r.h))
            }
        }
    }
    /// Lets the selection start or end before or after a drawing with the source `text`.
    pub fn observe_drawing(&mut self, node: Node, text: &str, r: Rect) {
        if r.h > 0. && self.hits.get(self.current).is_some_and(|(n, _)| *n == node) {
            self.current_line = Some(r)
        }
        let ends = (
            Place { node, at: 0 },
            Place {
                node,
                at: text.len(),
            },
        );
        self.near(r, ends, |x| if x < r.w / 2. { ends.0 } else { ends.1 });
        if self.ends().is_some_and(|(_, end)| end.node == node) {
            self.tail = Some(Rect::new(r.right(), r.y, 0., r.h))
        }
    }
    fn near(&mut self, r: Rect, ends: (Place, Place), place: impl FnOnce(f32) -> Place) {
        if !self.held || r.h <= 0. {
            return;
        }
        let [first, last] = self
            .ends_at
            .get_or_insert([(r.y, ends.0), (r.bottom(), ends.1)]);
        first.0 = first.0.min(r.y);
        first.1 = first.1.min(ends.0);
        last.0 = last.0.max(r.bottom());
        last.1 = last.1.max(ends.1);
        let dy = (r.y - self.y).max(self.y - r.bottom()).max(0.);
        let dx = (r.x - self.x).max(self.x - r.right()).max(0.);
        if self.nearest.is_none_or(|(d, _)| (dy, dx) < d) {
            self.nearest = Some(((dy, dx), place(self.x - r.x)))
        }
    }
    fn aim(&mut self, entries: &[Text<'_>]) {
        let (Some((_, near)), Some([first, last])) = (self.nearest, self.ends_at) else {
            return;
        };
        let here = if self.y < first.0 {
            first.1
        } else if self.y > last.0 {
            last.1
        } else {
            near
        };
        let Some(text) = here.node.text(entries) else {
            return;
        };
        if self.clicks < 2 {
            self.from.get_or_insert(here);
            self.to = Some(here)
        } else if self.from.is_none() {
            let block = &entries[here.node.entry].reply().blocks[here.node.row];
            let drawing = matches!(block.kind, Kind::Diagram(_) | Kind::Formula)
                && !self.sources.contains(&(here.node.id, here.node.row));
            let range =
                if let Some((_, range)) = self.formula.take().filter(|(n, _)| *n == here.node) {
                    range
                } else if self.clicks == 2 && !drawing {
                    text.split_word_bound_indices()
                        .find_map(|(i, word)| {
                            let end = i + word.len();
                            (here.at < end || end == text.len()).then_some(i..end)
                        })
                        .unwrap_or_default()
                } else {
                    0..text.len()
                };
            self.from = Some(Place {
                at: range.start,
                ..here
            });
            self.to = Some(Place {
                at: range.end,
                ..here
            });
        }
    }
    fn ends(&self) -> Option<(Place, Place)> {
        let (a, b) = (self.from?, self.to?);
        Some((a.min(b), a.max(b)))
    }
    fn part(&self, node: Node, text: &str) -> Option<Range<usize>> {
        let (a, b) = self.ends()?;
        if node < a.node || node > b.node {
            return None;
        }
        let lo = if node == a.node {
            text.floor_char_boundary(a.at)
        } else {
            0
        };
        let hi = if node == b.node {
            text.floor_char_boundary(b.at)
        } else {
            text.len()
        };
        (lo < hi).then_some(lo..hi)
    }
    pub fn joined(&self, entries: &[Text<'_>]) -> Option<String> {
        let (a, b) = self.ends()?;
        a.node.text(entries)?;
        b.node.text(entries)?;
        let mut out = String::new();
        let mut above: Option<Node> = None;
        for (node, text) in drawn(entries, a.node.entry, true) {
            if node > b.node {
                break;
            }
            if let Some(part) = self.part(node, text) {
                if let Some(prev) = above
                    && !entries[node.entry].continuation()
                {
                    out.push(if prev.entry == node.entry && prev.row == node.row {
                        ' '
                    } else {
                        '\n'
                    });
                }
                let block = &entries[node.entry].reply().blocks[node.row];
                if (node.cell == 0 || above.is_none())
                    && part.start == 0
                    && matches!(block.kind, Kind::List | Kind::Task(_))
                {
                    out.push_str(
                        &"  ".repeat((block.inset / crate::view::markdown::STEP) as usize),
                    );
                }
                let fenced = matches!(block.kind, Kind::Diagram(_)) && part == (0..text.len());
                if fenced {
                    out.push_str("```mermaid\n")
                }
                out.push_str(&text[part]);
                if fenced {
                    if !out.ends_with('\n') {
                        out.push('\n')
                    }
                    out.push_str("```")
                }
                above = Some(node);
            }
        }
        (!out.is_empty()).then_some(out)
    }
    /// The colour over a drawing that is selected or has a hit.
    pub fn tint(&self, look: &Look, node: Node, text: &str) -> Option<Color> {
        if self.part(node, text).is_some() {
            let c = look.color(ACCENT);
            return Some(c.alpha(c.a * 0.22));
        }
        let first = self.hits.partition_point(|(n, _)| *n < node);
        let last = self.hits.partition_point(|(n, _)| *n <= node);
        (first < last).then(|| {
            let current = (first..last).contains(&self.current);
            look.color(WAIT).alpha(if current { 0.56 } else { 0.24 })
        })
    }
    pub fn marks(&self, ui: &mut Ui<'_>, look: &Look, t: &Drawn<'_>, height: f32) {
        let selected = self.part(t.node, t.text);
        if selected.is_none() && self.hits.is_empty() {
            return;
        }
        let original = t.node.original();
        let start = self.hits.partition_point(|(node, part)| {
            *node < original || *node == original && part.end <= t.range.start
        });
        let continued = self
            .continued
            .get(&original.entry)
            .map(|&(i, end)| (i, 0..end));
        let hits = self.hits[start..]
            .iter()
            .take_while(|(node, part)| *node == original && part.start < t.range.end)
            .enumerate()
            .map(|(i, (_, part))| (start + i, part.clone()));
        let mut boxes = Vec::new();
        for (i, part) in continued.into_iter().chain(hits) {
            let c = look
                .color(WAIT)
                .alpha(if i == self.current { 0.56 } else { 0.24 });
            t.boxes(ui.font_system(), part, height, |r| boxes.push((r, c)));
        }
        if let Some(part) = selected {
            let c = look.color(ACCENT);
            t.boxes(ui.font_system(), part, height, |r| {
                boxes.push((r, c.alpha(c.a * 0.22)))
            });
        }
        if !boxes.is_empty() {
            ui.row().absolute().inset(0).children(|ui| {
                ui.canvas(Sizing::FILL, Sizing::FILL)
                    .pointer_events_none()
                    .paint(|p| {
                        for (r, c) in boxes {
                            p.rect(r, c)
                        }
                    });
            });
        }
    }
    /// Draws a button at the end of the selection and returns the text once it is clicked.
    pub fn quoted(
        &mut self,
        ui: &mut Ui<'_>,
        look: &Look,
        entries: &[Text<'_>],
        area: &Response,
    ) -> Option<String> {
        let tail = self.tail.filter(|_| !self.held)?;
        let view = ui.scroll_viewport(area).unwrap_or_else(|| area.rect());
        if !view.contains(view.x, tail.y + tail.h / 2.) {
            return None;
        }
        let text = self.joined(entries)?;
        let (w, h) = (36., 34.);
        let left = (tail.x + 4.).min(view.right() - w);
        let below = tail.bottom() + 4.;
        let top = if below + h > view.bottom() {
            tail.y - h - 4.
        } else {
            below
        };
        self.button = Some(Rect::new(left, top, w, h));
        let button = ui.overlay(cpui::Place::At(left, top)).children(|ui| {
            panel(ui, look, 1.).children(|ui| icon_button(ui, look, "quote", t!("Quote in prompt")))
        });
        button.clicked().then(|| {
            self.from = None;
            self.to = None;
            self.button = None;
            text
        })
    }
    pub fn finish(&mut self, ui: &mut Ui<'_>, entries: &[Text<'_>], area: &Response) {
        if self.hovered_code != self.next_code {
            self.hovered_code = self.next_code;
            ui.request_repaint()
        }
        if self.from.is_some_and(|p| p.node.text(entries).is_none())
            || self.to.is_some_and(|p| p.node.text(entries).is_none())
        {
            self.from = None;
            self.to = None;
        }
        if self.held {
            let view = ui.scroll_viewport(area).unwrap_or_else(|| area.rect());
            let margin = if self.clicks == 1 { 8. } else { 0. };
            // The vertical scrollbar occupies a 14 point gutter at its widest.
            let on_bar = self.x >= view.right() - 14.
                && ui.scroll_metrics(area).is_some_and(|m| m.max_offset() > 0.);
            if ui.input().pressed
                && (!view.contains(self.x, self.y)
                    || on_bar
                    || self
                        .nearest
                        .is_none_or(|((dy, dx), _)| dy > margin || self.clicks > 1 && dx > 0.))
            {
                self.held = false;
                self.last = None;
                return;
            }
            let old = (self.from, self.to);
            self.aim(entries);
            if ui.input().released || ui.input().cancel {
                self.release();
            }
            let step = (self.y - view.bottom()).max(0.) - (view.y - self.y).max(0.);
            self.outside = self.held && self.moved && step != 0.;
            if self.outside {
                ui.set_scroll_offset(
                    area,
                    (ui.scroll_offset(area) + step.clamp(-24., 24.)).max(0.),
                );
            }
            if old != (self.from, self.to) || self.outside {
                ui.request_repaint()
            }
        }
        if (std::mem::take(&mut self.copy) || ui.key_pressed(Key::Copy))
            && let Some(s) = self.joined(entries)
        {
            ui.copy_text(s);
        }
    }
}
/// The texts of the entries from `first` on.
fn drawn<'a>(
    entries: &[Text<'a>],
    first: usize,
    selection: bool,
) -> impl Iterator<Item = (Node, &'a str)> {
    entries
        .iter()
        .enumerate()
        .skip(first)
        .filter(move |(_, e)| !selection || e.id() & crate::view::feed::HEADING == 0)
        .flat_map(move |(entry, e)| {
            let e = e.reply();
            e.blocks.iter().enumerate().flat_map(move |(row, b)| {
                let header = match b.kind {
                    Kind::Table { first, .. }
                        if selection
                            && matches!(&e.blocks[first].kind,
                                Kind::Table {head: true, table: Some(table), ..}
                                    if table.stacked()
                            ) =>
                    {
                        Some(first)
                    }
                    _ => None,
                };
                b.cells
                    .iter()
                    .enumerate()
                    .filter(move |(cell, _)| header != Some(row) || *cell == 0)
                    .flat_map(move |(cell, t)| {
                        let node = Node {
                            entry,
                            id: e.id,
                            row,
                            cell,
                            source: row,
                        };
                        let label = header.filter(|_| cell > 0).map(|first| {
                            (
                                Node {
                                    source: first,
                                    ..node
                                },
                                e.blocks[first].cells[cell].text.as_str(),
                            )
                        });
                        label.into_iter().chain([(node, t.text.as_str())])
                    })
            })
        })
}
impl Pick {
    /// Search across plain sections while keeping a single hit for navigation.
    pub fn find(&mut self, entries: &[Text<'_>], query: &str) {
        self.hits = Vec::new();
        self.continued = HashMap::new();
        if query.is_empty() {
            return;
        }
        let needle = query.to_ascii_lowercase();
        let mut cells = drawn(entries, 0, false).peekable();
        let mut body = String::new();
        let mut parts = Vec::new();
        while let Some((node, text)) = cells.next() {
            body.clear();
            body.push_str(text);
            parts.clear();
            parts.push((node, 0));
            while let Some((next, text)) = cells.next_if(|(n, _)| entries[n.entry].continuation()) {
                parts.push((next, body.len()));
                body.push_str(text);
            }
            body.make_ascii_lowercase();
            let mut part = 0;
            for (at, _) in body.match_indices(&needle) {
                while part + 1 < parts.len() && parts[part + 1].1 <= at {
                    part += 1
                }
                let (node, from) = parts[part];
                let end = at + needle.len();
                self.hits.push((node, at - from..end - from));
                for &(next, start) in &parts[part + 1..] {
                    if start >= end {
                        break;
                    }
                    self.continued
                        .insert(next.entry, (self.hits.len() - 1, end - start));
                }
            }
        }
    }
}

#[test]
fn characters_are_found_in_wrapped_lines_without_core_text() {
    let text = "alpha beta gamma\n\n你好";
    let rows = crate::view::inline::flow(text, 0, 57., |r| r.len() as f32 * 5.);
    assert_eq!(rows, [0..11, 11..16, 17..17, 18..24]);
    let fonts = FontSystem::new(&cpui::FontSet::default()).expect("fonts");
    let font = Font::new(cpui::FontKind::Mono, 10.);
    let line = |i: usize| {
        let range = &rows[i];
        let end = range.start + text[range.clone()].trim_end().len();
        Drawn {
            node: Node {
                entry: 0,
                id: 0,
                row: i,
                cell: 0,
                source: i,
            },
            font,
            text,
            range: range.start..end,
            runs: &[],
        }
    };
    let w = |s| fonts.measure(font, s);
    assert_eq!(line(0).at(&fonts, 0.).at, 0);
    assert_eq!(line(0).at(&fonts, w("alp") - 1.).at, 3);
    assert_eq!(line(0).at(&fonts, 500.).at, 10);
    assert_eq!(line(1).at(&fonts, w("ga") + 1.).at, 13);
    assert_eq!(line(3).at(&fonts, w("你") + 1.).at, 21);
    assert_eq!(line(3).at(&fonts, 500.).at, text.len());
    let boxes = |part: Range<usize>| {
        let mut boxes = Vec::new();
        for i in 0..rows.len() {
            line(i).boxes(&fonts, part.clone(), 12., |mut r| {
                r.y = i as f32 * 12.;
                boxes.push(r)
            });
        }
        boxes
    };
    let rects = boxes(6..13);
    assert_eq!(rects.len(), 2);
    assert!((rects[0].x - w("alpha ")).abs() < 0.1);
    assert!((rects[0].w - w("beta")).abs() < 0.1);
    assert_eq!(rects[1], Rect::new(0., 12., w("ga"), 12.));
    assert_eq!(boxes(18..21), [Rect::new(0., 36., w("你"), 12.)]);
}
