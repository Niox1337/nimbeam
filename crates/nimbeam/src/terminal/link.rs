//! 终端里的链接：认鼠标所在那一行里的 OSC 8 超链接、网址和存在的文件。

use std::path::{Path, PathBuf};

use super::locate::{location_across, parse_anchor, position, split_position, url_across};
use super::tab::{TermTab, cells_text};
use winc_pty::protocol::Line;

/// 链接指向哪里。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Url(String),
    File {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
    },
}

/// 鼠标下的链接。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermLink {
    pub tab: u16,
    pub line: u64,
    pub start: usize,
    pub end: usize,
    pub target: LinkTarget,
}

// Allows only http and https URLs without control characters or whitespace.
pub fn openable_url(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    !rest.is_empty() && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

type FileLocation = (PathBuf, Option<(usize, Option<usize>)>);

fn file_url(url: &str) -> Option<FileLocation> {
    let rest = url.strip_prefix("file://")?;
    let rest = &rest[rest.find('/')?..];
    let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let path = rest.split_once('?').map_or(rest, |(path, _)| path);
    let (path, pos) = match split_position(path) {
        (head, Some(pos)) if path[head.len()..].starts_with(':') => (head, Some(pos)),
        _ => (path, None),
    };
    let pos = pos.or_else(|| parse_anchor(fragment));
    Some((PathBuf::from(percent_decode(path)), pos))
}

fn file_url_target((path, pos): FileLocation) -> Option<LinkTarget> {
    let path = match path.to_str() {
        Some(text) if cfg!(windows) && drive_path(text) => PathBuf::from(&text[1..]),
        _ => path,
    };
    let (line, col) = pos.map_or((None, None), |(l, c)| (Some(l), c));
    Some(LinkTarget::File { path, line, col })
}

fn drive_path(text: &str) -> bool {
    matches!(text.as_bytes(), [b'/', drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const WRAP_ROWS: usize = 128;

fn logical_rows(tab: &TermTab, line: u64) -> (Vec<&Line>, usize) {
    let wraps = |l: u64| tab.line(l).is_some_and(|row| row.wrapped);
    let mut first = line;
    while first > tab.history.0 && line - first < WRAP_ROWS as u64 && wraps(first - 1) {
        first -= 1;
    }
    let mut rows = Vec::new();
    let mut at = first;
    while let Some(row) = tab.line(at) {
        rows.push(row);
        if !row.wrapped || at >= line + WRAP_ROWS as u64 {
            break;
        }
        at += 1;
    }
    (rows, (line - first) as usize)
}

fn osc8_at(tab: &TermTab, text: &Line, col: usize) -> Option<Option<(usize, usize, LinkTarget)>> {
    let width: usize = winc_pty::width::cells(&text.text).map(|(_, w)| w).sum();
    let mut groups = text
        .runs
        .chunk_by(|a, b| a.style.link == b.style.link)
        .peekable();
    while let Some(group) = groups.next() {
        let start = usize::from(group[0].start);
        if col < start {
            return None;
        }
        let next = groups
            .peek()
            .map(|g| (usize::from(g[0].start), g[0].style.link));
        let end = next.map_or(width, |(at, _)| at).min(width);
        let id = group[0].style.link;
        let Some(uri) = (id != 0).then(|| tab.link(id)).flatten() else {
            continue;
        };
        let Some(file) = file_url(uri) else {
            if col < end && openable_url(uri) {
                return Some(Some((start, end, LinkTarget::Url(uri.clone()))));
            }
            continue;
        };
        let limit = match next {
            Some((_, 0)) => (groups.clone().nth(1)).map_or(width, |g| usize::from(g[0].start)),
            _ => end,
        };
        let after: Vec<char> = cells_text(text, end, limit.min(width)).chars().collect();
        let trailing = position(&after, 0);
        let stop = end + trailing.map_or(0, |(.., stop)| stop);
        if col >= stop {
            continue;
        }
        let Some(mut target) = file_url_target(file) else {
            return Some(None);
        };
        if let LinkTarget::File { path, line, col } = &mut target
            && line.is_none()
        {
            let label = cells_text(text, start, end);
            (*line, *col) = match split_position(&label) {
                (name, Some((l, c))) if Path::new(name.trim()).file_name() == path.file_name() => {
                    (Some(l), c)
                }
                _ => trailing.map_or((None, None), |(l, c, _)| (Some(l), c)),
            };
        }
        return Some(Some((start, stop, target)));
    }
    None
}

fn expand_home(text: &str) -> Option<PathBuf> {
    let rest = text.strip_prefix('~')?;
    if !(rest.is_empty() || rest.starts_with(['/', '\\'])) {
        return None;
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(rest.trim_start_matches(['/', '\\'])))
}

fn is_network_path(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| s.starts_with("\\\\") || s.starts_with("//"))
}

/// 第 `line` 行第 `col` 格上的链接。
pub fn link_at(
    tab: &TermTab,
    line: u64,
    col: usize,
    root: Option<&Path>,
    held: bool,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<(usize, usize, LinkTarget)> {
    let text = tab.line(line)?;
    if let Some(link) = osc8_at(tab, text, col) {
        return link;
    }
    let (rows, at) = logical_rows(tab, line);
    if let Some((start, end, url)) = url_across(&rows, at, col) {
        let target = match file_url(&url) {
            Some(path) => file_url_target(path)?,
            None if openable_url(&url) => LinkTarget::Url(url),
            None => return None,
        };
        return Some((start, end, target));
    }
    let found = location_across(&rows, at, col, true)?;
    let plain = !found.path.contains(['/', '\\', '.']);
    if plain && !held {
        return None;
    }
    let path = match expand_home(&found.path) {
        Some(home) => home,
        None => PathBuf::from(&found.path),
    };
    if is_network_path(&path) {
        return None;
    }
    let path = if path.is_absolute() {
        path
    } else {
        let cwd = (!tab.cwd.is_empty())
            .then(|| super::bytes_path(&tab.cwd))
            .or_else(|| root.map(Path::to_path_buf))?;
        cwd.join(&path)
    };
    exists(&path).then_some((
        found.start,
        found.end,
        LinkTarget::File {
            path,
            line: found.line,
            col: found.col,
        },
    ))
}

#[cfg(test)]
mod tests;
