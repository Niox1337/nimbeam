//! Scrollback and screen text search for an active terminal tab.

use std::time::{Duration, Instant};

use winc_pty::protocol::Line;

use super::tab::{Point, TermTab, col_at, logical_text};

const FIRST_SEARCH_SLICE: Duration = Duration::from_millis(8);
const SEARCH_SLICE: Duration = Duration::from_millis(4);
const FIND_REFRESH: Duration = Duration::from_millis(250);

// Holds incremental search state for a single terminal tab.
#[derive(Default)]
pub struct TermFind {
    pub query: String,
    pub case_sensitive: bool,
    pub focus_input: bool,
    pub tab: u16,
    chunks: Vec<(u64, Vec<(String, bool)>)>,
    pub loaded: bool,
    pub matches: Vec<(Point, Point)>,
    pub current: Option<usize>,
    near: Option<Point>,
    scan: Option<u64>,
    stale: bool,
    refreshed: Option<Instant>,
    fetching: bool,
    rescan: Option<Vec<(Point, Point)>>,
    floor: u64,
    scanned: u64,
}

impl TermFind {
    pub fn new(tab: u16, loaded: bool, seed: Option<String>, near: Option<Point>) -> Self {
        Self {
            query: seed.unwrap_or_default(),
            focus_input: true,
            tab,
            loaded,
            near,
            ..Self::default()
        }
    }

    pub fn clear_chunks(&mut self, loaded: bool) {
        self.chunks.clear();
        self.fetching = false;
        self.loaded = loaded;
    }

    pub fn push_chunk(&mut self, start: u64, lines: Vec<Line>, done: bool) -> bool {
        let lines = lines
            .iter()
            .map(|line| (logical_text(line).to_owned(), line.wrapped))
            .collect();
        self.chunks.push((start, lines));
        self.loaded = done;
        if done && self.fetching {
            self.fetching = false;
            self.stale = true;
            self.refreshed = None;
            false
        } else {
            done
        }
    }

    pub fn note_output(&mut self) {
        if !self.query.is_empty() {
            self.stale = true;
        }
    }

    pub fn restart(&mut self, tab: &TermTab, keep_near: bool) {
        if !keep_near {
            self.near = None;
        }
        self.matches.clear();
        self.current = None;
        self.rescan = None;
        self.stale = false;
        self.floor = 0;
        self.scanned = tab.history.1;
        self.scan = (!self.query.is_empty()).then_some(tab.history.1 + tab.rows.len() as u64);
    }

    pub fn scan_initial(&mut self, tab: &TermTab) -> bool {
        self.continue_scan(tab, FIRST_SEARCH_SLICE)
    }

    pub fn scan_step(&mut self, tab: &TermTab) -> bool {
        self.continue_scan(tab, SEARCH_SLICE)
    }

    pub fn needs_scan(&self) -> bool {
        self.scan.is_some()
    }

    pub fn next_due(&self) -> Option<Instant> {
        if self.scan.is_some() {
            return Some(Instant::now());
        }
        if !self.stale || self.fetching {
            return None;
        }
        Some(
            self.refreshed
                .map_or_else(Instant::now, |at| at + FIND_REFRESH),
        )
    }

    // Prepares an incremental rescan after new output, returning a history range to fetch if needed.
    pub fn prepare_refresh(&mut self, tab: &TermTab, now: Instant) -> Option<(u64, u64)> {
        let waiting = self.scan.is_some() || self.fetching;
        let early = self.refreshed.is_some_and(|at| now < at + FIND_REFRESH);
        if !self.stale || waiting || early {
            return None;
        }
        self.stale = false;
        self.refreshed = Some(now);
        let history = tab.history;
        let end = history.1 + tab.rows.len() as u64;
        self.chunks
            .retain(|(start, lines)| start + lines.len() as u64 > history.0);
        let fetched = (self.chunks.last())
            .map_or(history.0, |(start, lines)| start + lines.len() as u64)
            .max(history.0);
        if fetched < history.1 && self.loaded {
            self.fetching = true;
            return Some((fetched, history.1));
        }
        self.floor = self.scanned;
        self.scanned = history.1;
        self.scan = Some(end);
        self.rescan = Some(Vec::new());
        None
    }

    pub fn step(&mut self, older: bool) -> Option<(Point, Point)> {
        self.near = None;
        let n = self.matches.len();
        if n == 0 {
            return None;
        }
        let next = match self.current {
            Some(i) if older => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None => n - 1,
        };
        self.current = Some(next);
        self.matches.get(next).copied()
    }

    pub fn current_match(&self) -> Option<(Point, Point)> {
        self.matches.get(self.current?).copied()
    }

