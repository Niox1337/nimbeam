use crate::view::{
    inline::{Run, spans},
    markdown::Reply,
    palettes::{ACCENT, WAIT},
    theme::Look,
};
use cpui::{Color, Font, FontSystem, Key, Rect, Response, Sizing, TextDirection, Ui};
use std::{ops::Range, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    pub entry: usize,
    pub id: u64,
    pub row: usize,
    pub cell: usize,
}
impl Node {
    fn text<'a>(self, entries: &[&'a Reply]) -> Option<&'a str> {
        let e = entries.get(self.entry)?;
        if e.id != self.id {
            return None;
        }
        Some(&e.blocks.get(self.row)?.cells.get(self.cell)?.text)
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
    pub current: usize,
    pub reveal: bool,
    pub(crate) hovered_code: Option<(u64, usize)>,
    pub(crate) next_code: Option<(u64, usize)>,
    nearest: Option<((f32, f32), Place)>,
    last: Option<(Duration, f32, f32)>,
}
impl Pick {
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
        self.nearest = None;
        self.next_code = None;
        if ui.input().pressed {
            let (x, y) = ui.pointer().unwrap_or_default();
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
    pub fn observe(&mut self, fonts: &FontSystem, t: &Drawn<'_>, r: Rect) {
        if !t.row().is_empty() {
            self.near(r, |x| t.at(fonts, x))
        }
    }
    /// Lets the selection start or end before or after a drawing with the source `text`.
    pub fn observe_drawing(&mut self, node: Node, text: &str, r: Rect) {
        self.near(r, |x| Place {
            node,
            at: if x < r.w / 2. { 0 } else { text.len() },
        })
    }
    fn near(&mut self, r: Rect, place: impl FnOnce(f32) -> Place) {
        if !self.held || r.h <= 0. {
            return;
        }
        let dy = (r.y - self.y).max(self.y - r.bottom()).max(0.);
        let dx = (r.x - self.x).max(self.x - r.right()).max(0.);
        if self.nearest.is_none_or(|(d, _)| (dy, dx) < d) {
            self.nearest = Some(((dy, dx), place(self.x - r.x)))
        }
    }
    fn aim(&mut self, entries: &[&Reply]) {
        let Some((_, here)) = self.nearest else {
            return;
        };
        let Some(text) = here.node.text(entries) else {
            return;
        };
        if self.clicks < 2 {
            self.from.get_or_insert(here);
            self.to = Some(here)
        } else if self.from.is_none() {
            let range = if self.clicks == 2 {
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
    pub fn joined(&self, entries: &[&Reply]) -> Option<String> {
        let (a, b) = self.ends()?;
        a.node.text(entries)?;
        b.node.text(entries)?;
        let mut out = String::new();
        let mut above: Option<Node> = None;
        for (node, text) in drawn(entries) {
            if node > b.node {
                break;
            }
            if let Some(part) = self.part(node, text) {
                if let Some(prev) = above {
                    out.push(if prev.entry == node.entry && prev.row == node.row {
                        ' '
                    } else {
                        '\n'
                    });
                }
                out.push_str(&text[part]);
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
        let start = self.hits.partition_point(|(node, part)| {
            *node < t.node || *node == t.node && part.end <= t.range.start
        });
        let hits = self.hits[start..]
            .iter()
            .take_while(|(node, part)| *node == t.node && part.start < t.range.end);
        if selected.is_none() && self.hits.get(start).is_none_or(|(n, _)| *n != t.node) {
            return;
        }
        let mut boxes = Vec::new();
        for (i, (_, part)) in hits.enumerate() {
            let c = look.color(WAIT).alpha(if start + i == self.current {
                0.56
            } else {
                0.24
            });
            t.boxes(ui.font_system(), part.clone(), height, |r| {
                boxes.push((r, c))
            });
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
    pub fn finish(&mut self, ui: &mut Ui<'_>, entries: &[&Reply], area: &Response) {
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
            if ui.input().pressed && (!view.contains(self.x, self.y) || self.nearest.is_none()) {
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
fn drawn<'a>(entries: &'a [&'a Reply]) -> impl Iterator<Item = (Node, &'a str)> {
    entries.iter().enumerate().flat_map(|(entry, e)| {
        e.blocks.iter().enumerate().flat_map(move |(row, b)| {
            b.cells.iter().enumerate().map(move |(cell, t)| {
                (
                    Node {
                        entry,
                        id: e.id,
                        row,
                        cell,
                    },
                    t.text.as_str(),
                )
            })
        })
    })
}
pub fn matches(entries: &[&Reply], query: &str) -> Vec<(Node, Range<usize>)> {
    let mut hits = Vec::new();
    if query.is_empty() {
        return hits;
    }
    let needle = query.to_ascii_lowercase();
    for (node, text) in drawn(entries) {
        for (at, _) in text.to_ascii_lowercase().match_indices(&needle) {
            hits.push((node, at..at + needle.len()))
        }
    }
    hits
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
