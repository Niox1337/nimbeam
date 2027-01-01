use super::{GitError, Repository};
use nimbeam_locale::{mark, t};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fixed: bool,
}

/// A part of a file that the user changes by hand in the review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HunkEdit {
    header: String,
    fixed: bool,
    /// The line of the file at which the hunk begins.
    start: u64,
    /// The number of lines before and after the part.
    around: u64,
    before: String,
    after: String,
    old: String,
    count: u64,
    crlf: bool,
    /// The file ends with the part and has no line feed there.
    open: bool,
    pub text: String,
}

fn patch_line(mark: char, text: &str, open: bool) -> String {
    let open = if open {
        "\\ No newline at end of file\n"
    } else {
        ""
    };
    format!("{mark}{text}\n{open}")
}

fn hunk_start(place: &str) -> Option<u64> {
    place
        .split_once(" +")?
        .1
        .split([',', ' '])
        .next()?
        .parse()
        .ok()
}

/// Lines on one side of a patch, including their original line endings.
fn side(body: &[u8], sign: u8) -> Vec<&[u8]> {
    let mut lines = body.split_inclusive(|&b| b == b'\n').peekable();
    let mut out = Vec::new();
    while let Some(line) = lines.next() {
        if line[0] == sign || line[0] == b' ' {
            let mut text = &line[1..];
            if lines.peek().is_some_and(|next| next.starts_with(b"\\")) {
                text = text.strip_suffix(b"\n").unwrap_or(text)
            }
            out.push(text)
        }
    }
    out
}

const FIXED: &str = "nimbeam-fixed-position\n";

fn patch_position(
    file: &[&[u8]],
    old: &[&[u8]],
    start: usize,
    body: &str,
    fixed: bool,
) -> Option<usize> {
    let lines = body.split_terminator('\n').filter(|l| !l.starts_with('\\'));
    let before = lines.clone().take_while(|l| l.starts_with(' ')).count();
    let after = lines.rev().take_while(|l| l.starts_with(' ')).count();
    if before + after == 0 {
        return (file == old).then_some(0);
    }
    let here = file.get(start..).unwrap_or_default();
    if here.starts_with(old) {
        return Some(start);
    }
    let tail = old.len() - after;
    if fixed
        || before > 0 && here.starts_with(&old[..before])
        || after > 0 && here.get(tail..old.len()) == Some(&old[tail..])
    {
        return None;
    }
    // A copy can still have the same surroundings after its middle has changed.
    let unique = |part: &[&[u8]]| {
        !part.is_empty()
            && file
                .windows(part.len())
                .filter(|w| *w == part)
                .nth(1)
                .is_none()
    };
    let at = file.windows(old.len()).position(|part| part == old)?;
    (unique(&old[..before]) || unique(&old[tail..])).then_some(at)
}

impl Repository {
    pub(super) fn checked_patch(&self, text: &str, reverse: bool) -> Result<Vec<u8>, GitError> {
        let changed = || GitError::new(t!("The file changed. Refresh Changes."));
        let fixed = text.starts_with(FIXED);
        let text = text.strip_prefix(FIXED).unwrap_or(text);
        let (header, hunk) = text.split_at(boundary(text.as_bytes(), b"\n@@ "));
        let (place, body) = hunk.split_once('\n').ok_or_else(changed)?;
        let change = read_header(header.as_bytes());
        if !change.has_file() || header.contains("\n--- /dev/null\n") {
            return Ok(text.as_bytes().to_vec());
        }
        let start = hunk_start(place).ok_or_else(changed)?.saturating_sub(1) as usize;
        let (remove, add) = if reverse { (b'+', b'-') } else { (b'-', b'+') };
        let old = side(body.as_bytes(), remove);
        let new = side(body.as_bytes(), add);
        // Git reads the working file with its line ending and clean conversions.
        let args = [
            "diff",
            "--no-index",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--text",
            "--",
            "/dev/null",
            &change.path,
        ];
        let diff = self.output(&args, "", true, None)?.stdout;
        let current = &diff[boundary(&diff, b"\n@@ ")..];
        let file = side(current, b'+');
        let at = patch_position(&file, &old, start, body, fixed).ok_or_else(changed)?;
        // Include the rest of the file as context so Git cannot pick another copy.
        let extra = file.len() - old.len();
        let (minus, plus) = if reverse {
            (new.len(), old.len())
        } else {
            (old.len(), new.len())
        };
        let mut out =
            format!("{header}@@ -1,{} +1,{} @@\n", minus + extra, plus + extra).into_bytes();
        let context = |out: &mut Vec<u8>, lines: &[&[u8]]| {
            for line in lines {
                out.push(b' ');
                out.extend_from_slice(line);
                if !line.ends_with(b"\n") {
                    out.extend_from_slice(b"\n\\ No newline at end of file\n")
                }
            }
        };
        context(&mut out, &file[..at]);
        out.extend_from_slice(body.as_bytes());
        context(&mut out, &file[at + old.len()..]);
        Ok(out)
    }
}

