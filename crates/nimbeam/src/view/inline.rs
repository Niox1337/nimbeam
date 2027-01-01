use super::{
    palettes::{ACCENT, Tone},
    typeset,
};
use crate::terminal::locate::is_url_stop;
use cpui::{Font, FontKind, FontSystem, FontWeight};
use std::{borrow::Cow, cell::RefCell, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

pub use crate::{Files, local_file, web};

#[derive(Clone, Copy, Debug)]
pub struct Address {
    pub start: usize,
    pub end: usize,
    pub label: usize,
    pub to: usize,
    pub name: usize,
    pub stop: usize,
}
impl Address {
    fn plain(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            label: start,
            to: end,
            name: start,
            stop: end,
        }
    }
}
pub fn address_end(text: &str, start: usize) -> usize {
    let mut depth = 0usize;
    let mut brackets = 0usize;
    for (offset, b) in text.as_bytes()[start..].iter().copied().enumerate() {
        let i = start + offset;
        match b {
            b'[' => brackets += 1,
            b']' if brackets > 0 && !text[i + 1..].starts_with('(') => brackets -= 1,
            b'(' => depth += 1,
            b')' if depth > 0 => depth -= 1,
            27 | b'<' | b'>' | b'"' | b'\'' | b'`' | b']' | b')' => return i,
            _ if b.is_ascii_whitespace() => return i,
            _ => {}
        }
    }
    text.len()
}
pub fn address_trim(text: &str, start: usize, stop: usize) -> usize {
    start
        + text[start..stop]
            .trim_end_matches(['.', ',', ':', '!', '?', ';'])
            .len()
}
pub fn address_name(text: &str, a: Address) -> Cow<'_, str> {
    let name = text.get(a.name..a.stop).unwrap_or_default();
    if a.name != a.start {
        return name.into();
    }
    if let Some((s, suffix)) = name.strip_prefix("@\"").and_then(|s| s.rsplit_once('"')) {
        return Cow::Owned(s.replace("\\\"", "\"").replace("\\\\", "\\") + suffix);
    }
    name.strip_prefix('@').unwrap_or(name).into()
}

/// The target of a link that starts at `start`, and the end of the link.
fn target(text: &str, start: usize) -> Option<(Range<usize>, usize)> {
    let (from, stop, close) = if text[start..].starts_with('<') {
        let from = start + 1;
        let stop = from + text[from..].find(['<', '>', '\n'])?;
        (from, stop, ">)")
    } else {
        (start, address_end(text, start), ")")
    };
    let end = stop + close.len();
    text[stop..].starts_with(close).then_some((from..stop, end))
}
pub fn addresses(text: &str, md: bool) -> Vec<Address> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut invalid_until = 0;
    let bytes = text.as_bytes();
    while let Some(&b) = bytes.get(i) {
        if md && b == b'[' && i >= invalid_until {
            let mid = text[i..].find("](").map_or(text.len(), |j| i + j);
            invalid_until = mid;
            if mid < text.len()
                && let Some((name, end)) = target(text, mid + 2)
            {
                out.push(Address {
                    start: i,
                    end,
                    label: i + 1,
                    to: mid,
                    name: name.start,
                    stop: name.end,
                });
                i = end;
                continue;
            }
        }
        if text[i..].starts_with("](")
            && let Some((name, end)) = target(text, i + 2)
        {
            out.push(Address::plain(name.start, name.end));
            i = end;
            continue;
        }
        if b == b'(' || b == b'[' || b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if text[i..].starts_with("@\"") {
            let mut j = i + 2;
            while let Some(&c) = bytes.get(j) {
                if c == b'"' {
                    break;
                }
                j += if c == b'\\' { 2 } else { 1 };
            }
            if j < text.len() {
                let mut end = j + 1;
                if bytes.get(end) == Some(&b'#') {
                    let stop = address_trim(text, end, address_end(text, end));
                    if nimbeam_core::line_fragment(&text[i..stop]).is_some() {
                        end = stop
                    }
                }
                out.push(Address::plain(i, end));
                i = end;
                continue;
            }
        }
        let mut add = |from: usize, mut stop: usize| {
            let part = &text[from..stop];
            if part.starts_with("http://") || part.starts_with("https://") {
                stop = part.find(is_url_stop).map_or(stop, |n| from + n)
            }
            let end = address_trim(text, from, stop);
            if end > from {
                out.push(Address::plain(from, end))
            }
            stop
        };
        let stop = add(i, address_end(text, i));
        if stop == i {
            i += 1;
            continue;
        }
        // The parts follow the whole name and are links only where it is none.
        let mut from = i;
        for (n, c) in text[i..stop].char_indices() {
            let at = i + n;
            if "，。、；：！？".contains(c) {
                add(from, at);
                from = at + c.len_utf8()
            } else if c == '@' && n > 0 && !bytes[at - 1].is_ascii() {
                add(from, at);
                from = at
            }
        }
        if from > i && text[from..].starts_with("@\"") {
            i = from;
            continue;
        }
        if from > i {
            add(from, stop);
        }
        i = stop;
    }
    out
}

