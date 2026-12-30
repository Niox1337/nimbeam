use crate::{CaretUnit, LexState, after_insert, edit_snap, edit_step, joins, primary};
use cpui::Mods;
use std::collections::VecDeque;

#[derive(Default, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Position {
    pub row: usize,
    pub col: usize,
}
#[derive(Default, Copy, Clone, PartialEq, Eq, Debug)]
pub struct Selection {
    pub anchor: Position,
    pub caret: Position,
}
impl Selection {
    pub fn start(self) -> Position {
        self.anchor.min(self.caret)
    }
    pub fn end(self) -> Position {
        self.anchor.max(self.caret)
    }
    pub fn empty(self) -> bool {
        self.anchor == self.caret
    }
}
struct Revision {
    from: Position,
    old_end: Position,
    new_end: Position,
    removed: String,
    added: String,
    before: Selection,
    after: Selection,
    previous: u64,
    number: u64,
}
pub struct Document {
    pub lines: Vec<String>,
    newline: String,
    bom: bool,
    pub sel: Selection,
    /// The cell that the caret keeps while it moves up and down.
    column: Option<usize>,
    undo: VecDeque<Revision>,
    redo: Vec<Revision>,
    serial: u64,
    pub current: u64,
    pub saved: u64,
    pub typing: Option<u64>,
    pub(crate) states: Vec<LexState>,
}
pub const BOM: &str = "\u{feff}";
pub const LEX_STRIDE: usize = 64;
pub fn line_end(line: &str) -> usize {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix(['\r', '\n']))
        .unwrap_or(line)
        .len()
}
pub(super) fn split_rows(mut text: &str) -> Vec<String> {
    let mut rows = Vec::new();
    while let Some(i) = text.find(['\r', '\n']) {
        let end = i + if text[i..].starts_with("\r\n") { 2 } else { 1 };
        rows.push(text[..end].into());
        text = &text[end..];
    }
    rows.push(text.into());
    rows
}
pub fn document(text: &str) -> Document {
    let lines = split_rows(text.strip_prefix(BOM).unwrap_or(text));
    let newline = if lines.len() > 1 {
        lines[0][line_end(&lines[0])..].into()
    } else {
        "\n".into()
    };
    Document {
        lines,
        newline,
        bom: text.starts_with(BOM),
        sel: Selection::default(),
        column: None,
        undo: VecDeque::new(),
        redo: Vec::new(),
        serial: 0,
        current: 0,
        saved: 0,
        typing: None,
        states: Vec::new(),
    }
}
impl Default for Document {
    fn default() -> Self {
        document("")
    }
}
/// The byte and the cell of each caret place in a line, with tabs of up to four cells.
fn stops(line: &str) -> Vec<(usize, usize)> {
    let (mut at, mut cell) = (0, 0);
    let mut out = vec![(at, cell)];
    for (c, width) in winc_pty::width::cells(line) {
        at += c.len_utf8();
        cell = if c == '\t' {
            (cell / 4 + 1) * 4
        } else {
            cell + width
        };
        out.push((at, cell))
    }
    out
}
impl Document {
    pub fn dirty(&self) -> bool {
        self.current != self.saved
    }
    pub fn last(&self) -> Position {
        Position {
            row: self.lines.len() - 1,
            col: self.lines.last().map_or(0, String::len),
        }
    }
    pub fn snap(&self, p: Position) -> Position {
        let row = p.row.min(self.lines.len() - 1);
        let line = &self.lines[row];
        Position {
            row,
            col: edit_snap(&line[..line_end(line)], p.col),
        }
    }
    pub fn go(&mut self, to: Position, extend: bool) {
        let to = self.snap(to);
        if !extend {
            self.sel.anchor = to
        }
        self.sel.caret = to;
        self.column = None;
        self.typing = None;
    }
    pub fn range(&self, a: Position, b: Position) -> String {
        let Some(rows) = self.lines.get(a.row..=b.row) else {
            return String::new();
        };
        let mut out = String::new();
        for (i, line) in rows.iter().enumerate() {
            let from = if i == 0 { a.col } else { 0 };
            let to = if i + 1 == rows.len() {
                b.col
            } else {
                line.len()
            };
            if let Some(part) = line.get(from..to) {
                out.push_str(part)
            }
        }
        out
    }
    pub fn text(&self) -> String {
        let mut out =
            String::with_capacity(self.lines.iter().map(String::len).sum::<usize>() + BOM.len());
        if self.bom {
            out.push_str(BOM)
        }
        for line in &self.lines {
            out.push_str(line)
        }
        out
    }
    fn apply(&mut self, a: Position, b: Position, text: &str) -> Position {
        self.states.truncate(a.row / LEX_STRIDE);
        if a.row == b.row && !text.contains(['\n', '\r']) {
            self.lines[a.row].replace_range(a.col..b.col, text);
            return Position {
                row: a.row,
                col: a.col + text.len(),
            };
        }
        let mut rows = split_rows(text);
        rows[0].insert_str(0, &self.lines[a.row][..a.col]);
        let last = rows.len() - 1;
        let end = Position {
            row: a.row + last,
            col: rows[last].len(),
        };
        rows[last].push_str(&self.lines[b.row][b.col..]);
        self.lines.splice(a.row..=b.row, rows);
        end
    }
    pub fn replace(
        &mut self,
        a: Position,
        b: Position,
        text: &str,
        typed: Option<u64>,
        select: bool,
    ) {
        let (a, b) = (self.snap(a), self.snap(b));
        if a > b || a == b && text.is_empty() {
            return;
        }
        let removed = self.range(a, b);
        let before = self.sel;
        let end = self.apply(a, b, text);
        let caret = Position {
            col: after_insert(&self.lines[end.row], end.col),
            ..end
        };
        self.sel = Selection {
            anchor: if select { a } else { caret },
            caret,
        };
        self.column = None;
        if removed == text {
            return;
        }
        self.redo.clear();
        self.serial += 1;
        if joins(typed, self.typing)
            && self.dirty()
            && a == b
            && let Some(r) = self.undo.back_mut()
            && r.new_end == a
        {
            r.added.push_str(text);
            r.new_end = end;
            r.after = self.sel;
            r.number = self.serial;
        } else {
            self.undo.push_back(Revision {
                from: a,
                old_end: b,
                new_end: end,
                removed,
                added: text.into(),
                before,
                after: self.sel,
                previous: self.current,
                number: self.serial,
            });
            if self.undo.len() > 256 {
                self.undo.pop_front();
            }
        }
        self.current = self.serial;
        self.typing = typed;
    }
    pub fn insert(&mut self, text: &str, time: Option<u64>) {
        let (a, b) = (self.sel.start(), self.sel.end());
        if text.contains(['\r', '\n']) {
            let normal = text
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\n', &self.newline);
            self.replace(a, b, &normal, None, false)
        } else {
            self.replace(a, b, text, time, false)
        }
    }
    pub fn history(&mut self, redo: bool) {
        self.typing = None;
        self.column = None;
        if redo {
            if let Some(r) = self.redo.pop() {
                self.apply(r.from, r.old_end, &r.added);
                self.sel = r.after;
                self.current = r.number;
                self.undo.push_back(r)
            }
        } else if let Some(r) = self.undo.pop_back() {
            self.apply(r.from, r.new_end, &r.removed);
            self.sel = r.before;
            self.current = r.previous;
            self.redo.push(r)
        }
    }
    pub fn step(&self, right: bool, unit: CaretUnit) -> Position {
        let p = self.sel.caret;
        let line = &self.lines[p.row];
        let n = line_end(line);
        if unit != CaretUnit::Line {
            if right && p.col == n && p.row + 1 < self.lines.len() {
                return Position {
                    row: p.row + 1,
                    col: 0,
                };
            }
            if !right && p.col == 0 && p.row > 0 {
                return Position {
                    row: p.row - 1,
                    col: line_end(&self.lines[p.row - 1]),
                };
            }
        }
        Position {
            row: p.row,
            col: edit_step(&line[..n], p.col, right, unit),
        }
    }
    pub fn vertical(&mut self, down: bool, mods: Mods) {
        let p = self.sel.caret;
        let last = self.last();
        if primary(mods) || down && p.row == last.row || !down && p.row == 0 {
            self.go(if down { last } else { Position::default() }, mods.shift)
        } else {
            let row = if down { p.row + 1 } else { p.row - 1 };
            let (line, target) = (&self.lines[p.row], &self.lines[row]);
            let here = || stops(&line[..p.col]).last().map_or(0, |s| s.1);
            let cell = self.column.unwrap_or_else(here);
            let near = stops(&target[..line_end(target)]).into_iter().rev();
            let near = near.min_by_key(|s| s.1.abs_diff(cell));
            let col = near.map_or(0, |s| s.0);
            self.go(Position { row, col }, mods.shift);
            self.column = Some(cell)
        }
    }
    pub(super) fn newline(&self) -> &str {
        &self.newline
    }
    /// Puts the selection of the last change where a command left it.
    pub(super) fn settle_at(&mut self, sel: Selection) {
        self.sel = sel;
        self.column = None;
        if let Some(r) = self.undo.back_mut()
            && r.number == self.current
        {
            r.after = sel
        }
    }
}
