use super::{
    chart::{Chart, XYChart, number},
    code::code_line,
    inline::{Files, Inline, Marks, add_text, addresses, exact, inline_text, web},
    palettes::*,
};
use crate::lexer::LexState;
use nimbeam_core::{Media, media};
use nimbeam_locale::t;
use plinth_markdown::{self as md, Alert, Align, ParseOptions, Style};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use winc_preview::markdown::mermaid::{self, Diagram};

pub(crate) const STEP: f32 = 16.;
const LONG: usize = 2048;

pub struct Table {
    pub count: usize,
    pub align: Vec<Align>,
    pub numeric: Vec<bool>,
    pub(super) chart: Option<Chart>,
    pub plotted: Cell<bool>,
    pub(super) widths: RefCell<Option<(Measure, Vec<f32>)>>,
}

impl Table {
    pub(crate) fn stacked(&self) -> bool {
        !self.plotted.get()
            && self
                .widths
                .borrow()
                .as_ref()
                .is_some_and(|(_, widths)| widths.is_empty())
    }
    fn new(rows: &[Block], mut align: Vec<Align>, head: bool) -> Self {
        let data = &rows[usize::from(head)..];
        let numeric: Vec<_> = (0..align.len())
            .map(|i| {
                let mut found = false;
                for row in data {
                    let value = row.cells[i].text.trim();
                    if !value.is_empty() {
                        if number(value).is_none() {
                            return false;
                        }
                        found = true
                    }
                }
                found
            })
            .collect();
        for (a, &n) in align.iter_mut().zip(&numeric) {
            if n && *a == Align::None {
                *a = Align::Right
            }
        }
        let chart = if head {
            Chart::read(rows, &numeric)
        } else {
            None
        };
        Self {
            count: rows.len(),
            align,
            numeric,
            chart,
            plotted: Cell::new(false),
            widths: RefCell::default(),
        }
    }
}

/// Reads rectangular records with doubled quotes and embedded newlines.
fn records(text: &str, separator: char) -> Option<Vec<Vec<Inline>>> {
    if text.len() > 256 * 1024 || text.contains('\0') {
        return None;
    }
    let mut chars = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .chars()
        .peekable();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut columns = 0;
    loop {
        let mut value = String::new();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                let c = chars.next()?;
                if c == '"' && chars.next_if_eq(&'"').is_none() {
                    break;
                }
                value.push(c);
            }
        } else {
            while let Some(c) =
                chars.next_if(|&c| c != separator && !matches!(c, '\r' | '\n' | '"'))
            {
                value.push(c);
            }
        }
        if row.len() >= 32 || value.len() > 8192 {
            return None;
        }
        row.push(Inline::new(value, Vec::new()));
        match chars.next() {
            Some(c) if c == separator => continue,
            Some('\r') => {
                chars.next_if_eq(&'\n');
            }
            Some('\n') | None => {}
            _ => return None,
        }
        if rows.is_empty() {
            columns = row.len()
        }
        if columns < 2
            || row.len() != columns
            || rows.len() >= 1024
            || (rows.len() + 1) * columns > 8192
        {
            return None;
        }
        rows.push(std::mem::take(&mut row));
        if chars.peek().is_none() {
            break;
        }
    }
    (rows.len() > 1).then_some(rows)
}

pub(super) fn spreadsheet(rows: &[Block], separator: char) -> String {
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            out.push_str(if separator == ',' { "\r\n" } else { "\n" })
        }
        for (j, cell) in row.cells.iter().enumerate() {
            if j > 0 {
                out.push(separator)
            }
            let value = cell.text.as_str();
            let clean = value.trim_start_matches(|c: char| {
                c.is_whitespace() || c.is_control() || matches!(c, '\u{feff}' | '\u{200b}')
            });
            let dangerous = clean.starts_with(['=', '@', '＝', '＋', '－', '＠'])
                || clean.starts_with(['+', '-']) && number(clean).is_none();
            let quoted = value.contains([separator, '"', '\r', '\n']);
            if quoted {
                out.push('"')
            }
            if dangerous {
                out.push('\'')
            }
            for c in value.chars() {
                if c == '"' {
                    out.push('"')
                }
                out.push(c)
            }
            if quoted {
                out.push('"')
            }
        }
    }
    out
}

#[derive(Clone, Copy, Default)]
pub(super) enum Marker {
    #[default]
    Plain,
    Ordered(u8),
    Alert(Alert),
    Footnote,
}