pub fn web_addresses(text: &str) -> Vec<Address> {
    let mut out = Vec::new();
    let mut from = 0;
    let bytes = text.as_bytes();
    while let Some(at) = text[from..].find("://") {
        let colon = from + at;
        let mut start = colon;
        while start > 0 && bytes[start - 1].is_ascii_alphabetic() {
            start -= 1
        }
        from = colon + 3;
        if start > 0
            && (bytes[start - 1].is_ascii_alphanumeric() || b"_/.-".contains(&bytes[start - 1]))
        {
            continue;
        }
        if !["http", "https"]
            .iter()
            .any(|s| text[start..colon].eq_ignore_ascii_case(s))
        {
            continue;
        }
        let stop = address_end(text, start);
        let end = text[start..stop].find(is_url_stop);
        from = end.map_or(stop, |n| start + n);
        let mut end = address_trim(text, start, from);
        if text[..start].ends_with("**") && text[..end].ends_with("**") {
            end -= 2
        }
        out.push(Address::plain(start, end));
    }
    out
}

/// How a part of a line differs from the text around it, besides its colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub strong: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// The text is a formula between dollar signs.
    pub math: bool,
}
impl Marks {
    fn font_like_base(self) -> bool {
        !(self.strong || self.italic || self.code || self.math)
    }
    pub fn font(self, base: Font) -> Font {
        let mut font = if self.code {
            Font::new(FontKind::Mono, base.size).weight(base.weight)
        } else {
            base
        };
        if self.strong {
            font = font.weight(FontWeight::SEMIBOLD)
        }
        font.italic |= self.italic;
        font
    }
}
pub struct Run {
    pub range: Range<usize>,
    pub style: Tone,
    pub link: Box<str>,
    pub marks: Marks,
}

/// A part of a line with one font. A formula is never divided between two lines.
pub struct Part<'a> {
    pub range: Range<usize>,
    pub font: Font,
    pub formula: Option<&'a Run>,
}
impl Part<'_> {
    /// The width of the part. That of a formula counts at its first byte.
    pub fn width(&self, fonts: &FontSystem, text: &str) -> f32 {
        match self.formula {
            Some(run) if self.range.start > run.range.start || self.range.is_empty() => 0.,
            Some(run) => run.formula(fonts, text, self.font).width,
            None => fonts.measure(self.font, text.get(self.range.clone()).unwrap_or_default()),
        }
    }
}
impl Run {
    pub fn formula(&self, fonts: &FontSystem, text: &str, font: Font) -> Rc<typeset::Drawing> {
        let source = text.get(self.range.clone()).unwrap_or_default();
        let tex = source.strip_prefix('$').and_then(|s| s.strip_suffix('$'));
        typeset::formula(fonts, tex.unwrap_or(source), font)
    }
}

