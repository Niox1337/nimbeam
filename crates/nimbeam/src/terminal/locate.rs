//! 认出输出里的「文件:行」和网址：按住 ⌘ 时的链接识别。

use super::tab::logical_text;
use winc_pty::protocol::Line;
use winc_pty::width::{cells as char_cells, char_width};

/// 一行里认出来的一处位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub start: usize,
    pub end: usize,
    pub path: String,
    pub line: Option<usize>,
    pub col: Option<usize>,
}

/// 路径里可以有的字符（不含空格）。
fn path_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '/' | '.' | '_' | '-' | '~' | '+' | '@' | '\\')
        || !c.is_ascii() && char_width(c) == 0
}

#[cfg(test)]
fn cells(line: &Line) -> (Vec<char>, Vec<usize>, usize) {
    let mut text = Vec::with_capacity(line.text.len());
    let mut cols = Vec::with_capacity(line.text.len());
    let mut col = 0;
    for (c, w) in char_cells(logical_text(line)) {
        text.push(c);
        cols.push(col);
        col += w;
    }
    (text, cols, col)
}

#[cfg(test)]
pub fn locations(line: &Line, bare: bool) -> Vec<Location> {
    let (text, cols, cell_end) = cells(line);
    let col_of = |i: usize| cols.get(i).copied().unwrap_or(cell_end);
    scan_locations(&text, &col_of, bare)
}

fn scan_locations(text: &[char], col_of: &impl Fn(usize) -> usize, bare: bool) -> Vec<Location> {
    let mut out: Vec<Location> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if !path_char(text[i]) || (i > 0 && path_char(text[i - 1])) {
            i += 1;
            continue;
        }
        let start = i;
        let drive = text.get(i).is_some_and(char::is_ascii_alphabetic)
            && text.get(i + 1) == Some(&':')
            && matches!(text.get(i + 2), Some('/' | '\\'));
        let mut end = i + if drive { 2 } else { 0 };
        while end < text.len() && path_char(text[end]) {
            end += 1;
        }
        let path_end = trim_dots(text, start, end);
        let path: String = text[start..path_end].iter().collect();
        if path_end == end
            && (path.contains('/') || path.contains('\\') || path.contains('.'))
            && !path.ends_with(['/', '\\'])
            && let Some((line_no, col_no, stop)) = position(text, end)
        {
            out.push(Location {
                start: col_of(start),
                end: col_of(stop),
                path,
                line: Some(line_no),
                col: col_no,
            });
            i = stop;
            continue;
        }
        if bare && !path.is_empty() && path != "." && path != ".." {
            out.push(Location {
                start: col_of(start),
                end: col_of(path_end),
                path,
                line: None,
                col: None,
            });
        }
        i = end;
    }
    for found in python(text, col_of) {
        let at = out.partition_point(|l| l.start < found.start);
        match out.get_mut(at) {
            Some(same) if same.start == found.start => *same = found,
            _ => out.insert(at, found),
        }
    }
    out
}

fn flatten_rows(rows: &[&Line]) -> (Vec<char>, Vec<(usize, usize, usize)>) {
    let mut text = Vec::new();
    let mut places = Vec::new();
    for (index, line) in rows.iter().enumerate() {
        let mut col = 0;
        for (c, width) in char_cells(logical_text(line)) {
            text.push(c);
            places.push((index, col, col + width));
            col += width;
        }
    }
    (text, places)
}

fn row_span(
    places: &[(usize, usize, usize)],
    start: usize,
    end: usize,
    row: usize,
    col: usize,
) -> Option<(usize, usize)> {
    let slice = places.get(start..end)?;
    let inside = |&(at, s, e): &(usize, usize, usize)| at == row && (s..e).contains(&col);
    if !slice.iter().any(inside) {
        return None;
    }
    let mut cells = slice.iter().filter(|place| place.0 == row);
    let first = cells.next()?;
    let last = cells.next_back().unwrap_or(first);
    Some((first.1, last.2))
}

pub fn url_across(rows: &[&Line], row: usize, col: usize) -> Option<(usize, usize, String)> {
    let (text, places) = flatten_rows(rows);
    scan_urls(&text).into_iter().find_map(|(start, end, url)| {
        let (s, e) = row_span(&places, start, end, row, col)?;
        Some((s, e, url))
    })
}

pub fn location_across(rows: &[&Line], row: usize, col: usize, bare: bool) -> Option<Location> {
    let (text, places) = flatten_rows(rows);
    scan_locations(&text, &|i| i, bare)
        .into_iter()
        .find_map(|mut found| {
            let (s, e) = row_span(&places, found.start, found.end, row, col)?;
            found.start = s;
            found.end = e;
            Some(found)
        })
}

fn scan_urls(text: &[char]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let scheme = ["https://", "http://", "file://"]
            .into_iter()
            .find(|p| rest.iter().take(p.len()).copied().eq(p.chars()));
        let Some(scheme) = scheme else {
            i += 1;
            continue;
        };
        if i > 0 && text[i - 1].is_alphanumeric() {
            i += 1;
            continue;
        }
        let mut end = i;
        let (mut parens, mut brackets, mut braces) = (0usize, 0usize, 0usize);
        while end < text.len() {
            let c = text[end];
            if is_url_stop(c) {
                break;
            }
            match c {
                '(' => parens += 1,
                ')' => {
                    if parens == 0 {
                        break;
                    }
                    parens -= 1;
                }
                '[' => brackets += 1,
                ']' => {
                    if brackets == 0 {
                        break;
                    }
                    brackets -= 1;
                }
                '{' => braces += 1,
                '}' => {
                    if braces == 0 {
                        break;
                    }
                    braces -= 1;
                }
                _ => {}
            }
            end += 1;
        }
        while let Some(&last) = text[i..end].last() {
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
                end -= 1;
            } else {
                break;
            }
        }
        if end > i + scheme.len() {
            let url: String = text[i..end].iter().collect();
            out.push((i, end, url));
        }
        i = end.max(i + 1);
    }
    out
}