pub struct DiagramView {
    pub(super) chart: Option<Box<XYChart>>,
}

pub enum Kind {
    /// A line in the given colour, without a gap before it.
    Line(super::palettes::Tone),
    /// A changed line of code, on the colour of its side.
    Diff(super::palettes::Tone),
    Heading(u8),
    Paragraph,
    /// An item with its mark in the first cell.
    List,
    Task(bool),
    Rule,
    Table {
        head: bool,
        first: usize,
        table: Option<Box<Table>>,
    },
    Code {
        first: usize,
    },
    Formula,
    Diagram(DiagramView),
    /// A picture, a video or a sound with its link. The cell holds the name.
    Media(Media, String),
}
pub struct Block {
    pub kind: Kind,
    pub cells: Vec<Inline>,
    /// The number of quotes around it.
    pub quotes: usize,
    pub inset: f32,
    pub(super) marker: Marker,
}
impl Block {
    pub fn one(kind: Kind, body: Inline) -> Self {
        Self {
            kind,
            cells: vec![body],
            quotes: 0,
            inset: 0.,
            marker: Marker::Plain,
        }
    }
}

/// The row for a picture, a video or a sound, with the name of its file unless it has another.
pub fn media_row(kind: Media, link: &str, alt: &str) -> Block {
    let name = if link.starts_with("data:") {
        t!("image")
    } else {
        link.rsplit(['/', '\\']).next().unwrap_or(link)
    };
    let name = if alt.is_empty() { name } else { alt };
    Block::one(Kind::Media(kind, link.into()), Inline::plain(name))
}

const OPTIONS: ParseOptions = ParseOptions {
    preserve_line_breaks: true,
    strict_mode: false,
    show_marker_spaces: false,
    highlight: false,
    super_sub: false,
    wiki_links: false,
    footnotes: true,
    callouts: true,
    comments: false,
    math_enabled: true,
    math_single_dollar: true,
    math_latex_delimiters: true,
    emoji: true,
    autolink: true,
    toc: false,
};

/// Whether the dollar sign after `tex` starts the name of a shell variable, as in `$HOME/$USER`.
fn variables(tex: &str, after: &str) -> bool {
    let upper = |c: char| c.is_ascii_uppercase() || c == '_';
    after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && (tex.ends_with(['/', ':', '-', '=', '.', ','])
            || tex.chars().take_while(|&c| upper(c)).count() > 1)
}

fn inline(from: &md::Inline, files: &Files, tone: Tone, strong: bool) -> Inline {
    let mut out = Inline::default();
    let mut images = from.images.iter();
    for (range, style) in from.runs() {
        let target = style
            .link
            .checked_sub(1)
            .and_then(|i| from.links.get(i as usize));
        let target = target.map_or("", String::as_str);
        if target.starts_with("#fnref") {
            continue;
        }
        let link = if web(target) || files.links.contains(target) {
            target
        } else {
            ""
        };
        let marks = Marks {
            strong: strong || style.has(Style::STRONG),
            italic: style.has(Style::EMPHASIS),
            strike: style.has(Style::STRIKE),
            code: style.has(Style::CODE),
            math: false,
        };
        let after = from.text.get(range.end..).unwrap_or_default();
        let text = from.text.get(range).unwrap_or_default();
        if style.has(Style::MATH) {
            let math = !variables(text, after);
            out.push(&format!("${text}$"), tone, link, Marks { math, ..marks });
            continue;
        }
        for (i, piece) in text.split(md::IMAGE_MARK).enumerate() {
            if i > 0
                && let Some(image) = images.next().filter(|image| media(&image.url).is_none())
            {
                let name = if image.alt.is_empty() {
                    &image.url
                } else {
                    &image.alt
                };
                let open = web(&image.url) || files.links.contains(&image.url);
                let link = if open { &image.url } else { link };
                let tone = if link.is_empty() { tone } else { ACCENT };
                out.push(name, tone, link, marks)
            }
            if !link.is_empty() {
                out.push(piece, ACCENT, link, marks)
            } else if files.links.is_empty() && !piece.contains("://") {
                out.push(piece, tone, "", marks)
            } else {
                add_text(&mut out, piece, files, tone, marks, addresses(piece, false))
            }
        }
    }
    out
}

