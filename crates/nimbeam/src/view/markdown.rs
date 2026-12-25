use super::{
    code::code_line,
    inline::{Files, Inline, Marks, add_text, addresses, web},
    palettes::*,
};
use crate::lexer::LexState;
use plinth_markdown::{self as md, Alert, Align, ParseOptions, Style};
use std::{collections::HashMap, rc::Rc};
use winc_preview::markdown::mermaid::{self, Diagram};

const STEP: f32 = 16.;
const LONG: usize = 2048;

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
        align: Rc<[Align]>,
    },
    Code {
        first: usize,
    },
    Formula,
    /// A Mermaid diagram with its source in the cell.
    Diagram,
}
pub struct Block {
    pub kind: Kind,
    pub cells: Vec<Inline>,
    /// The number of quotes around it.
    pub quotes: usize,
    pub inset: f32,
}
impl Block {
    pub fn one(kind: Kind, body: Inline) -> Self {
        Self {
            kind,
            cells: vec![body],
            quotes: 0,
            inset: 0.,
        }
    }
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
                && let Some(image) = images.next()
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
    let fences = source.lines().filter(|line| {
        let line = line.trim_start_matches(|c: char| " \t>-*+.)".contains(c) || c.is_ascii_digit());
        line.starts_with("```") || line.starts_with("~~~")
    });
    fences.count() % 2 == 1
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
}
impl Rows<'_> {
    fn add(&mut self, at: Spot, kind: Kind, cells: Vec<Inline>) {
        self.out.push(Block {
            kind,
            cells,
            quotes: at.quotes,
            inset: at.inset,
        })
    }
    fn code(&mut self, at: Spot, text: &str, language: &str, open: &mut Open) {
        let first = self.out.len() - open.lines;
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
    fn diagram(&mut self, at: Spot, text: &str, language: &str) -> bool {
        if language != "mermaid" {
            return false;
        }
        if self.source.is_some_and(open_fence) {
            self.waits = true;
            return false;
        }
        let known = mermaid::parse(text).is_some_and(|d| !matches!(d, Diagram::Unsupported(_)));
        if known {
            self.add(at, Kind::Diagram, vec![Inline::plain(text)])
        }
        known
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
            }
            md::Block::Heading(level, text) => {
                let body = inline(text, self.files, tone, true);
                self.add(at, Kind::Heading(*level), vec![body])
            }
            md::Block::Code { lang, text, .. } => {
                if !self.diagram(at, text, lang) {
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
                    self.add(at, Kind::Paragraph, vec![title])
                }
                self.blocks(at, blocks)
            }
            md::Block::List(start, items) => {
                for (i, item) in items.iter().enumerate() {
                    let mark = match start {
                        Some(n) => format!("{}.", n.saturating_add(i as u64)),
                        None => "•".into(),
                    };
                    if item.bare {
                        self.blocks(at, &item.blocks);
                        continue;
                    }
                    self.item(at, &mark, item.task, &item.blocks)
                }
            }
            md::Block::Table(align, rows, head) => {
                let align: Rc<[Align]> = align.as_slice().into();
                for (i, row) in rows.iter().enumerate() {
                    let head = *head && i == 0;
                    let cells = row.iter().map(|c| inline(c, self.files, tone, head));
                    let mut cells: Vec<_> = cells.collect();
                    cells.resize_with(align.len().max(cells.len()).max(1), Inline::default);
                    let align = align.clone();
                    self.add(at, Kind::Table { head, align }, cells)
                }
            }
            md::Block::Footnote(number, blocks) => {
                self.item(at, &format!("{number}."), None, blocks)
            }
            md::Block::Details {
                summary, blocks, ..
            } => {
                let title = inline(summary, self.files, tone, true);
                self.add(at, Kind::Paragraph, vec![title]);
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
    fn item(&mut self, at: Spot, mark: &str, task: Option<bool>, blocks: &[md::Block]) {
        let tone = if at.quotes > 0 { SOFT } else { INK };
        let (body, rest) = match blocks {
            [md::Block::Paragraph(text), rest @ ..] => {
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
        self.blocks(
            Spot {
                inset: at.inset + STEP,
                ..at
            },
            rest,
        )
    }
}

pub struct Reply {
    pub id: u64,
    pub blocks: Vec<Block>,
    pub(super) long: Vec<usize>,
}
impl Reply {
    pub fn new(id: u64) -> Self {
        Self {
            id,
            blocks: Vec::new(),
            long: Vec::new(),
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
    reply: Reply,
    revision: u64,
    generation: u64,
    source: String,
    /// Kept from the first appended text on.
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
        let mut cached = Self {
            reply: Reply::new(id),
            revision,
            generation: files.generation,
            source: source.to_owned(),
            doc: None,
            hashes: Vec::new(),
            starts: Vec::new(),
            open: None,
            waiting: None,
        };
        let doc = md::parse_with_options(source, OPTIONS);
        cached.show(&doc, files);
        cached
    }
    fn append(&mut self, delta: &str, files: &Files) {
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
        self.show(&doc, files);
        self.doc = Some(doc)
    }
    /// Renews the rows from the first changed block on.
    fn show(&mut self, doc: &md::Markdown, files: &Files) {
        let mut same = 0;
        if self.generation == files.generation {
            let pairs = self.hashes.iter().zip(&doc.hashes);
            same = pairs.take_while(|(a, b)| a == b).count()
        } else {
            self.generation = files.generation;
            self.open = None
        }
        same = same.min(self.waiting.take().unwrap_or(same));
        let rows = &mut self.reply.blocks;
        let index = self.starts.get(same).copied().unwrap_or(rows.len());
        let mut previous = rows.split_off(index);
        self.starts.truncate(same);
        let mut kept = index;
        let mut open = self.open.take().filter(|o| o.block == same);
        for (i, block) in doc.blocks.iter().enumerate().skip(same) {
            self.starts.push(rows.len());
            let last = i + 1 == doc.blocks.len();
            let mut out = Rows {
                files,
                source: last.then_some(self.source.as_str()),
                waits: false,
                out: &mut *rows,
            };
            if let md::Block::Code {
                lang,
                text,
                fence: Some(_),
                ..
            } = block
                && !out.diagram(Spot::default(), text, lang)
            {
                let mut code = match open.take() {
                    Some(open) if open.continues(text, previous.len()) => {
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
        let long = &mut self.reply.long;
        long.truncate(long.partition_point(|&row| row < index));
        long.extend(rows.iter().enumerate().skip(index).filter_map(|(row, b)| {
            let plain = matches!(b.kind, Kind::Paragraph) && b.quotes == 0 && b.inset == 0.;
            (plain && b.cells[0].text.len() >= LONG).then_some(row)
        }));
        for (new, old) in rows[kept..].iter_mut().zip(previous) {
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
    pub fn update(&mut self, id: u64, revision: u64, text: &str, files: &Files) -> &Reply {
        use std::collections::hash_map::Entry;
        let entry = match self.entries.entry(id) {
            Entry::Vacant(e) => e.insert(Cached::new(id, revision, text, files)),
            Entry::Occupied(e) => {
                let entry = e.into_mut();
                if entry.revision != revision || entry.generation != files.generation {
                    if let Some(delta) = text.strip_prefix(&entry.source) {
                        entry.revision = revision;
                        entry.append(delta, files);
                    } else {
                        *entry = Cached::new(id, revision, text, files)
                    }
                }
                entry
            }
        };
        &entry.reply
    }
    pub fn append(&mut self, id: u64, revision: u64, delta: &str, files: &Files) -> Option<&Reply> {
        let e = self.entries.get_mut(&id)?;
        if e.revision != revision {
            e.revision = revision;
            e.append(delta, files);
        } else if e.generation != files.generation {
            e.append("", files)
        }
        Some(&e.reply)
    }
    pub fn get(&self, id: u64) -> Option<&Reply> {
        self.entries.get(&id).map(|e| &e.reply)
    }
    pub fn retain(&mut self, mut keep: impl FnMut(u64) -> bool) {
        self.entries.retain(|&id, _| keep(id))
    }
}
pub fn markdown(id: u64, text: &str, files: &Files) -> Reply {
    Cached::new(id, 0, text, files).reply
}
