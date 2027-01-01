use crate::*;
use nimbeam_core::{Change, LineKind, Scope};
use std::collections::BTreeMap;
pub const FILE_STEP: f32 = 46.;
pub const RIBBON: f32 = 24.;
pub const EXPAND_LINES: u64 = 20;

#[derive(Default, Clone)]
pub struct DiffContext {
    pub mark: String,
    /// Number of lines opened in each gap, by its start and length on the old side.
    pub shown: BTreeMap<(u64, u64), u64>,
    pub total: u64,
    pub old_total: Option<u64>,
    pub text: Option<std::sync::Arc<str>>,
}

pub struct DiffBand {
    pub top: f32,
    pub left: f32,
    pub right: f32,
}
impl DiffBand {
    pub fn tone(&self) -> Tone {
        if self.left == self.top {
            DONE
        } else if self.right == self.top {
            FAULT
        } else {
            ACCENT
        }
    }
}

pub struct DiffText {
    pub raw: String,
    pub kind: LineKind,
    pub run: usize,
    pub index: usize,
    pub old: u64,
    pub new: u64,
    pub mate: Option<usize>,
    pub spans: Vec<Span>,
    /// Where the rows after the first one start.
    pub cuts: Vec<usize>,
}
#[derive(Clone, Copy)]
pub struct DiffRow {
    pub line: usize,
    pub top: f32,
    pub height: f32,
    pub part: usize,
    pub last: bool,
}
pub struct DiffGrid {
    pub lines: Vec<DiffText>,
    pub context: DiffContext,
    pub hidden: Vec<Option<u64>>,
    pub gaps: Vec<(u64, u64)>,
    /// The first patch line after each insertion and its cumulative offset in the grid.
    shifts: Vec<(usize, usize)>,
    pub bands: Vec<DiffBand>,
    pub marks: Vec<(f32, f32, Tone)>,
    pub rows: Vec<DiffRow>,
    pub edit_rows: Vec<usize>,
    pub height: f32,
    pub step: f32,
    pub columns: usize,
    pub split: bool,
    /// The comments on the file whose lines are not in the changes.
    pub lost: Vec<usize>,
}
impl Default for DiffGrid {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            context: DiffContext::default(),
            hidden: Vec::new(),
            gaps: Vec::new(),
            shifts: Vec::new(),
            bands: Vec::new(),
            marks: Vec::new(),
            rows: Vec::new(),
            edit_rows: Vec::new(),
            height: 0.,
            step: FILE_ROW,
            columns: 48,
            split: false,
            lost: Vec::new(),
        }
    }
}
impl DiffGrid {
    pub fn clear(&mut self) {
        *self = Self {
            columns: self.columns,
            split: self.split,
            ..Self::default()
        }
    }
    pub fn read(&mut self, file: &Change) {
        if self.context.mark != file.mark() {
            self.context = DiffContext {
                mark: file.mark().into(),
                ..Default::default()
            };
        }
        let opened = std::mem::take(&mut self.context.shown);
        let can_expand = file.has_context();
        let language = file_language(&file.path);
        let mut numbers = LineNumbers { old: 1, new: 1 };
        let mut source = self
            .context
            .text
            .as_deref()
            .unwrap_or_default()
            .lines()
            .enumerate()
            .peekable();
        let mut reveal = |lines: &mut Vec<DiffText>,
                          run: usize,
                          start: LineNumbers,
                          end: Option<u64>,
                          tail: bool,
                          state: &mut LexState| {
            let count = end.unwrap_or(0).saturating_sub(start.new);
            let gap = (start.old, count);
            let shown = opened.get(&gap).copied().unwrap_or(0).min(count);
            let joined = !self.hidden.is_empty() && end.is_some() && shown == count;
            if !tail && !joined {
                *state = LexState::default();
            }
            self.gaps.push(gap);
            self.hidden.push(end.map(|_| count - shown));
            if shown == 0 {
                return joined;
            }
            self.context.shown.insert(gap, shown);
            let first = lines.len();
            let from = if tail {
                start.new
            } else {
                start.new + count - shown
            };
            while let Some(&(i, code)) = source.peek() {
                let new = i as u64 + 1;
                if new >= from + shown {
                    break;
                }
                source.next();
                if new < from {
                    continue;
                }
                let (spans, next) = lex(code, language, std::mem::take(state));
                *state = next;
                lines.push(DiffText {
                    raw: format!(" {code}"),
                    kind: LineKind::Same,
                    run,
                    index: i,
                    old: start.old + (new - start.new),
                    new,
                    mate: None,
                    spans,
                    cuts: vec![],
                });
            }
            let shift = self.shifts.last().map_or(0, |&(_, n)| n);
            let at = first - shift + usize::from(!tail && !joined);
            self.shifts.push((at, shift + lines.len() - first));
            joined
        };
        let (mut hunk, mut previous) = (0, 0);
        let (mut before_state, mut after_state) = (LexState::default(), LexState::default());
        for (k, run) in file.runs.iter().enumerate() {
            let start = self.lines.len();
            for (n, raw) in run.text.split('\n').enumerate() {
                let before = numbers;
                let number = numbers.next_line(run.kind, raw);
                let mut line = DiffText {
                    raw: raw.into(),
                    kind: run.kind,
                    run: k,
                    index: n,
                    old: if number == 0 || run.kind == LineKind::Added {
                        0
                    } else {
                        before.old
                    },
                    new: if number == 0 || run.kind == LineKind::Removed {
                        0
                    } else {
                        before.new
                    },
                    mate: None,
                    spans: Vec::new(),
                    cuts: Vec::new(),
                };
                if run.kind == LineKind::Place {
                    numbers = hunk_numbers(raw);
                    line.index = hunk;
                    let gap = numbers.new.checked_sub(before.new);
                    let aligned = gap.is_some() && gap == numbers.old.checked_sub(before.old);
                    let joined = if can_expand {
                        reveal(
                            &mut self.lines,
                            k,
                            before,
                            aligned.then_some(numbers.new),
                            false,
                            &mut after_state,
                        )
                    } else {
                        after_state = LexState::default();
                        false
                    };
                    if joined {
                        self.lines.push(line);
                    } else {
                        self.lines.insert(start, line);
                    }
                    before_state = after_state.clone();
                    hunk += 1;
                    continue;
                } else if run.kind == LineKind::Added
                    && k > 0
                    && file.runs[k - 1].kind == LineKind::Removed
                    && previous + n < start
                {
                    line.mate = Some(previous + n);
                    self.lines[previous + n].mate = Some(start + n)
                }
                if number != 0
                    && let Some(code) = raw.get(1..)
                {
                    if run.kind != LineKind::Added {
                        (line.spans, before_state) = lex(code, language, before_state)
                    }
                    if run.kind != LineKind::Removed {
                        (line.spans, after_state) = lex(code, language, after_state)
                    }
                }
                self.lines.push(line)
            }
            previous = start
        }
        if can_expand {
            let run = file.runs.len();
            let end = self.context.total + 1;
            let aligned = self.context.old_total.is_none_or(|old| {
                (old + 1).checked_sub(numbers.old) == end.checked_sub(numbers.new)
            });
            reveal(
                &mut self.lines,
                run,
                numbers,
                aligned.then_some(end),
                true,
                &mut after_state,
            );
            if self.hidden[hunk].is_some_and(|n| n > 0) {
                self.lines.push(DiffText {
                    raw: String::new(),
                    kind: LineKind::Place,
                    run,
                    index: hunk,
                    old: 0,
                    new: 0,
                    mate: None,
                    spans: vec![],
                    cuts: vec![],
                });
            }
        }
    }
    pub fn patch_line(&self, line: usize) -> usize {
        let count = self.shifts.partition_point(|&(from, _)| from <= line);
        line + self.shifts[..count].last().map_or(0, |&(_, n)| n)
    }
    pub fn inserted(&self) -> impl Iterator<Item = usize> + '_ {
        let mut shift = 0;
        self.shifts.iter().flat_map(move |&(from, next)| {
            let lines = from + shift..from + next;
            shift = next;
            lines
        })
    }
    pub fn inline_actions(&self, i: usize, scope: Scope) -> bool {
        scope == Scope::Working && i > 0 && self.joined(&self.lines[i - 1])
    }
    pub fn joined(&self, line: &DiffText) -> bool {
        line.kind == LineKind::Place
            && line.index > 0
            && self.hidden.get(line.index) == Some(&Some(0))
    }
}
impl DiffText {
    /// Divides the line into rows of `columns` cells, counting a character as wide as its bytes.
    fn cut(&mut self, columns: usize) {
        let end = |cell: usize, c: char| match c {
            '\t' => (cell / 4 + 1) * 4,
            _ => cell + c.len_utf8(),
        };
        self.cuts.clear();
        let mut cell = 0;
        for (i, c) in self.raw.char_indices() {
            if cell > 0 && end(cell, c) > columns {
                self.cuts.push(i);
                cell = 0
            }
            cell = end(cell, c)
        }
    }
    /// The first byte and the text of a row.
    pub fn piece(&self, part: usize) -> (usize, &str) {
        let cut = |k: usize| self.cuts.get(k).copied().unwrap_or(self.raw.len());
        let from = part.checked_sub(1).map_or(0, cut);
        (from, &self.raw[from..cut(part)])
    }
    pub fn number(&self) -> u64 {
        if self.kind == LineKind::Removed {
            self.old
        } else {
            self.new
        }
    }
    pub fn note_height(&self, s: &State, path: &str) -> f32 {
        if self.number() == 0 {
            return 0.;
        }
        28. * s
            .history
            .comments
            .iter()
            .filter(|c| c.line.matches(s.current.unwrap_or(0), path, self))
            .count() as f32
    }
}
impl State {
    pub fn code_step(&self) -> f32 {
        let size = self.code_points() as f32;
        (FILE_ROW * size / FILE_SIZE * self.line_factor())
            .round()
            .clamp(17., size * 2.1)
    }
    pub fn layout_review(&mut self) {
        let Some(file) = self
            .review
            .selected
            .and_then(|k| self.review.report.changes.get(k))
        else {
            return;
        };
        let path = &*self.listed_path(&file.path);
        if self.review.scope == Scope::Working
            && let Some(thread) = self.current
        {
            self.composer.drafts.dirty |=
                relocate(&mut self.history.comments, thread, path, &self.review.grid)
        }
        let thread = self.current.unwrap_or(0);
        let lines = &self.review.grid.lines;
        let lost = |c: &Comment| {
            self.review.scope == Scope::Working
                && c.line.thread == thread
                && c.line.path == path
                && !lines.iter().any(|l| c.line.matches(thread, path, l))
        };
        let comments = self.history.comments.iter().enumerate();
        let lost = comments.filter(|(_, c)| lost(c)).map(|(k, _)| k).collect();
        self.review.grid.lost = lost;
        self.review.grid.step = self.code_step();
        let columns = self.review.grid.columns;
        let advance = self.design.faces.advance * (self.code_points() as f32 - 1.) / 12.;
        let grid = &mut self.review.grid;
        for i in 0..grid.lines.len() {
            let line = &grid.lines[i];
            let at = if grid.split && line.kind == LineKind::Added {
                line.mate.unwrap_or(i)
            } else {
                i
            };
            let width = if grid.inline_actions(at, self.review.scope) {
                columns
                    .saturating_sub((94. / advance).ceil() as usize)
                    .max(1)
            } else {
                columns
            };
            grid.lines[i].cut(width)
        }
        let grid = &self.review.grid;
        let mut rows = Vec::new();
        let mut edit_rows = Vec::new();
        let mut top = 0.;
        let mut bands = Vec::new();
        let mut changing = false;
        for (i, line) in grid.lines.iter().enumerate() {
            if grid.split && line.kind == LineKind::Added && line.mate.is_some() {
                continue;
            }
            let header = line.kind == LineKind::Place;
            if grid.joined(line) && self.edit_below(line.index).is_none() {
                continue;
            }
            let changed = matches!(line.kind, LineKind::Added | LineKind::Removed);
            if changed && !changing {
                bands.push(DiffBand {
                    top,
                    left: top,
                    right: top,
                });
            }
            changing = changed;
            let mate = line
                .mate
                .filter(|_| grid.split)
                .and_then(|j| grid.lines.get(j));
            let extra = line
                .note_height(self, path)
                .max(mate.map_or(0., |m| m.note_height(self, path)));
            let parts = if header {
                1
            } else {
                line.cuts.len().max(mate.map_or(0, |m| m.cuts.len())) + 1
            };
            for part in 0..parts {
                let last = part + 1 == parts;
                let mut height = if header {
                    let edit = self.edit_below(line.index);
                    if edit.is_some() {
                        edit_rows.push(rows.len());
                    }
                    let lost = if line.index == 0 { grid.lost.len() } else { 0 };
                    28. * (usize::from(!grid.joined(line)) + lost) as f32
                        + edit.map_or(0., |e| self.edit_height(e))
                } else {
                    grid.step + if last { extra } else { 0. }
                };
                if let Some(note) = &self.review.writing
                    && (part == note.part || last && part < note.part)
                {
                    let matches =
                        |l: &DiffText| note.line.matches(self.current.unwrap_or(0), path, l);
                    if matches(line) || mate.is_some_and(matches) {
                        height += 28.
                    }
                }
                if part == 0 && grid.inline_actions(i, self.review.scope) {
                    height += (26. - grid.step).max(0.);
                }
                if changed && let Some(band) = bands.last_mut() {
                    if line.kind == LineKind::Removed && part <= line.cuts.len() {
                        band.left = top + height;
                    }
                    if line.kind == LineKind::Added || mate.is_some_and(|m| part <= m.cuts.len()) {
                        band.right = top + height;
                    }
                }
                rows.push(DiffRow {
                    line: i,
                    top,
                    height,
                    part,
                    last,
                });
                top += height
            }
        }
        self.review.grid.rows = rows;
        self.review.grid.edit_rows = edit_rows;
        self.review.grid.height = top;
        self.review.grid.bands = bands;
        self.review.overview()
    }
}
impl Review {
    pub fn content_height(&self) -> f32 {
        36. + FILE_STEP * self.report.changes.len() as f32 + self.grid.height
    }
    fn overview(&mut self) {
        self.grid.marks.clear();
        let Some(file) = self.selected else { return };
        let start = file as f32 * FILE_STEP + 50.;
        let scale = self.height / self.content_height().max(self.height);
        for band in &self.grid.bands {
            let y = ((start + band.top) * scale).floor();
            let bottom = ((start + band.left.max(band.right)) * scale)
                .ceil()
                .max(y + 2.);
            if let Some((_, end, tone)) = self.grid.marks.last_mut()
                && y < *end
            {
                *end = end.max(bottom);
                if *tone != band.tone() {
                    *tone = ACCENT;
                }
            } else {
                self.grid.marks.push((y, bottom, band.tone()));
            }
        }
    }
    pub fn mark_offset(&self, y: f32) -> Option<f32> {
        let start = self.selected? as f32 * FILE_STEP + 50.;
        let scale = self.height / self.content_height().max(self.height);
        let bands = &self.grid.bands;
        let bottom = |b: &DiffBand| (start + b.left.max(b.right)) * scale;
        let next = bands.partition_point(|b| bottom(b) < y);
        let distance = |b: &DiffBand| ((start + b.top) * scale - y).max(y - bottom(b)).max(0.);
        let band = bands[next.saturating_sub(1)..]
            .iter()
            .take(2)
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        if distance(band) > 5. {
            return None;
        }
        let centre = start + (band.top + band.left.max(band.right)) / 2.;
        Some((centre - self.height / 2.).clamp(0., (self.content_height() - self.height).max(0.)))
    }
    pub fn goto_hit(&mut self) {
        let Some(&hit) = self.find.hits.get(self.find.current) else {
            return;
        };
        let file = hit.file as usize;
        if self.selected != Some(file) {
            self.select_file(Some(file));
            return;
        }
        let at = hit.line as usize;
        let Some(line) = self.grid.lines.get(at) else {
            self.reveal = Some(file as f32 * FILE_STEP);
            return;
        };
        let index = line
            .mate
            .filter(|_| self.grid.split && line.kind == LineKind::Added)
            .unwrap_or(at);
        let part = line.cuts.partition_point(|&at| at <= hit.at as usize);
        let mut rows = self.grid.rows.iter();
        if let Some(row) = rows.find(|r| r.line >= index && (r.last || r.part == part)) {
            self.reveal =
                Some((file as f32 * FILE_STEP + 50. + row.top - (self.height / 3.).floor()).max(0.))
        }
    }
}
pub fn place_review(s: &mut State, rect: cpui::Rect, offset: f32) -> Option<f32> {
    if !s.review.open {
        return None;
    }
    let split = s.settings.prefs.split_diff && rect.w >= 900.;
    let width = if split {
        ((rect.w - 48. - RIBBON) / 2.).floor()
    } else {
        rect.w - 48.
    };
    let advance = s.design.faces.advance * (s.code_points() as f32 - 1.) / 12.;
    let columns = ((width - 76.) / advance).max(12.) as usize;
    if split != s.review.grid.split
        || columns != s.review.grid.columns
        || s.review.grid.step != s.code_step()
    {
        s.review.grid.split = split;
        s.review.grid.columns = columns;
        s.layout_review()
    }
    let r = &mut s.review;
    if r.height != rect.h {
        r.height = rect.h;
        r.overview()
    }
    r.offset = offset;
    let end = (r.content_height() - rect.h).max(0.);
    r.reveal.take().map(|y| y.clamp(0., end))
}
