use super::{palettes::ACCENT, theme::Look};
use crate::{DiffGrid, DiffText, State};
use cpui::{Font, Key, Rect, Response, Sizing, TextDirection, Ui};
use nimbeam_core::LineKind;
use std::ops::Range;

/// A place in the changed lines, as a line and a byte of it.
type Spot = (usize, usize);

/// The text that is selected on one side of the changed lines.
#[derive(Default)]
pub struct DiffPick {
    pub(super) export_file: Option<(usize, bool)>,
    /// The thread, the file and the number of lines the places belong to.
    of: (Option<u64>, Option<usize>, usize),
    right: bool,
    from: Option<Spot>,
    to: Option<Spot>,
    /// Where the pointer was pressed, while it is held.
    origin: Option<(f32, f32)>,
    moved: bool,
    nearest: Option<(f32, Spot)>,
}

/// A row of a changed line as it is drawn.
pub struct DiffPiece<'a> {
    pub line: usize,
    pub right: bool,
    pub from: usize,
    pub text: &'a str,
    pub font: Font,
}

impl DiffPick {
    pub fn begin(&mut self, ui: &Ui<'_>, s: &State) {
        let of = (s.current, s.review.selected, s.review.grid.lines.len());
        if self.of != of || ui.input().pressed {
            *self = Self {
                of,
                ..Self::default()
            };
        }
        self.nearest = None;
        if ui.input().pressed {
            self.origin = ui.pointer();
        }
        if let (Some((x, y)), Some((a, b))) = (ui.pointer(), self.origin) {
            self.moved |= (x - a).abs() + (y - b).abs() >= 3.;
        }
    }

    /// Whether the button was released after a selection rather than a click.
    pub fn dragged(&self, ui: &Ui<'_>) -> bool {
        self.moved && ui.input().released
    }

    /// Follows the pointer over the text of `piece`, which is drawn at `at` in the row `r`.
    pub fn observe(&mut self, ui: &Ui<'_>, piece: &DiffPiece<'_>, r: &Response, at: Rect) {
        let (Some(_), Some((x, y))) = (self.origin, ui.pointer()) else {
            return;
        };
        if ui.input().pressed {
            if !r.hovered() {
                return;
            }
            self.right = piece.right;
        } else if self.from.is_none() || self.right != piece.right {
            return;
        }
        let far = (at.y - y).max(y - at.bottom()).max(0.);
        if self.nearest.is_some_and(|(d, _)| d <= far) {
            return;
        }
        let dir = TextDirection::of(piece.text);
        let fonts = ui.font_system();
        let byte = fonts.index_at(piece.font, piece.text, dir, x - at.x);
        self.nearest = Some((far, (piece.line, piece.from + byte)));
    }

    fn part(&self, line: usize, right: bool, len: usize) -> Option<Range<usize>> {
        let (a, b) = (self.from?, self.to?);
        let (a, b) = (a.min(b), a.max(b));
        if self.right != right || line < a.0 || line > b.0 {
            return None;
        }
        let from = if line == a.0 { a.1 } else { 0 };
        let to = if line == b.0 { b.1 } else { len };
        // The first byte is the mark of the change.
        Some(from.max(1).min(len)..to.max(1).min(len))
    }

    /// Draws the selected part of `piece` over its text, which fills the row `ui` is in.
    pub fn mark(&self, ui: &mut Ui<'_>, look: &Look, piece: &DiffPiece<'_>, height: f32) {
        let end = piece.from + piece.text.len();
        let Some(part) = self.part(piece.line, piece.right, end) else {
            return;
        };
        let from = part.start.max(piece.from) - piece.from;
        let to = part.end.max(piece.from) - piece.from;
        if from >= to {
            return;
        }
        let mut boxes = vec![];
        let dir = TextDirection::of(piece.text);
        let fonts = ui.font_system();
        fonts.selection_spans(piece.font, piece.text, dir, from..to, |left, right| {
            boxes.push(Rect::new(left, 0., right - left, height))
        });
        let c = look.color(ACCENT);
        ui.row().absolute().inset(0).children(|ui| {
            ui.canvas(Sizing::FILL, Sizing::FILL)
                .pointer_events_none()
                .paint(|p| {
                    for r in boxes {
                        p.rect(r, c.alpha(c.a * 0.22))
                    }
                });
        });
    }

    fn text(&self, grid: &DiffGrid) -> Option<String> {
        let shown = |line: &DiffText| {
            let other = if self.right {
                LineKind::Removed
            } else {
                LineKind::Added
            };
            line.number() != 0 && !(grid.split && line.kind == other)
        };
        let lines = grid.lines.iter().enumerate();
        let lines = lines.filter(|(_, line)| shown(line)).filter_map(|(k, l)| {
            let part = self.part(k, self.right, l.raw.len())?;
            Some(l.raw.get(part).unwrap_or_default())
        });
        let text = lines.collect::<Vec<_>>().join("\n");
        (!text.is_empty()).then_some(text)
    }

    /// Moves the end of the selection, scrolls at the edges of `area` and copies.
    pub fn finish(&mut self, ui: &mut Ui<'_>, grid: &DiffGrid, area: &Response) {
        if self.origin.is_some()
            && let Some((_, y)) = ui.pointer()
        {
            let before = self.to;
            if let Some((_, here)) = self.nearest {
                self.from.get_or_insert(here);
                self.to = self.moved.then_some(here);
            }
            let view = ui.scroll_viewport(area).unwrap_or_else(|| area.rect());
            let past = (y - view.bottom()).max(0.) - (view.y - y).max(0.);
            let input = ui.input();
            if input.released || input.cancel || !input.down {
                self.origin = None;
            } else if self.to.is_some() && past != 0. {
                let to = ui.scroll_offset(area) + past.clamp(-24., 24.);
                ui.set_scroll_offset(area, to.max(0.));
                ui.request_repaint();
            }
            if before != self.to {
                ui.request_repaint();
            }
        }
        if self.to.is_some()
            && ui.key_pressed(Key::Copy)
            && let Some(text) = self.text(grid)
        {
            ui.copy_text(text);
        }
    }
}
