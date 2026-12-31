use crate::*;
use nimbeam_core::{Change, LineKind, Scope};
pub const FILE_STEP: f32 = 46.;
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
    pub rows: Vec<DiffRow>,
    pub height: f32,
    pub step: f32,
    pub columns: usize,
    pub split: bool,
}
impl Default for DiffGrid {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            rows: Vec::new(),
            height: 0.,
            step: FILE_ROW,
            columns: 48,
            split: false,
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
        let mut numbers = LineNumbers::default();
        let (mut hunk, mut previous) = (0, 0);
        let language = file_language(&file.path);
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
                    hunk += 1;
                    before_state = LexState::default();
                    after_state = LexState::default()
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
        self.review.grid.step = self.code_step();
        let columns = self.review.grid.columns;
        for line in &mut self.review.grid.lines {
            line.cut(columns)
        }
        let grid = &self.review.grid;
        let mut rows = Vec::new();
        let mut top = 0.;
        for (i, line) in grid.lines.iter().enumerate() {
            if grid.split && line.kind == LineKind::Added && line.mate.is_some() {
                continue;
            }
            let header = line.kind == LineKind::Place;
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
                    28.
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
        self.review.grid.height = top
    }
}
impl Review {
    pub fn goto_hit(&mut self) {
        let Some(&hit) = self.find.hits.get(self.find.current) else {
            return;
        };
        let file = hit.file as usize;
        if self.selected != Some(file) {
            self.select_file(Some(file));
            return;
        }
        let Some(line) = self.grid.lines.get(hit.line as usize) else {
            self.reveal = Some(file as f32 * FILE_STEP);
            return;
        };
        let index = line
            .mate
            .filter(|_| self.grid.split && line.kind == LineKind::Added)
            .unwrap_or(hit.line as usize);
        let part = line.cuts.partition_point(|&at| at <= hit.at as usize);
        let mut rows = self.grid.rows.iter();
        if let Some(row) = rows.find(|r| r.line == index && (r.last || r.part == part)) {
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
        ((rect.w - 49.) / 2.).floor()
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
    r.height = rect.h;
    r.offset = offset;
    let end = (36. + FILE_STEP * r.report.changes.len() as f32 + r.grid.height - rect.h).max(0.);
    r.reveal.take().map(|y| y.clamp(0., end))
}