/// Whether the last code block of `source` has no end yet.
fn open_fence(source: &str) -> bool {
    let mut fence = None;
    for line in source.lines() {
        fence_line(&mut fence, line)
    }
    fence.is_some()
}

pub(super) fn fence_line(fence: &mut Option<(char, usize)>, line: &str) {
    let line = line.trim_start_matches(|c: char| " \t>-*+.)".contains(c) || c.is_ascii_digit());
    let Some(c @ ('`' | '~')) = line.chars().next() else {
        return;
    };
    let len = line.bytes().take_while(|&b| b == c as u8).count();
    match *fence {
        None if len >= 3 => *fence = Some((c, len)),
        Some((mark, n)) if mark == c && len >= n && line[len..].trim().is_empty() => *fence = None,
        _ => {}
    }
}

/// Where the rows of nested blocks go.
#[derive(Clone, Copy, Default)]
struct Spot {
    quotes: usize,
    inset: f32,
}
struct Rows<'a> {
    files: &'a Files,
    /// The whole text for the last block, whose end can still be missing.
    source: Option<&'a str>,
    /// Whether a diagram is shown as code until its end is there.
    waits: bool,
    out: &'a mut Vec<Block>,
    languages: &'a mut Vec<(usize, Box<str>)>,
}
impl Rows<'_> {
    fn add(&mut self, at: Spot, kind: Kind, cells: Vec<Inline>) {
        self.out.push(Block {
            kind,
            cells,
            quotes: at.quotes,
            inset: at.inset,
            marker: Marker::Plain,
        })
    }
    fn code(&mut self, at: Spot, text: &str, language: &str, open: &mut Open) {
        let first = self.out.len() - open.lines;
        if !language.is_empty() {
            self.languages.push((first, language.into()));
        }
        let mut rest = text.get(open.from..).unwrap_or_default();
        while let Some((line, after)) = rest.split_once('\n') {
            let body = code_line(line, language, &mut open.state, false);
            self.add(at, Kind::Code { first }, vec![body]);
            open.lines += 1;
            open.from += line.len() + 1;
            rest = after
        }
        let body = code_line(rest, language, &mut open.state.clone(), false);
        self.add(at, Kind::Code { first }, vec![body])
    }
    fn table(&mut self, at: Spot, mut align: Vec<Align>, rows: Vec<Vec<Inline>>, head: bool) {
        let first = self.out.len();
        let columns = rows
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(0)
            .max(align.len())
            .max(1);
        align.resize(columns, Align::None);
        for mut cells in rows {
            cells.resize_with(columns, Inline::default);
            self.add(
                at,
                Kind::Table {
                    head: head && self.out.len() == first,
                    first,
                    table: None,
                },
                cells,
            );
        }
        if self.out.len() > first {
            let info = Table::new(&self.out[first..], align, head);
            if let Kind::Table { table, .. } = &mut self.out[first].kind {
                *table = Some(Box::new(info))
            }
        }
    }
    fn special(&mut self, at: Spot, text: &str, language: &str) -> bool {
        if !matches!(language, "mermaid" | "csv" | "tsv") {
            return false;
        }
        if self.source.is_some_and(open_fence) {
            self.waits = true;
            return false;
        }
        if language != "mermaid" {
            let separator = if language == "csv" { ',' } else { '\t' };
            let Some(rows) = records(text, separator) else {
                return false;
            };
            self.table(at, Vec::new(), rows, true);
            return true;
        }
        let chart = XYChart::read(text).map(Box::new);
        let known = chart.is_some()
            || mermaid::parse(text).is_some_and(|d| !matches!(d, Diagram::Unsupported(_)));
        if known {
            self.add(
                at,
                Kind::Diagram(DiagramView { chart }),
                vec![Inline::plain(text)],
            )
        }
        known
    }
    /// The pictures of a text follow it in rows of their own.
    fn media(&mut self, at: Spot, text: &md::Inline) {
        for image in &text.images {
            if let Some(kind) = media(&image.url) {
                let row = media_row(kind, &image.url, &image.alt);
                self.add(at, row.kind, row.cells)
            }
        }
    }
    fn blocks(&mut self, at: Spot, blocks: &[md::Block]) {
        for block in blocks {
            self.block(at, block)
        }
    }
    fn block(&mut self, at: Spot, block: &md::Block) {
        let tone = if at.quotes > 0 { SOFT } else { INK };
        match block {
            md::Block::Paragraph(text) => {
                let body = inline(text, self.files, tone, false);
                if !body.text.trim().is_empty() {
                    self.add(at, Kind::Paragraph, vec![body])
                }
                self.media(at, text)
            }
            md::Block::Heading(level, text) => {
                let body = inline(text, self.files, tone, true);
                if !body.text.trim().is_empty() {
                    self.add(at, Kind::Heading(*level), vec![body])
                }
                self.media(at, text)
            }
            md::Block::Code { lang, text, .. } => {
                if !self.special(at, text, lang) {
                    self.code(at, text, lang, &mut Open::default())
                }
            }
            md::Block::Math(text, _) => {
                let body = Inline::plain(&format!("$$\n{}\n$$", text.trim()));
                self.add(at, Kind::Formula, vec![body])
            }
            md::Block::Rule(_) => self.add(at, Kind::Rule, vec![]),
            md::Block::Quote(alert, blocks) => {
                let at = Spot {
                    quotes: at.quotes + 1,
                    ..at
                };
                if let Some(alert) = alert {
                    let tone = match alert {
                        Alert::Note | Alert::Important => ACCENT,
                        Alert::Tip => DONE,
                        Alert::Warning => WAIT,
                        Alert::Caution => FAULT,
                    };
                    let mut title = Inline::default();
                    let strong = Marks {
                        strong: true,
                        ..Marks::default()
                    };
                    title.push(alert.title(), tone, "", strong);
                    self.add(at, Kind::Paragraph, vec![title]);
                    self.out.last_mut().unwrap().marker = Marker::Alert(*alert)
                }
                self.blocks(at, blocks)
            }
            md::Block::List(start, items) => {
                let marker = start.map_or(Marker::Plain, |n| {
                    let end = n.saturating_add(items.len().saturating_sub(1) as u64);
                    Marker::Ordered(end.to_string().len() as u8)
                });
                for (i, item) in items.iter().enumerate() {
                    let mark = match start {
                        Some(n) => format!("{}.", n.saturating_add(i as u64)),
                        None => "•".into(),
                    };
                    if item.bare {
                        self.blocks(at, &item.blocks);
                        continue;
                    }
                    self.item(at, &mark, item.task, &item.blocks, marker)
                }
            }
            md::Block::Table(align, rows, head) => {
                let cells = rows
                    .iter()
                    .enumerate()
                    .map(|(i, row)| {
                        row.iter()
                            .map(|c| inline(c, self.files, tone, *head && i == 0))
                            .collect()
                    })
                    .collect();
                self.table(at, align.clone(), cells, *head);
                for cell in rows.iter().flatten() {
                    self.media(at, cell)
                }
            }
            md::Block::Footnote(number, blocks) => {
                self.item(at, &format!("[{number}]"), None, blocks, Marker::Footnote)
            }
            md::Block::Details {
                summary, blocks, ..
            } => {
                let title = inline(summary, self.files, tone, true);
                self.add(at, Kind::Paragraph, vec![title]);
                self.media(at, summary);
                self.blocks(
                    Spot {
                        inset: at.inset + STEP,
                        ..at
                    },
                    blocks,
                )
            }
        }
    }
    fn item(
        &mut self,
        at: Spot,
        mark: &str,
        task: Option<bool>,
        blocks: &[md::Block],
        marker: Marker,
    ) {
        let tone = if at.quotes > 0 { SOFT } else { INK };
        let mut pictures = None;
        let (body, rest) = match blocks {
            [md::Block::Paragraph(text), rest @ ..] => {
                pictures = Some(text);
                (inline(text, self.files, tone, false), rest)
            }
            _ => (Inline::default(), blocks),
        };
        let kind = task.map_or(Kind::List, Kind::Task);
        let mark = match task {
            Some(true) => "[x]",
            Some(false) => "[ ]",
            None => mark,
        };
        self.add(at, kind, vec![Inline::plain(mark), body]);
        self.out.last_mut().unwrap().marker = marker;
        let inner = Spot {
            inset: at.inset + STEP,
            ..at
        };
        if let Some(text) = pictures {
            self.media(inner, text)
        }
        self.blocks(inner, rest)
    }
}

