use crate::*;
use cpui::{Font, FontSystem, Rect};
pub const FILE_SIZE: f32 = 13.;
pub const FILE_ROW: f32 = 20.;
pub struct FileRow {
    pub text: String,
    pub spans: Vec<Span>,
    pub metrics: PromptRow,
    pub offset: f32,
}
#[derive(Clone, Copy)]
pub struct FileDrag {
    pub anchor: Position,
    pub x: f32,
    pub y: f32,
}
pub struct FilePage {
    pub row_h: f32,
    pub font: Font,
    pub font_rev: u64,
    pub first: usize,
    pub count: usize,
    pub width: f32,
    pub left: f32,
    drawn_left: f32,
    pub limit: f32,
    wheel: f32,
    cell: f32,
    pub rows: Vec<FileRow>,
    pub drawn: usize,
    version: u64,
    pub reveal: bool,
    pub focused: bool,
    pub drag: Option<FileDrag>,
    pub scroll_ns: u64,
    pub mark: Option<usize>,
    pub marked: String,
    previous: String,
    pub cursor: usize,
    pub ended: u64,
}
impl Default for FilePage {
    fn default() -> Self {
        Self {
            row_h: FILE_ROW,
            font: Font::mono(FILE_SIZE),
            font_rev: 0,
            first: 0,
            count: 1,
            width: 0.,
            left: 0.,
            drawn_left: 0.,
            limit: 0.,
            wheel: 0.,
            cell: 0.,
            rows: Vec::new(),
            drawn: 0,
            version: 0,
            reveal: true,
            focused: false,
            drag: None,
            scroll_ns: 0,
            mark: None,
            marked: String::new(),
            previous: String::new(),
            cursor: 0,
            ended: 0,
        }
    }
}
impl FilePage {
    pub fn scroll(&mut self, dx: f32, dy: f32, n: usize) {
        self.wheel += dy;
        let steps = (self.wheel / self.row_h) as isize;
        self.first = self
            .first
            .saturating_add_signed(steps)
            .min(n.saturating_sub(self.count));
        self.wheel -= steps as f32 * self.row_h;
        self.left = (self.left + dx).clamp(0., self.limit).round();
        self.reveal = false
    }
}
impl Document {
    fn lex_start(&mut self, language: &str, first: usize) -> LexState {
        if language.is_empty() {
            return LexState::default();
        }
        let block = self.states.len().min(first / LEX_STRIDE);
        let mut state = if block == 0 {
            LexState::default()
        } else {
            self.states[block - 1].clone()
        };
        for i in block * LEX_STRIDE..first {
            let line = &self.lines[i];
            let n = line_end(line);
            if n <= 2000 {
                state = lex(&line[..n], language, state).1
            }
            if (i + 1) % LEX_STRIDE == 0 {
                self.states.push(state.clone())
            }
        }
        state
    }
}
impl FilePanel {
    pub fn aim(&mut self, x: f32, y: f32, clicks: u32, shift: bool) {
        let p = &self.page;
        let k = ((y / p.row_h) as usize).min(p.rows.len().saturating_sub(1));
        let Some(r) = p.rows.get(k) else { return };
        let row = p.drawn + k;
        let Some(line) = self.doc.lines.get(row) else {
            return;
        };
        let line = &line[..line_end(line)];
        let at = edit_snap(line, r.metrics.hit(&r.text, x + p.left - r.offset));
        let mut a = Position { row, col: at };
        let mut b = a;
        if clicks == 2 {
            (a.col, b.col) = edit_run(line, at)
        } else if clicks >= 3 {
            a.col = 0;
            b = if row + 1 < self.doc.lines.len() {
                Position {
                    row: row + 1,
                    col: 0,
                }
            } else {
                self.doc.last()
            }
        }
        if shift {
            a = p.drag.map_or(self.doc.sel.anchor, |d| d.anchor)
        }
        self.doc.go(a, false);
        self.doc.go(b, true);
        self.page.mark = None
    }
    fn caret(&self) -> Position {
        if self.page.marked.is_empty() {
            return self.doc.sel.caret;
        }
        let start = self.doc.sel.start();
        Position {
            row: start.row,
            col: start.col + self.page.cursor,
        }
    }
    fn shape(&mut self, fonts: &FontSystem) {
        let mut state = self.doc.lex_start(&self.language, self.page.first);
        let caret = self.caret();
        let p = &mut self.page;
        p.rows.clear();
        let mut widest = 0f32;
        for i in p.first..p.first.saturating_add(p.count).min(self.doc.lines.len()) {
            let line = &self.doc.lines[i];
            let n = line_end(line);
            let (mut from, mut end) = (0, n);
            if n > 2000 {
                let at = if p.reveal && i == caret.row {
                    caret.col
                } else {
                    (p.left / p.cell) as usize
                };
                from = edit_snap(line, at.saturating_sub(128).min(n - 256));
                end = edit_snap(
                    line,
                    n.min(
                        (from + 256)
                            .saturating_add(((p.width / p.cell) as usize).saturating_mul(3)),
                    ),
                );
                if end <= from {
                    end = edit_step(line, from, true, CaretUnit::Grapheme)
                }
            }
            let mut text = line[from..end].to_owned();
            if i == caret.row && !p.marked.is_empty() {
                let (a, b) = (self.doc.sel.start(), self.doc.sel.end());
                let lo = a.col.clamp(from, end) - from;
                let hi = if a.row == b.row {
                    b.col.clamp(from, end) - from
                } else {
                    end - from
                };
                text.replace_range(lo..hi, &p.marked)
            }
            let spans = if n > 2000 {
                vec![Span {
                    from: 0,
                    to: text.len(),
                    colour: Pigment::Plain,
                }]
            } else {
                let (spans, next) = lex(&text, &self.language, state);
                state = next;
                spans
            };
            let xs = file_metrics(fonts, &text, p.font, p.cell);
            let offset = (from as f32 * p.cell).round();
            widest = widest
                .max(offset + xs.last().copied().unwrap_or_default() + (n - end) as f32 * p.cell);
            p.rows.push(FileRow {
                text,
                spans,
                metrics: PromptRow { from, xs },
                offset,
            })
        }
        p.drawn = p.first;
        p.previous.clone_from(&p.marked);
        p.version = self.doc.current;
        p.limit = (widest - p.width + 12.).max(0.).ceil();
        p.left = p.left.min(p.limit);
        p.drawn_left = p.left
    }
    pub fn cursor_rect(&self) -> Rect {
        let p = &self.page;
        let pos = self.caret();
        let Some(row) = pos.row.checked_sub(p.drawn).and_then(|i| p.rows.get(i)) else {
            return Rect::new(0., 0., 0., 0.);
        };
        Rect::new(
            row.offset + row.metrics.x(pos.col) - p.left,
            (pos.row - p.drawn) as f32 * p.row_h + 1.,
            1.,
            p.row_h - 2.,
        )
    }
    pub fn layout(&mut self, rect: Rect, fonts: &FontSystem) -> bool {
        let caret = self.caret();
        let p = &mut self.page;
        let count = ((rect.h / p.row_h) as usize).max(1);
        let resized = count != p.count || p.width != rect.w;
        p.count = count;
        p.width = rect.w;
        if p.cell == 0. || p.font_rev != fonts.revision() {
            p.font_rev = fonts.revision();
            p.cell = fonts.measure(p.font, "M").max(1.);
            p.rows.clear()
        }
        if p.reveal {
            if p.mark == Some(caret.row) && p.rows.is_empty() {
                p.first = caret.row.saturating_sub(count / 2)
            }
            p.first = p
                .first
                .clamp((caret.row + 1).saturating_sub(count), caret.row)
        }
        p.first = p.first.min(self.doc.lines.len().saturating_sub(count));
        let dirty = p.version != self.doc.current || p.marked != p.previous;
        let long = p
            .rows
            .iter()
            .any(|r| r.metrics.from != 0 || r.text.len() >= 256);
        let mut changed = resized
            || dirty
            || p.drawn != p.first
            || p.rows.is_empty()
            || long && (p.reveal || p.drawn_left != p.left);
        if changed {
            self.shape(fonts)
        }
        if self.page.reveal {
            let x = self.cursor_rect().x;
            if x < 0. || x >= rect.w - 2. {
                self.page.left = (self.page.left + x - if x < 0. { 12. } else { rect.w - 12. })
                    .max(0.)
                    .round();
                changed = true
            }
            self.page.reveal = false
        }
        changed
    }
    pub fn follow_drag(&mut self, now: u64) -> bool {
        let p = &mut self.page;
        let Some(d) = p.drag else {
            p.scroll_ns = 0;
            return false;
        };
        let dy = if d.y < 0. && p.first > 0 {
            -p.row_h
        } else if d.y >= p.count as f32 * p.row_h && p.first + p.count < self.doc.lines.len() {
            p.row_h
        } else {
            0.
        };
        let dx = if d.x < 0. && p.left > 0. {
            -24.
        } else if d.x >= p.width && p.left < p.limit {
            24.
        } else {
            0.
        };
        if dx == 0. && dy == 0. {
            p.scroll_ns = 0;
            return false;
        }
        if now < p.scroll_ns {
            return false;
        }
        p.scroll_ns = now.saturating_add(40_000_000);
        p.scroll(dx, dy, self.doc.lines.len());
        true
    }
}
pub fn prepare_file(s: &mut State, rect: Rect, fonts: &FontSystem, now: u64) -> bool {
    let font = Font::mono(s.code_points() as f32);
    let step = s.code_step();
    let p = &mut s.file.page;
    if p.font != font || p.row_h != step {
        p.font = font;
        p.row_h = step;
        p.cell = 0.;
        p.rows.clear();
        p.reveal = true
    }
    let scroll = s.front && s.file.follow_drag(now);
    let changed = s.file.layout(rect, fonts);
    if scroll && let Some(d) = s.file.page.drag {
        s.file.aim(d.x, d.y, 1, true)
    }
    changed || scroll
}