/// The parts of `range`. Without runs it is one part.
pub fn spans(runs: &[Run], range: Range<usize>, font: Font) -> impl Iterator<Item = Part<'_>> + '_ {
    let whole = runs.is_empty().then(|| Part {
        range: range.clone(),
        font,
        formula: None,
    });
    let start = runs.partition_point(|r| r.range.end <= range.start);
    whole.into_iter().chain(
        runs[start..]
            .iter()
            .take_while(move |r| r.range.start < range.end)
            .map({
                let range = range.clone();
                move |r| Part {
                    range: r.range.start.max(range.start)..r.range.end.min(range.end),
                    font: r.marks.font(font),
                    formula: r.marks.math.then_some(r),
                }
            }),
    )
}

/// Moves the items to memory of their size, since shrinking in place may keep all of it.
pub(super) fn exact<T>(items: &mut Vec<T>) {
    if items.capacity() > items.len() {
        let mut moved = Vec::with_capacity(items.len());
        moved.append(items);
        *items = moved
    }
}

#[derive(Default)]
pub struct Inline {
    pub text: String,
    pub runs: Vec<Run>,
    layout: RefCell<Option<Box<Layout>>>,
}
struct Layout {
    width: f32,
    font: Font,
    revision: u64,
    rows: Vec<Range<usize>>,
}
impl Inline {
    pub fn plain(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            ..Self::default()
        }
    }
    pub fn new(text: String, runs: Vec<Run>) -> Self {
        Self {
            text,
            runs,
            ..Self::default()
        }
    }
    /// The runs, unless every one has the font of the line.
    pub(super) fn styled(&self) -> &[Run] {
        if self.runs.iter().all(|r| r.marks.font_like_base()) {
            &[]
        } else {
            &self.runs
        }
    }
    pub(super) fn push(&mut self, text: &str, style: Tone, link: &str, marks: Marks) {
        if text.is_empty() {
            return;
        }
        let at = self.text.len();
        self.text.push_str(text);
        match self.runs.last_mut() {
            Some(last)
                if last.style == style
                    && &*last.link == link
                    && last.marks == marks
                    && !marks.math =>
            {
                last.range.end = self.text.len()
            }
            _ => self.runs.push(Run {
                range: at..self.text.len(),
                style,
                link: link.into(),
                marks,
            }),
        }
    }
    fn formulas(&self, end: usize) -> impl Iterator<Item = &Range<usize>> {
        let runs = self.runs.iter().map(|r| (&r.range, r.marks.math));
        runs.filter_map(move |(range, math)| (math && range.start < end).then_some(range))
    }
    /// The text with a letter for each byte of a formula, which keeps a formula in one line.
    fn solid(&self) -> Cow<'_, str> {
        let mut text = Cow::Borrowed(self.text.as_str());
        for range in self.formulas(usize::MAX) {
            text.to_mut()
                .replace_range(range.clone(), &"x".repeat(range.len()))
        }
        text
    }
    pub(super) fn shrink(&mut self) {
        if self.text.capacity() > self.text.len() {
            self.text = self.text.as_str().to_owned()
        }
        exact(&mut self.runs)
    }
    pub(super) fn resume(&mut self, old: Self) {
        if self.text.starts_with(&old.text)
            && self
                .runs
                .iter()
                .take_while(|r| r.range.start < old.text.len())
                .map(|r| (r.range.start, r.marks))
                .eq(old.runs.iter().map(|r| (r.range.start, r.marks)))
            && self.formulas(old.text.len()).eq(old.formulas(usize::MAX))
            && let Some(mut layout) = old.layout.into_inner()
        {
            // Rewrap the final word and any punctuation that can join it.
            if self.text.len() != old.text.len() {
                layout.rows.pop();
                while let Some(row) = layout.rows.last() {
                    let Some(before) = old.text.get(..row.end) else {
                        layout.rows.clear();
                        break;
                    };
                    if (before.ends_with(' ') && !old.text[row.end..].starts_with('\n'))
                        || (breaks_anywhere(&old.text[row.end..])
                            && piece_end(&old.text, row.end) < old.text.len())
                    {
                        break;
                    }
                    layout.rows.pop();
                }
            }
            self.layout = RefCell::new(Some(layout));
        }
    }
    pub(super) fn layout(
        &self,
        fonts: &FontSystem,
        font: Font,
        width: f32,
        revision: u64,
    ) -> std::cell::Ref<'_, [Range<usize>]> {
        let runs = self.styled();
        let measure = |range: Range<usize>| -> f32 {
            spans(runs, range, font)
                .map(|part| {
                    let advance = part.width(fonts, &self.text);
                    if part.formula.is_some() {
                        advance.min((width - 1.).max(1.))
                    } else {
                        advance
                    }
                })
                .sum()
        };
        let mut cache = self.layout.borrow_mut();
        if !cache
            .as_ref()
            .is_some_and(|l| l.font == font && l.width == width && l.revision == revision)
        {
            let rows = flow(&self.solid(), 0, width, measure);
            *cache = Some(Box::new(Layout {
                width,
                font,
                revision,
                rows,
            }));
        }
        if let Some(l) = cache.as_mut() {
            let start = l.rows.last().map_or(0, |r| r.end);
            if start < self.text.len() {
                l.rows.extend(flow(&self.solid(), start, width, measure));
            }
        }
        drop(cache);
        std::cell::Ref::map(self.layout.borrow(), |cache| {
            cache.as_ref().map_or(&[][..], |l| l.rows.as_slice())
        })
    }
}
pub fn inline_runs(text: &str, files: &Files, base: Tone, ranges: Vec<Address>) -> Inline {
    let mut out = Inline::default();
    add_text(&mut out, text, files, base, Marks::default(), ranges);
    if out.runs.iter().all(|r| r.link.is_empty()) {
        return Inline::plain(text);
    }
    out
}
/// Adds text and makes the addresses in it that can be opened links.
pub(super) fn add_text(
    out: &mut Inline,
    text: &str,
    files: &Files,
    base: Tone,
    marks: Marks,
    ranges: Vec<Address>,
) {
    let mut from = 0;
    for a in ranges {
        let link = address_name(text, a);
        if !files.links.contains(link.as_ref()) && !web(&link) {
            continue;
        }
        let (Some(before), Some(label)) = (text.get(from..a.start), text.get(a.label..a.to)) else {
            continue;
        };
        out.push(before, base, "", marks);
        out.push(
            if label.is_empty() { &link } else { label },
            ACCENT,
            &link,
            marks,
        );
        from = a.end;
    }
    out.push(text.get(from..).unwrap_or_default(), base, "", marks)
}
pub fn inline_text(text: &str, files: &Files, style: Tone) -> Inline {
    if files.links.is_empty() && !text.contains("://") {
        return Inline::plain(text);
    }
    inline_runs(text, files, style, addresses(text, false))
}