    fn continue_scan(&mut self, tab: &TermTab, budget: Duration) -> bool {
        let Some(mut next) = self.scan else {
            return false;
        };
        if self.query.is_empty() {
            self.scan = None;
            return false;
        }
        let fetched = self
            .chunks
            .last()
            .map_or(tab.history.0, |(start, lines)| start + lines.len() as u64);
        let text = |number: u64| -> Option<(&str, bool)> {
            if number >= tab.history.1 {
                let row = usize::try_from(number - tab.history.1).ok()?;
                return tab
                    .rows
                    .get(row)
                    .map(|line| (logical_text(line), line.wrapped));
            }
            if number >= fetched {
                return tab
                    .line(number)
                    .map(|line| (logical_text(line), line.wrapped));
            }
            let chunk = self.chunks.partition_point(|&(start, _)| start <= number);
            let (start, lines) = self.chunks.get(chunk.checked_sub(1)?)?;
            let index = usize::try_from(number - start).ok()?;
            lines
                .get(index)
                .map(|(line, wrapped)| (line.as_str(), *wrapped))
        };

        let needle_lower = (!self.case_sensitive).then(|| self.query.to_lowercase());
        let mut found = Vec::new();
        let started = Instant::now();
        let mut joined = String::new();
        let mut parts: Vec<(u64, usize, &str)> = Vec::new();
        let floor = self.floor.max(tab.history.0);

        while next > floor {
            let mut first = next - 1;
            while first > tab.history.0 && text(first - 1).is_some_and(|(_, wrapped)| wrapped) {
                first -= 1;
            }
            joined.clear();
            parts.clear();
            for number in first..next {
                let line = text(number).map_or("", |(line, _)| line);
                parts.push((number, joined.len(), line));
                joined.push_str(line);
            }
            let point = |byte: usize, limit: usize| {
                let at = parts
                    .partition_point(|&(_, start, _)| start <= limit)
                    .max(1)
                    - 1;
                let (line, start, part) = parts[at];
                let col = col_at(part, byte.saturating_sub(start));
                Point { line, col }
            };
            let hits = find_hits(&joined, &self.query, needle_lower.as_deref());
            found.extend(
                hits.into_iter()
                    .rev()
                    .map(|(a, b)| (point(a, a), point(b, b - 1))),
            );
            next = first;
            if started.elapsed() >= budget {
                break;
            }
        }
        self.scan = (next > floor).then_some(next);
        found.reverse();

        if let Some(rescan) = &mut self.rescan {
            rescan.splice(0..0, found);
            if self.scan.is_none() {
                let keep = self.current.and_then(|i| self.matches.get(i)).copied();
                let (first, stop) = (tab.history.0, next);
                let mut matches = std::mem::take(&mut self.matches);
                matches.retain(|m| m.0.line >= first && m.1.line < stop);
                matches.append(&mut self.rescan.take().unwrap_or_default());
                self.matches = matches;
                self.current = match keep {
                    Some(keep) => {
                        let at = self.matches.partition_point(|m| *m < keep);
                        let last = self.matches.len().checked_sub(1);
                        last.map(|last| at.min(last))
                    }
                    None => self.matches.len().checked_sub(1),
                };
            }
            return false;
        }
        let added = found.len();
        self.matches.splice(0..0, found);
        let near = self.near.and_then(|near| {
            let at = self.matches.partition_point(|m| m.0 < near);
            (self.matches.get(at)?.0 == near).then_some(at)
        });
        let first = self.current.is_none() && !self.matches.is_empty();
        self.current = match self.current {
            Some(i) => Some(i + added),
            None if near.is_some() => near,
            None if self.near.is_some() && self.scan.is_some() => None,
            None => self.matches.len().checked_sub(1),
        };
        if near.is_some() || (self.scan.is_none() && self.loaded) {
            self.near = None;
        }
        first && self.current.is_some()
    }
}

fn find_hits(haystack: &str, query: &str, needle_lower: Option<&str>) -> Vec<(usize, usize)> {
    let mut hits = Vec::new();
    if let Some(needle) = needle_lower {
        if needle.is_empty() {
            return hits;
        }
        if haystack.is_ascii() && needle.is_ascii() {
            let h = haystack.as_bytes();
            let n = needle.as_bytes();
            if h.len() < n.len() {
                return hits;
            }
            let mut i = 0;
            while i + n.len() <= h.len() {
                if h[i..i + n.len()].eq_ignore_ascii_case(n) {
                    hits.push((i, i + n.len()));
                    i += n.len();
                } else {
                    i += 1;
                }
            }
            return hits;
        }
        let mut lower = String::with_capacity(haystack.len());
        let mut map = Vec::with_capacity(haystack.len());
        for (orig_idx, ch) in haystack.char_indices() {
            for lc in ch.to_lowercase() {
                let start = lower.len();
                lower.push(lc);
                map.resize(lower.len(), (orig_idx, orig_idx + ch.len_utf8()));
                let _ = start;
            }
        }
        let mut pos = 0;
        while let Some(at) = lower[pos..].find(needle) {
            let start = pos + at;
            let end = start + needle.len();
            if let (Some(&(a, _)), Some(&(_, b))) = (map.get(start), map.get(end - 1)) {
                hits.push((a, b));
            }
            pos = end;
        }
        return hits;
    }
    let mut pos = 0;
    while let Some(at) = haystack[pos..].find(query) {
        let start = pos + at;
        let end = start + query.len();
        hits.push((start, end));
        pos = end;
    }
    hits
}