impl HunkEdit {
    pub fn line(&self) -> u64 {
        self.start
            .saturating_add(self.before.lines().count() as u64)
            .max(1)
    }

    pub fn same_place(&self, other: &Self) -> bool {
        self.start == other.start
            && self.header == other.header
            && self.before == other.before
            && self.after == other.after
    }

    fn replacement(&self, mark: char, text: &str) -> (u64, String) {
        let mut out = String::new();
        let mut count = 0;
        let mut lines = text.split('\n').filter(|_| !text.is_empty()).peekable();
        while let Some(line) = lines.next() {
            let open = self.open && lines.peek().is_none();
            let end = if self.crlf && !open { "\r" } else { "" };
            out.push_str(&patch_line(mark, &format!("{line}{end}"), open));
            count += 1;
        }
        (count, out)
    }

    pub fn saved(&mut self, text: &str) {
        (self.count, self.old) = self.replacement('-', text);
        self.text = text.into();
    }

    /// The patch that puts `text` in the place of the part. An empty text removes its lines.
    pub fn patch(&self, text: &str) -> String {
        let (count, added) = self.replacement('+', text);
        let (old, new) = (self.around + self.count, self.around + count);
        let prefix = if self.fixed { FIXED } else { "" };
        format!(
            "{prefix}{}@@ -{},{old} +{},{new} @@\n{}{}{added}{}",
            self.header, self.start, self.start, self.before, self.old, self.after
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub added: u64,
    pub removed: u64,
    pub runs: Vec<Run>,
    pub hunks: Vec<Hunk>,
    pub large: bool,
    pub extra: bool,
    pub(super) replaced: bool,
    pub(super) header: String,
    pub(super) fingerprint: String,
    #[serde(skip)]
    pub(super) right_blob: String,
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
        let mut ids = HashSet::new();
        let mut blocks = HashMap::new();
        change.fingerprint = blake3::hash(file).to_hex().to_string();
        while !hunks.is_empty() {
            let (hunk, next) = hunks.split_at(boundary(hunks, b"\n@@ "));
            let index = change.hunks.len();
            read_hunk(
                &mut change,
                hunk,
                !next.is_empty() || !last || !cut,
                &mut ids,
            );
            if (index > 0 || !next.is_empty())
                && let Some(other) = blocks.insert(side(hunk, b'+'), index)
            {
                change.hunks[other].fixed = true;
                change.hunks[index].fixed = true;
            }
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

/// The header of a patch that only changes lines of the file with this name.
fn plain_header(name: &str) -> Option<String> {
    let raw = name.strip_suffix('\t').unwrap_or(name);
    let prefix = if raw.starts_with("\"b/") { "\"a" } else { "a" };
    let before = format!("{prefix}{}", raw.get(prefix.len()..)?);
    let tab = if name.ends_with('\t') { "\t" } else { "" };
    Some(format!(
        "diff --git {before} {raw}\n--- {before}{tab}\n+++ {name}\n"
    ))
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
        if let Some(index) = line.strip_prefix("index ")
            && let Some((_, right)) = index.split_once("..")
        {
            c.right_blob = right.split(' ').next().unwrap_or_default().into();
        } else if let Some(path) = line.strip_prefix("rename to ") {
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
                    let Some(plain) = plain_header(name) else {
                        return c;
                    };
                    c.header = plain;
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

fn read_hunk(c: &mut Change, bytes: &[u8], complete: bool, ids: &mut HashSet<blake3::Hash>) {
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
        let mut digest = hash.finalize();
        if !ids.insert(digest) {
            hash.update(c.runs[first].text.as_bytes());
            digest = hash.finalize();
        }
        id = digest.to_hex().to_string();
    }
    c.hunks.push(Hunk {
        end: end as u64,
        bytes: (text.len() - (end - first)) as u64,
        id,
        text: text.into_owned(),
        fixed: false,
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
    pub(super) fn check_copies(&mut self, text: &str) {
        let lines: Vec<_> = text.lines().collect();
        let mut positions = HashMap::new();
        for (i, &line) in lines.iter().enumerate() {
            positions.entry(line).or_insert_with(Vec::new).push(i);
        }
        for h in self.hunks.iter_mut().filter(|h| !h.fixed) {
            let block: Vec<_> = h
                .text
                .lines()
                .filter_map(|l| l.strip_prefix([' ', '+']))
                .collect();
            let Some((offset, places)) = block
                .iter()
                .enumerate()
                .filter_map(|(i, line)| Some((i, positions.get(line)?)))
                .min_by_key(|(_, places)| places.len())
            else {
                continue;
            };
            let copies = places.iter().filter_map(|i| i.checked_sub(offset));
            h.fixed = copies
                .filter(|&i| lines[i..].starts_with(&block))
                .nth(1)
                .is_some();
        }
    }
    pub fn patch(&self, h: &Hunk) -> String {
        let prefix = if h.fixed { FIXED } else { "" };
        format!("{prefix}{}{}", self.header, h.text)
    }
    pub fn raw_patch(&self, h: &Hunk) -> String {
        format!("{}{}", self.header, h.text)
    }
    pub fn has_context(&self) -> bool {
        self.has_file()
            && !self.extra
            && !self.hunks.is_empty()
            && !self.header.contains("\n--- /dev/null\n")
    }
    /// Whether the change leaves a regular file.
    pub fn has_file(&self) -> bool {
        let special = |l: &str| l.ends_with(" 120000") || l.ends_with(" 160000");
        !self.header.ends_with("+++ /dev/null\n") && !self.header.lines().any(special)
    }
    /// The lines of a hunk from its first change to its last one as they are in the file now.
    /// None for a file that is gone, is no regular file or has mixed line ends.
    pub fn edit(&self, h: &Hunk) -> Option<HunkEdit> {
        let name = self.header.lines().find_map(|l| l.strip_prefix("+++ "))?;
        if !self.has_file() {
            return None;
        }
        let (place, body) = h.text.split_once('\n')?;
        let start = hunk_start(place)?;
        let mut lines: Vec<(u8, &str, bool)> = Vec::new();
        for line in body.split_terminator('\n') {
            match *line.as_bytes().first()? {
                b'\\' => lines.last_mut()?.2 = true,
                kind => lines.push((kind, &line[1..], false)),
            }
        }
        let first = lines.iter().position(|l| l.0 != b' ')?;
        let last = lines.iter().rposition(|l| l.0 != b' ')?;
        let (before, rest) = lines.split_at(first);
        let (changed, after) = rest.split_at(last + 1 - first);
        let old: Vec<_> = changed.iter().filter(|l| l.0 != b'-').collect();
        let now = before.iter().chain(old.iter().copied()).chain(after);
        // The last line of a file may have no end at all.
        let mut whole = now.clone().filter(|l| !l.2).peekable();
        let crlf = whole.peek().is_some() && whole.all(|l| l.1.ends_with('\r'));
        let end = if crlf { "\r" } else { "" };
        let plain = |l: &(u8, &'_ str, bool)| {
            let cut = if l.2 { 0 } else { end.len() };
            l.1.len() - cut
        };
        if now.clone().any(|l| l.1[..plain(l)].contains('\r')) {
            return None;
        }
        let context = |lines: &[(u8, &str, bool)]| {
            let lines = lines.iter().map(|l| patch_line(' ', l.1, l.2));
            lines.collect::<String>()
        };
        let text: Vec<_> = old.iter().map(|l| &l.1[..plain(l)]).collect();
        Some(HunkEdit {
            header: plain_header(name)?,
            fixed: h.fixed,
            start,
            around: (before.len() + after.len()) as u64,
            before: context(before),
            after: context(after),
            old: old.iter().map(|l| patch_line('-', l.1, l.2)).collect(),
            count: old.len() as u64,
            crlf,
            open: old.last().is_some_and(|l| l.2),
            text: text.join("\n"),
        })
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
        self.right_blob = String::new();
    }
}
