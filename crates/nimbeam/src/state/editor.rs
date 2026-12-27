use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CaretUnit {
    Grapheme,
    Word,
    Line,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    Move {
        unit: CaretUnit,
        right: bool,
        extend: bool,
    },
    SelectAll,
    Copy,
    Cut,
    Delete {
        unit: CaretUnit,
        right: bool,
    },
    Undo,
    Redo,
    Paste,
    Pass,
}

pub fn edit_snap(text: &str, at: usize) -> usize {
    let at = text.floor_char_boundary(at);
    let mut c = GraphemeCursor::new(at, text.len(), true);
    if c.is_boundary(text, 0) == Ok(true) {
        at
    } else {
        c.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
    }
}
pub fn after_insert(text: &str, at: usize) -> usize {
    let start = edit_snap(text, at);
    if start < at {
        edit_step(text, start, true, CaretUnit::Grapheme)
    } else {
        at
    }
}
#[derive(PartialEq, Eq)]
enum EditClass {
    Word,
    Space,
    Symbol,
}
fn edit_unit(c: char) -> EditClass {
    if c.is_whitespace() {
        EditClass::Space
    } else if c.is_ascii() && !c.is_ascii_alphanumeric() && c != '_'
        || matches!(c as u32,0x2000..=0x206f|0x2190..=0x2bff|0x3000..=0x303f|0x1f000..=0x1faff)
    {
        EditClass::Symbol
    } else {
        EditClass::Word
    }
}
fn edit_class(text: &str, at: usize) -> EditClass {
    let Some(c) = text[at..].chars().next() else {
        return EditClass::Space;
    };
    if matches!(c, '\'' | '’') && at > 0 {
        let before = text[..at]
            .graphemes(true)
            .next_back()
            .and_then(|g| g.chars().next());
        let after = text[at..]
            .graphemes(true)
            .nth(1)
            .and_then(|g| g.chars().next());
        if before.map(edit_unit) == Some(EditClass::Word)
            && after.map(edit_unit) == Some(EditClass::Word)
        {
            return EditClass::Word;
        }
    }
    edit_unit(c)
}
pub fn edit_step(text: &str, from: usize, right: bool, unit: CaretUnit) -> usize {
    if unit == CaretUnit::Line {
        return if right { text.len() } else { 0 };
    }
    let mut at = edit_snap(text, from);
    if unit == CaretUnit::Grapheme {
        let mut c = GraphemeCursor::new(at, text.len(), true);
        return if right {
            c.next_boundary(text, 0)
                .ok()
                .flatten()
                .unwrap_or(text.len())
        } else if from.min(text.len()) > at {
            at
        } else {
            c.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
        };
    }
    let mut word = false;
    if right {
        for g in text[at..].graphemes(true) {
            let here = edit_class(text, at) == EditClass::Word;
            if word && !here {
                break;
            }
            word = here;
            at += g.len();
        }
    } else {
        for (i, _) in text[..at].grapheme_indices(true).rev() {
            let here = edit_class(text, i) == EditClass::Word;
            if word && !here {
                break;
            }
            word = here;
            at = i;
        }
    }
    at
}
pub fn edit_run(text: &str, at: usize) -> (usize, usize) {
    let at = edit_snap(text, at);
    let start = if at == text.len() {
        edit_step(text, at, false, CaretUnit::Grapheme)
    } else {
        at
    };
    let class = edit_class(text, start);
    let mut lo = start;
    let mut hi = start;
    for (i, _) in text[..start].grapheme_indices(true).rev() {
        if edit_class(text, i) != class {
            break;
        }
        lo = i;
    }
    for g in text[start..].graphemes(true) {
        if edit_class(text, hi) != class {
            break;
        }
        hi += g.len();
    }
    (lo, hi)
}
pub fn joins(typed: Option<u64>, typing: Option<u64>) -> bool {
    typed
        .zip(typing)
        .is_some_and(|(now, last)| now >= last && now - last < 1_000_000_000)
}