const CLOSERS: &str = "，。、；：！？）》」』】〉〕”’…,.;:!?)]";
const OPENERS: &str = "（《「『【〈〔“‘";
fn breaks_anywhere(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c >= '\u{2e80}')
}
fn piece_end(text: &str, from: usize) -> usize {
    let mut gs = text[from..].graphemes(true).peekable();
    let Some(mut first) = gs.next() else {
        return from;
    };
    let mut end = from + first.len();
    if OPENERS.contains(first)
        && let Some(g) = gs.next()
    {
        first = g;
        end += g.len()
    }
    if !breaks_anywhere(first) && !matches!(first, " " | "\n") && !OPENERS.contains(first) {
        while let Some(g) =
            gs.next_if(|g| *g != " " && *g != "\n" && !breaks_anywhere(g) && !OPENERS.contains(*g))
        {
            end += g.len()
        }
    }
    while let Some(g) = gs.next_if(|g| CLOSERS.contains(*g)) {
        end += g.len()
    }
    while let Some(g) = gs.next_if_eq(&" ") {
        end += g.len()
    }
    end
}
pub(crate) fn flow(
    text: &str,
    start: usize,
    width: f32,
    measure: impl Fn(Range<usize>) -> f32,
) -> Vec<Range<usize>> {
    let limit = (width - 1.).max(1.);
    let mut rows = Vec::new();
    let (mut start, mut from, mut x) = (start, start, 0.);
    // Where the pieces of the row after its first one start.
    let mut cuts = Vec::new();
    // A quote is wider beside Chinese text than in a piece of its own, so a row counts as a whole.
    let close = |start: usize, mut end: usize, cuts: &mut Vec<usize>| {
        while measure(start..start + text[start..end].trim_end_matches(' ').len()) > limit
            && let Some(cut) = cuts.pop()
        {
            end = cut
        }
        cuts.clear();
        end
    };
    loop {
        let done = from >= text.len();
        if done || text[from..].starts_with('\n') {
            let end = close(start, from, &mut cuts);
            rows.push(start..end);
            if end < from {
                from = end
            } else if done {
                break;
            } else {
                from += 1
            }
            start = from;
            x = 0.;
            continue;
        }
        let end = piece_end(text, from);
        let piece = &text[from..end];
        let w = measure(from..end);
        let fits = |x: f32| {
            x + w <= limit
                || (piece.ends_with(' ')
                    && x + measure(from..from + piece.trim_end_matches(' ').len()) <= limit)
        };
        if !fits(x) && from > start {
            let end = close(start, from, &mut cuts);
            rows.push(start..end);
            (start, from, x) = (end, end, 0.);
            continue;
        }
        if from > start {
            cuts.push(from)
        }
        if !fits(x) {
            let mut separator = None;
            for (i, g) in piece.grapheme_indices(true) {
                let advance = measure(from + i..from + i + g.len());
                if x + advance > limit && start < from + i {
                    let (at, used) = separator.take().unwrap_or((from + i, x));
                    rows.push(start..at);
                    start = at;
                    cuts.clear();
                    x -= used;
                }
                x += advance;
                if matches!(g, "/" | "\\") && i > 0 {
                    separator = Some((from + i + g.len(), x));
                }
            }
        } else {
            x += w
        }
        from = end;
    }
    rows
}

