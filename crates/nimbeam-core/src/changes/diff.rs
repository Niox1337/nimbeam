use nimbeam_locale::mark;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    Same,
    Added,
    Removed,
    Place,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub kind: LineKind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    pub end: u64,
    pub bytes: u64,
    pub id: String,
    text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub added: u64,
    pub removed: u64,
    pub runs: Vec<Run>,
    pub hunks: Vec<Hunk>,
    pub large: bool,
    pub(super) extra: bool,
    pub(super) replaced: bool,
    pub(super) header: String,
    pub(super) fingerprint: String,
}

pub(super) fn boundary(bytes: &[u8], marker: &[u8]) -> usize {
    bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .map_or(bytes.len(), |i| i + 1)
}

pub(super) fn sections(text: &[u8]) -> impl Iterator<Item = (&[u8], bool)> {
    let marker = b"diff --git ";
    let start = text
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap_or(text.len());
    let mut rest = &text[start..];
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (file, next) = rest.split_at(boundary(rest, b"\ndiff --git "));
        rest = next;
        Some((file, rest.is_empty()))
    })
}

pub fn read_diff(text: &[u8], cut: bool) -> Vec<Change> {
    let mut out = Vec::new();
    for (file, last) in sections(text) {
        let (header, mut hunks) = file.split_at(boundary(file, b"\n@@ "));
        let mut change = read_header(header);
        change.fingerprint = blake3::hash(file).to_hex().to_string();
        while !hunks.is_empty() {
            let (hunk, next) = hunks.split_at(boundary(hunks, b"\n@@ "));
            read_hunk(&mut change, hunk, !next.is_empty() || !last || !cut);
            hunks = next;
        }
        out.push(change);
    }
    out
}

fn file_name(raw: &str) -> Option<String> {
    let name = if raw.starts_with('"') {
        Cow::Owned(serde_json::from_str::<String>(raw).ok()?)
    } else {
        Cow::Borrowed(raw)
    };
    name.strip_prefix("a/")
        .or_else(|| name.strip_prefix("b/"))
        .map(str::to_owned)
}

fn read_header(bytes: &[u8]) -> Change {
    let header = String::from_utf8_lossy(bytes);
    let mut c = Change::default();
    let mut lines = header.split('\n');
    if let Some(first) = lines.next() {
        c.path = first
            .rsplit_once(" b/")
            .map_or(first, |(_, p)| p)
            .to_owned();
    }
    let mut content_only = false;
    let mut has_old = false;
    for line in lines {
        if let Some(path) = line.strip_prefix("rename to ") {
            c.path = path.to_owned();
            content_only = true;
        } else if line.starts_with("old mode ") {
            content_only = true;
        } else if let Some(name) = line
            .strip_prefix("--- ")
            .or_else(|| line.strip_prefix("+++ "))
        {
            let raw = name.strip_suffix('\t').unwrap_or(name);
            if raw != "/dev/null" {
                let Some(path) = file_name(raw) else { return c };
                c.path = path;
            }
            if line.starts_with("--- ") {
                has_old = true;
                continue;
            }
            if has_old && matches!(header, Cow::Borrowed(_)) {
                if content_only {
                    let prefix = if raw.starts_with("\"b/") { "\"a" } else { "a" };
                    let Some(tail) = raw.get(prefix.len()..) else {
                        return c;
                    };
                    let before = format!("{prefix}{tail}");
                    let tab = if name.ends_with('\t') { "\t" } else { "" };
                    c.header = format!("diff --git {before} {raw}\n--- {before}{tab}\n{line}\n");
                } else {
                    c.header = header.into_owned();
                }
                return c;
            }
        } else if line.starts_with("Binary files ") {
            add_line(&mut c, LineKind::Place, mark!("Binary file"));
        }
    }
    c
}

fn read_hunk(c: &mut Change, bytes: &[u8], complete: bool) {
    let first = c.runs.len();
    let text = String::from_utf8_lossy(bytes);
    for line in text.split('\n') {
        let kind = match line.as_bytes().first() {
            Some(b'@') if line.starts_with("@@ ") => LineKind::Place,
            Some(b'+') => {
                c.added += 1;
                LineKind::Added
            }
            Some(b'-') => {
                c.removed += 1;
                LineKind::Removed
            }
            Some(b' ') => LineKind::Same,
            Some(b'\\') => match c.runs.last() {
                Some(run) => run.kind,
                None => continue,
            },
            _ => continue,
        };
        add_line(c, kind, line);
    }
    let end = c.runs.len();
    let mut id = String::new();
    if complete
        && !c.header.is_empty()
        && matches!(text, Cow::Borrowed(_))
        && end > first + 1
        && text.ends_with('\n')
        && let Some(body) = bytes.get(c.runs[first].text.len() + 1..)
    {
        let mut hash = blake3::Hasher::new();
        hash.update(format!("{}:{}", c.path.len(), c.path).as_bytes());
        hash.update(body);
        id = hash.finalize().to_hex().to_string();
    }
    c.hunks.push(Hunk {
        end: end as u64,
        bytes: (text.len() - (end - first)) as u64,
        id,
        text: text.into_owned(),
    });
}

fn add_line(c: &mut Change, kind: LineKind, line: &str) {
    if let Some(last) = c.runs.last_mut()
        && last.kind == kind
    {
        last.text.push('\n');
        last.text.push_str(line);
    } else {
        c.runs.push(Run {
            kind,
            text: line.to_owned(),
        });
    }
}

impl Change {
    pub fn patch(&self, h: &Hunk) -> String {
        format!("{}{}", self.header, h.text)
    }
    /// Names the file with what has changed in it, or nothing while that is not known.
    pub fn mark(&self) -> &str {
        &self.fingerprint
    }
    /// Whether its lines have been read and are still here.
    pub fn loaded(&self) -> bool {
        !self.header.is_empty() || self.large
    }
    pub fn summary(&self) -> Change {
        Change {
            path: self.path.clone(),
            added: self.added,
            removed: self.removed,
            extra: self.extra,
            replaced: self.replaced,
            ..Default::default()
        }
    }
    pub fn fold(&mut self) {
        self.runs = Vec::new();
        for h in &mut self.hunks {
            h.text = String::new();
        }
        self.header = String::new();
    }
}