#[derive(Default)]
pub struct Reply {
    pub id: u64,
    pub blocks: Vec<Block>,
    pub(super) long: Vec<usize>,
    pub(super) languages: Vec<(usize, Box<str>)>,
}
impl Reply {
    pub fn new(id: u64) -> Self {
        Self {
            id,
            blocks: Vec::new(),
            long: Vec::new(),
            languages: Vec::new(),
        }
    }
    pub fn code_source(&self, first: usize) -> String {
        self.blocks
            .iter()
            .skip(first)
            .take_while(|block| matches!(block.kind,Kind::Code{first:i} if i==first))
            .filter_map(|block| block.cells.first().map(|body| body.text.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The row for a line that is only the whole path of a picture, a video or a sound.
fn attached(line: &str) -> Option<Block> {
    let path = nimbeam_core::plain(line);
    let drive = matches!(path.as_bytes(), [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic());
    let whole = (path.starts_with('/') || drive) && path.len() < LONG;
    let kind = whole.then(|| media(&path)).flatten()?;
    Some(media_row(kind, &path, ""))
}

/// Each line of a prompt or a fault as a row.
fn lines(id: u64, text: &str, files: &Files, tone: Tone) -> Reply {
    let mut reply = Reply::new(id);
    let plain = |line| Block::one(Kind::Line(tone), inline_text(line, files, tone));
    let row = |line| (tone == INK).then(|| attached(line)).flatten();
    let rows = text.split('\n');
    reply
        .blocks
        .extend(rows.map(|line| row(line).unwrap_or_else(|| plain(line))));
    reply
}

/// What the rows of a text are made from.
#[derive(Clone, Copy)]
pub enum Source<'a> {
    Markdown(&'a str, &'a Files),
    Lines(&'a str, &'a Files, Tone),
    /// The rows are always there.
    Kept,
}
impl Source<'_> {
    fn read(self, id: u64) -> Reply {
        match self {
            Self::Markdown(text, files) => markdown(id, text, files),
            Self::Lines(text, files, tone) => lines(id, text, files, tone),
            Self::Kept => Reply::new(id),
        }
    }
}
/// The number of rows of a text, and the rows themselves while they are in use.
pub struct Shown {
    id: u64,
    count: usize,
    reply: OnceCell<Reply>,
    long: Option<Box<Long>>,
    width: Cell<Option<(Measure, f32)>>,
    /// The last pass that used the rows.
    used: Cell<u64>,
    indexed: Cell<bool>,
}
/// The width, the size of the text and the revision of the look that lines were counted for.
pub(super) type Measure = (f32, f32, u64);
/// The paragraphs that take several rows of the list.
struct Long {
    rows: Vec<usize>,
    /// The number of their lines.
    lines: RefCell<Option<(Measure, Rc<[usize]>)>>,
}
impl Long {
    fn of(rows: Vec<usize>) -> Option<Box<Self>> {
        (!rows.is_empty()).then(|| {
            Box::new(Self {
                rows,
                lines: RefCell::default(),
            })
        })
    }
}
impl Shown {
    pub(super) fn invalidate(&mut self) {
        *self = Self::deferred(self.id)
    }
    pub(super) fn deferred(id: u64) -> Self {
        Self {
            id,
            count: 0,
            reply: OnceCell::new(),
            long: None,
            width: Cell::default(),
            used: Cell::new(0),
            indexed: Cell::new(false),
        }
    }
    pub fn new(reply: Reply) -> Self {
        let mut shown = Self::deferred(reply.id);
        let _ = shown.reply.set(reply);
        shown.note();
        shown
    }
    /// A prompt or a fault, whose rows are read when they are needed. `split` lets a long line
    /// take several rows of the list.
    pub fn lines(id: u64, text: &str, split: bool) -> Self {
        let lines = text.split('\n').enumerate();
        let long = lines.filter(|(_, line)| split && line.len() >= LONG);
        Self {
            count: text.split('\n').count(),
            long: Long::of(long.map(|(row, _)| row).collect()),
            ..Self::deferred(id)
        }
    }
    /// Takes over what stays known without the rows.
    fn note(&mut self) {
        let Some(reply) = self.reply.get() else {
            return;
        };
        self.count = reply.blocks.len();
        self.long = Long::of(reply.long.clone())
    }
    /// Lets go of the rows if no pass from `pass` on has used them.
    pub fn rest(&mut self, pass: u64) {
        if self.used.get() < pass {
            self.reply.take();
        }
    }
    pub fn text<'a>(&'a self, source: Source<'a>, pass: u64) -> Text<'a> {
        Text {
            shown: self,
            source,
            pass,
        }
    }
}
/// A text of the transcript in one pass.
#[derive(Clone, Copy)]
pub struct Text<'a> {
    shown: &'a Shown,
    source: Source<'a>,
    pass: u64,
}
impl<'a> Text<'a> {
    pub fn id(self) -> u64 {
        self.shown.id
    }
    /// The number of rows.
    pub fn count(self) -> usize {
        self.shown.count
    }
    /// The rows, read again if they were let go.
    pub fn reply(self) -> &'a Reply {
        self.shown.used.set(self.pass);
        let read = || self.source.read(self.shown.id);
        self.shown.reply.get_or_init(read)
    }
    pub(crate) fn continuation(self) -> bool {
        self.id() >= super::feed::SECTION && matches!(self.source, Source::Lines(..))
    }
    pub(super) fn index(self, names: &mut std::collections::HashSet<String>) {
        if self.shown.indexed.replace(true) {
            return;
        }
        let (text, md) = match self.source {
            Source::Markdown(text, _) => (text, true),
            Source::Lines(text, ..) => (text, false),
            Source::Kept => return,
        };
        let text = text.replace("**", "").replace('`', "");
        for a in addresses(&text, md) {
            let name = super::inline::address_name(&text, a);
            if !name.contains("://") {
                names.insert(name.into_owned());
            }
        }
    }
    /// The width that `measure` finds for the rows, kept until `at` changes.
    pub(super) fn width(self, at: Measure, measure: impl FnOnce(&Reply) -> f32) -> f32 {
        match self.shown.width.get() {
            Some((of, width)) if of == at => width,
            _ => {
                let width = measure(self.reply());
                self.shown.width.set(Some((at, width)));
                width
            }
        }
    }
    /// The long paragraphs, each with the number of its lines.
    pub(super) fn long(
        self,
        at: Measure,
        lines: impl Fn(&Inline) -> usize,
    ) -> impl Iterator<Item = (usize, usize)> {
        let long = self.shown.long.as_deref();
        let counts = long.map(|long| {
            let mut known = long.lines.borrow_mut();
            if let Some((of, counts)) = &*known
                && *of == at
            {
                return counts.clone();
            }
            let reply = self.shown.reply.get().unwrap_or_else(|| self.reply());
            let cell = |&row: &usize| reply.blocks.get(row).and_then(|b| b.cells.first());
            let counts: Rc<[usize]> = (long.rows.iter())
                .map(|row| cell(row).map_or(0, &lines))
                .collect();
            *known = Some((at, counts.clone()));
            counts
        });
        let rows = long.map_or(&[][..], |long| &long.rows);
        (rows.iter().enumerate())
            .map(move |(i, &row)| (row, counts.as_ref().map_or(0, |counts| counts[i])))
    }
}

/// Reads the rows of all texts, on several threads when there are many.
pub fn read_all(texts: &[Text<'_>]) {
    let gone: Vec<_> = (texts.iter())
        .filter(|text| text.shown.reply.get().is_none())
        .collect();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let part = gone.len().div_ceil(threads).max(64);
    let read: Vec<Vec<Reply>> = std::thread::scope(|scope| {
        let parts: Vec<_> = (gone.chunks(part))
            .map(|part| {
                let part: Vec<_> = part.iter().map(|t| (t.shown.id, t.source)).collect();
                let read = |(id, source): (u64, Source<'_>)| source.read(id);
                scope.spawn(move || part.into_iter().map(read).collect())
            })
            .collect();
        (parts.into_iter())
            .map(|part| part.join().expect("a text could not be read"))
            .collect()
    });
    for (text, reply) in gone.into_iter().zip(read.into_iter().flatten()) {
        text.shown.used.set(text.pass);
        let _ = text.shown.reply.set(reply);
    }
}

/// The finished lines of the code block that is still being written.
#[derive(Default)]
struct Open {
    block: usize,
    lines: usize,
    from: usize,
    state: LexState,
}
impl Open {
    /// Whether `text` still has the finished lines. The end of the block takes away a line
    /// that was read as code before.
    fn continues(&self, text: &str, rows: usize) -> bool {
        self.lines <= rows && (self.from == 0 || text.as_bytes().get(self.from - 1) == Some(&b'\n'))
    }
}
struct Cached {
    shown: Shown,
    revision: u64,
    generation: u64,
    growth: Option<Box<Growth>>,
}
/// What is kept while text is appended.
#[derive(Default)]
struct Growth {
    source: String,
    doc: Option<md::Markdown>,
    hashes: Vec<u64>,
    /// The first row of each block of the document.
    starts: Vec<usize>,
    open: Option<Open>,
    /// The block with a diagram that is shown as code until its end is there.
    waiting: Option<usize>,
}
impl Cached {
    fn new(id: u64, revision: u64, source: &str, files: &Files) -> Self {
        Self {
            shown: Shown::new(markdown(id, source, files)),
            revision,
            generation: files.generation,
            growth: None,
        }
    }
    /// Reads a text that has started to grow.
    fn growing(id: u64, revision: u64, source: &str, files: &Files) -> Self {
        let mut reply = Reply::new(id);
        let mut growth = Growth::default();
        growth.append(&mut reply, source, files, false);
        Self {
            shown: Shown::new(reply),
            revision,
            generation: files.generation,
            growth: Some(Box::new(growth)),
        }
    }
}
impl Growth {
    /// Adds `delta` to the text. `renew` is set when the files have changed.
    fn append(&mut self, reply: &mut Reply, delta: &str, files: &Files, renew: bool) {
        let old = self.source.len();
        self.source.push_str(delta);
        let text = &self.source;
        let doc = match self.doc.take() {
            Some(mut doc) => {
                let line = |at: usize| {
                    text.as_bytes()[..at]
                        .iter()
                        .filter(|&&b| b == b'\n')
                        .count()
                };
                let slice = |range: std::ops::Range<usize>| text[range].to_owned();
                let len = text.len();
                if !md::reparse_local_in_place(&mut doc, old..old, old..len, len, line, slice) {
                    doc = md::parse_with_options(text, OPTIONS)
                }
                doc
            }
            None => md::parse_with_options(text, OPTIONS),
        };
        self.show(reply, &doc, files, renew);
        self.doc = Some(doc)
    }
    /// Renews the rows from the first changed block on.
    fn show(&mut self, reply: &mut Reply, doc: &md::Markdown, files: &Files, renew: bool) {
        let mut same = 0;
        if renew {
            self.open = None
        } else {
            let pairs = self.hashes.iter().zip(&doc.hashes);
            same = pairs.take_while(|(a, b)| a == b).count()
        }
        same = same.min(self.waiting.take().unwrap_or(same));
        let rows = &mut reply.blocks;
        let index = self.starts.get(same).copied().unwrap_or(rows.len());
        reply
            .languages
            .truncate(reply.languages.partition_point(|&(first, _)| first < index));
        let mut previous = rows.split_off(index);
        self.starts.truncate(same);
        let mut kept = index;
        let mut open = self.open.take().filter(|o| o.block == same);
        for (i, block) in doc.blocks.iter().enumerate().skip(same) {
            self.starts.push(rows.len());
            let last = i + 1 == doc.blocks.len();
            let mut out = Rows {
                files,
                source: last
                    .then(|| self.source.get(doc.ranges[i].clone()))
                    .flatten(),
                waits: false,
                out: &mut *rows,
                languages: &mut reply.languages,
            };
            if let md::Block::Code {
                lang,
                text,
                fence: Some(_),
                ..
            } = block
                && !out.special(Spot::default(), text, lang)
            {
                let mut code = match open.take() {
                    Some(open) if open.block == i && open.continues(text, previous.len()) => {
                        let rest = previous.split_off(open.lines);
                        out.out.append(&mut std::mem::replace(&mut previous, rest));
                        kept = out.out.len();
                        open
                    }
                    _ => Open {
                        block: i,
                        ..Open::default()
                    },
                };
                out.code(Spot::default(), text, lang, &mut code);
                self.open = Some(code)
            } else if !matches!(block, md::Block::Code { fence: Some(_), .. }) {
                out.block(Spot::default(), block)
            }
            if out.waits {
                self.waiting = Some(i)
            }
        }
        self.hashes.clone_from(&doc.hashes);
        let long = &mut reply.long;
        long.truncate(long.partition_point(|&row| row < index));
        long.extend(rows.iter().enumerate().skip(index).filter_map(|(row, b)| {
            let plain = matches!(b.kind, Kind::Paragraph) && b.quotes == 0 && b.inset == 0.;
            (plain && b.cells[0].text.len() >= LONG).then_some(row)
        }));
        for (new, old) in rows[kept..].iter_mut().zip(previous) {
            if let Kind::Table {
                table: Some(table), ..
            } = &mut new.kind
                && let Kind::Table {
                    table: Some(prior), ..
                } = old.kind
                && table.align.len() == prior.align.len()
            {
                if table.chart.is_some() {
                    table.plotted.set(prior.plotted.get());
                }
                // Hold column edges while the last record is arriving.
                if !self.source.ends_with(['|', '\n']) && prior.count > 1 {
                    table.widths = prior.widths;
                }
            }
            for (new, old) in new.cells.iter_mut().zip(old.cells) {
                new.resume(old)
            }
        }
    }
}
#[derive(Default)]
pub struct MarkdownCache {
    entries: HashMap<u64, Cached>,
}
impl MarkdownCache {
    pub fn update(&mut self, id: u64, revision: u64, text: &str, files: &Files) -> &Shown {
        use std::collections::hash_map::Entry;
        let entry = match self.entries.entry(id) {
            Entry::Vacant(e) => e.insert(Cached::new(id, revision, text, files)),
            Entry::Occupied(e) => {
                let entry = e.into_mut();
                let renew = entry.generation != files.generation;
                if entry.revision != revision || renew {
                    let delta = |growth: &Growth| text.strip_prefix(&*growth.source);
                    match (&mut entry.growth, entry.shown.reply.get_mut()) {
                        (Some(growth), Some(reply)) if let Some(delta) = delta(growth) => {
                            growth.append(reply, delta, files, renew);
                            entry.shown.note();
                            entry.shown.indexed.set(false);
                            entry.revision = revision;
                            entry.generation = files.generation
                        }
                        (None, _) if entry.revision != revision => {
                            *entry = Cached::growing(id, revision, text, files)
                        }
                        _ => *entry = Cached::new(id, revision, text, files),
                    }
                }
                entry
            }
        };
        &entry.shown
    }
    pub fn get(&self, id: u64) -> Option<&Shown> {
        self.entries.get(&id).map(|e| &e.shown)
    }
    pub(super) fn remove(&mut self, id: u64) {
        self.entries.remove(&id);
    }
    /// Lets go of what only a growing text needs, and of rows that were never used.
    pub fn settle(&mut self, id: u64) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.growth = None;
            e.shown.rest(1)
        }
    }
    /// Lets go of the rows of finished texts that no pass from `pass` on has used.
    pub fn rest(&mut self, pass: u64) {
        let finished = self.entries.values_mut().filter(|e| e.growth.is_none());
        finished.for_each(|e| e.shown.rest(pass))
    }
}
pub fn markdown(id: u64, text: &str, files: &Files) -> Reply {
    let mut reply = Reply::new(id);
    let mut growth = Growth {
        source: text.to_owned(),
        ..Growth::default()
    };
    let doc = md::parse_with_options(text, OPTIONS);
    growth.show(&mut reply, &doc, files, false);
    for block in &mut reply.blocks {
        block.cells.iter_mut().for_each(Inline::shrink);
        exact(&mut block.cells)
    }
    exact(&mut reply.blocks);
    reply
}

#[cfg(test)]
#[test]
fn spreadsheet_fields_stay_in_their_cells_and_cannot_run_formulas() {
    let input = "name,amount,notes\r\n\"A, \"\"B\"\"\",\"-2\",\"one\ntwo\"\r\n\" =1+1\",+cmd,@test";
    let blocks = records(input, ',')
        .unwrap()
        .into_iter()
        .map(|cells| Block {
            cells,
            ..Block::one(Kind::Paragraph, Inline::default())
        })
        .collect::<Vec<_>>();
    let csv = spreadsheet(&blocks, ',');
    assert_eq!(
        csv,
        "name,amount,notes\r\n\"A, \"\"B\"\"\",-2,\"one\ntwo\"\r\n' =1+1,'+cmd,'@test"
    );
    assert_eq!(
        spreadsheet(&blocks, '\t'),
        "name\tamount\tnotes\n\"A, \"\"B\"\"\"\t-2\t\"one\ntwo\"\n' =1+1\t'+cmd\t'@test"
    );
    for bad in ["a,b\n1", "a,b\n1,\"2", "a,b\n1,\"2\"x", "a,b\n1,2,3"] {
        assert!(records(bad, ',').is_none())
    }
}