#[cfg(test)]
#[test]
fn no_row_is_wider_than_its_room_as_a_whole() {
    let fonts = FontSystem::new(&cpui::FontSet::default()).expect("fonts");
    let text = "标题：建议区分“已装桌面版但未装 CLI”的情况并给出安装指引（Antigravity / Claude）";
    for weight in [FontWeight::NORMAL, FontWeight::SEMIBOLD] {
        let font = Font::new(FontKind::Ui, 14.).weight(weight);
        for width in 120..640 {
            let width = width as f32;
            let rows = flow(text, 0, width, |r| fonts.measure(font, &text[r]));
            let wide = |r: &Range<usize>| fonts.measure(font, text[r.clone()].trim_end()) > width;
            assert!(!rows.iter().any(wide), "{width}");
            assert!(rows[0].start == 0 && rows.last().is_some_and(|r| r.end == text.len()));
            assert!(rows.windows(2).all(|r| r[0].end == r[1].start));
        }
    }
}
#[cfg(test)]
#[test]
fn chinese_text_beside_a_link_breaks_between_characters_and_keeps_its_punctuation() {
    let text = "看（文件），再改 a.py，good. “CLI”（by me）完";
    let mut parts = Vec::new();
    let mut from = 0;
    while from < text.len() {
        let end = piece_end(text, from);
        assert!(end > from);
        parts.push(&text[from..end]);
        from = end
    }
    assert_eq!(
        parts,
        [
            "看",
            "（文",
            "件），",
            "再",
            "改 ",
            "a.py，",
            "good. ",
            "“CLI”",
            "（by ",
            "me）",
            "完"
        ]
    );
    let rows = flow("aa bbbbbb cc", 0, 7., |range| range.len() as f32);
    assert_eq!(rows, [0..3, 3..10, 10..12]);
}
