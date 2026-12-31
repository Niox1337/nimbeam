use crate::*;
use nimbeam_core::LineKind;
pub use nimbeam_core::{Comment, ReviewLine};
use std::fmt::Write;
pub struct NoteField {
    pub line: ReviewLine,
    pub part: usize,
    pub field: String,
}
pub enum ReviewMsg {
    Ask(usize),
    Restore,
    Write { thread: u64, ix: usize, part: usize },
    Edit(String),
    Keep,
    Cancel,
    Remove(usize),
    Collect,
}
/// Stores the comment that is being written unless it is empty.
pub fn keep_comment(s: &mut State) {
    let Some(note) = s.review.writing.take() else {
        return;
    };
    let text = note.field.trim();
    if !text.is_empty() {
        s.composer.drafts.dirty = true;
        s.history.comments.push(Comment {
            line: note.line,
            text: text.into(),
        })
    }
}
pub fn update_review(s: &mut State, action: ReviewMsg) {
    let Some(i) = s.at() else { return };
    let thread = s.stage.threads[i].id;
    if !s.review.open && !matches!(action, ReviewMsg::Ask(_) | ReviewMsg::Restore) {
        return;
    }
    match action {
        ReviewMsg::Ask(e) => return ask_restore(s, i, e),
        ReviewMsg::Restore => return confirm_restore(s, i),
        ReviewMsg::Write {
            thread: owner,
            ix,
            part,
        } => {
            if owner != thread {
                return;
            }
            let Some(source) = s.review.grid.lines.get(ix) else {
                return;
            };
            let Some(path) = &s.review.open_file else {
                return;
            };
            let Some(text) = source.raw.get(1..) else {
                return;
            };
            if source.number() == 0 {
                return;
            }
            let line = ReviewLine {
                thread,
                path: s.listed_path(path),
                number: source.number(),
                removed: source.kind == LineKind::Removed,
                text: text.into(),
            };
            keep_comment(s);
            s.review.writing = Some(NoteField {
                line,
                part,
                field: String::new(),
            });
            s.focus = Some(Focus::Menu("comment"))
        }
        ReviewMsg::Edit(change) => {
            if let Some(note) = &mut s.review.writing {
                s.composer.drafts.dirty = true;
                note.field = change
            }
            return;
        }
        ReviewMsg::Keep => {
            keep_comment(s);
            s.focus = Some(Focus::Composer)
        }
        ReviewMsg::Cancel => {
            s.composer.drafts.dirty = true;
            s.review.writing = None;
            s.focus = Some(Focus::Composer)
        }
        ReviewMsg::Remove(k) => {
            if s.history
                .comments
                .get(k)
                .is_some_and(|c| c.line.thread == thread)
            {
                s.history.comments.remove(k);
                s.composer.drafts.dirty = true;
            }
        }
        ReviewMsg::Collect => {
            let end = s.composer.field.len();
            let mut text = String::new();
            for c in &s.history.comments {
                let line = &c.line;
                if line.thread != thread {
                    continue;
                }
                if end > 0 || !text.is_empty() {
                    text.push_str("\n\n")
                }
                let side = if line.removed { " (removed)" } else { "" };
                let _ = write!(
                    text,
                    "{}:{}{side}\n> {}\n{}",
                    line.path, line.number, line.text, c.text
                );
            }
            s.composer.selection = end..end;
            s.composer.insert(&text);
            s.history.comments.retain(|c| c.line.thread != thread);
            s.focus = Some(Focus::Composer)
        }
    }
    s.layout_review()
}
#[derive(Default, Clone, Copy)]
pub struct LineNumbers {
    pub old: u64,
    pub new: u64,
}
pub fn hunk_numbers(header: &str) -> LineNumbers {
    let mut parts = header.split(' ').skip(1);
    let (Some(old), Some(new)) = (parts.next(), parts.next()) else {
        return LineNumbers::default();
    };
    let number = |s: &str, prefix: char| {
        s.strip_prefix(prefix)
            .and_then(|x| x.split(',').next()?.parse().ok())
            .unwrap_or(0)
    };
    LineNumbers {
        old: number(old, '-'),
        new: number(new, '+'),
    }
}
impl LineNumbers {
    pub fn next_line(&mut self, kind: LineKind, raw: &str) -> u64 {
        if kind == LineKind::Place || raw.is_empty() || raw.starts_with('\\') {
            return 0;
        }
        let number = if kind == LineKind::Removed {
            self.old
        } else {
            self.new
        };
        if kind != LineKind::Added {
            self.old = self.old.saturating_add(1)
        }
        if kind != LineKind::Removed {
            self.new = self.new.saturating_add(1)
        }
        number
    }
}
pub trait ReviewMatch {
    fn quote(&self, source: &DiffText) -> bool;
    fn matches(&self, thread: u64, path: &str, source: &DiffText) -> bool;
}
impl ReviewMatch for ReviewLine {
    fn quote(&self, source: &DiffText) -> bool {
        source.number() != 0
            && self.removed == (source.kind == LineKind::Removed)
            && source.raw.get(1..) == Some(self.text.as_str())
    }
    fn matches(&self, thread: u64, path: &str, source: &DiffText) -> bool {
        self.thread == thread
            && self.path == path
            && self.number == source.number()
            && self.quote(source)
    }
}
pub fn relocate(comments: &mut [Comment], thread: u64, path: &str, grid: &DiffGrid) -> bool {
    let mut moved = false;
    for c in comments {
        if c.line.thread != thread || c.line.path != path {
            continue;
        }
        let mut matches = grid.lines.iter().filter(|l| c.line.quote(l));
        if let Some(line) = matches.next()
            && matches.next().is_none()
            && c.line.number != line.number()
        {
            c.line.number = line.number();
            moved = true
        }
    }
    moved
}