fn is_url_stop(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '"' | '\''
                | '<'
                | '>'
                | '`'
                | '\u{2018}'..='\u{201F}'
                | '\u{2026}'
                | '\u{3000}'..='\u{303F}'
                | '\u{FE30}'..='\u{FE4F}'
                | '\u{FF01}'..='\u{FF0F}'
                | '\u{FF1A}'..='\u{FF20}'
                | '\u{FF3B}'..='\u{FF40}'
                | '\u{FF5B}'..='\u{FF65}'
        )
}

fn trim_dots(text: &[char], start: usize, mut end: usize) -> usize {
    while end > start + 1 && text[end - 1] == '.' {
        end -= 1;
    }
    end
}

// Parses line anchors such as L42, L42C5, L42-L50, L42C5-L50C9, or 42.
pub(super) fn parse_anchor(fragment: &str) -> Option<(usize, Option<usize>)> {
    let first = fragment.split('-').next()?;
    let rest = first
        .strip_prefix('L')
        .or_else(|| first.strip_prefix('l'))
        .unwrap_or(first);
    let (line_str, col_str) = match rest.find(['C', 'c']) {
        Some(at) => (&rest[..at], Some(&rest[at + 1..])),
        None => (rest, None),
    };
    if line_str.is_empty() || !line_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let line = line_str.parse::<usize>().ok().filter(|&n| n > 0)?;
    let col = match col_str {
        Some(c) if !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit()) => {
            Some(c.parse::<usize>().ok().filter(|&n| n > 0)?)
        }
        Some(_) => return None,
        None => None,
    };
    if let Some(second) = fragment.split('-').nth(1) {
        let second = second
            .strip_prefix('L')
            .or_else(|| second.strip_prefix('l'))
            .unwrap_or(second);
        let (end_line, end_col) = match second.find(['C', 'c']) {
            Some(at) => (&second[..at], Some(&second[at + 1..])),
            None => (second, None),
        };
        if end_line.is_empty() || !end_line.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if let Some(c) = end_col
            && (c.is_empty() || !c.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
    }
    Some((line, col))
}

// Splits a trailing :line[:col] or (line[,col]) position from a path string.
pub(super) fn split_position(path: &str) -> (&str, Option<(usize, Option<usize>)>) {
    let chars: Vec<char> = path.chars().collect();
    for (idx, &ch) in chars.iter().enumerate().rev() {
        if matches!(ch, ':' | '(')
            && let Some((line, col, stop)) = position(&chars, idx)
            && stop == chars.len()
        {
            let byte = path.char_indices().nth(idx).map_or(path.len(), |(b, _)| b);
            return (&path[..byte], Some((line, col)));
        }
    }
    (path, None)
}

pub(super) fn position(text: &[char], at: usize) -> Option<(usize, Option<usize>, usize)> {
    let number = |from: usize| -> Option<(usize, usize)> {
        let digits = text[from.min(text.len())..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if digits == 0 || digits > 9 {
            return None;
        }
        let value: String = text[from..from + digits].iter().collect();
        let value = value.parse().ok().filter(|&v: &usize| v > 0)?;
        Some((value, from + digits))
    };
    match text.get(at)? {
        ':' => {
            let (line, after) = number(at + 1)?;
            if text.get(after) == Some(&':')
                && let Some((col, stop)) = number(after + 1)
            {
                return Some((line, Some(col), stop));
            }
            Some((line, None, after))
        }
        '(' => {
            let (line, after) = number(at + 1)?;
            match text.get(after)? {
                ')' => Some((line, None, after + 1)),
                ',' => {
                    let (col, stop) = number(after + 1)?;
                    (text.get(stop) == Some(&')')).then_some((line, Some(col), stop + 1))
                }
                _ => None,
            }
        }
        '#' => {
            let mut stop = at + 1;
            while stop < text.len()
                && (text[stop].is_ascii_alphanumeric() || matches!(text[stop], '-' | '_'))
            {
                stop += 1;
            }
            if stop == at + 1 {
                return None;
            }
            let fragment: String = text[at + 1..stop].iter().collect();
            let (line, col) = parse_anchor(&fragment)?;
            Some((line, col, stop))
        }
        _ => None,
    }
}

fn python(text: &[char], col_of: &impl Fn(usize) -> usize) -> Vec<Location> {
    const HEAD: &str = "File \"";
    const LINE: &str = "\", line ";
    let s: String = text.iter().collect();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = s[from..].find(HEAD) {
        let head = from + found;
        let path_start = head + HEAD.len();
        let Some(close) = s[path_start..].find(LINE) else {
            break;
        };
        let path = &s[path_start..path_start + close];
        let digits_start = path_start + close + LINE.len();
        let digits: String = s[digits_start..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        from = digits_start;
        if let Ok(line) = digits.parse::<usize>()
            && line > 0
            && !path.is_empty()
            && !path.starts_with('<')
        {
            let index = |byte: usize| s[..byte].chars().count();
            out.push(Location {
                start: col_of(index(path_start)),
                end: col_of(index(path_start) + path.chars().count()),
                path: path.to_string(),
                line: Some(line),
                col: None,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
