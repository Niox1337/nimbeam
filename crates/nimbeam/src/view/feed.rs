#[path = "console.rs"]
pub(super) mod console;
use super::{
    inline::Inline,
    markdown::{Block, Kind, MarkdownCache, Reply, Shown, Source, Text, read_all},
    question::Asked,
    reply::{GROUP, piece_at, pieces, render_row},
    review::collect_comments,
    score::score_card,
    settings_sections::size_label,
    steps::{group_row, step_row},
    theme::{Face, caption},
    usage::{plan_button, quiet_time, retry_button},
    widgets::*,
};
use crate::{select::Pick, *};
use console::{Detail, Step, expand_id};
use cpui::{Response, Ui};
use nimbeam_core::{Entry, EntryKind, Part, PartStatus, Phase, Thread, Tool, ToolLog};
use nimbeam_locale::{t, tr};
use std::{collections::HashMap, ops::Range};

/// What the transcript of the open thread keeps between two passes.
#[derive(Default)]
pub struct Feed {
    pub pick: Pick,
    thread: Option<(u64, u64)>,
    newest: Option<usize>,
    text: MarkdownCache,
    replies: HashMap<usize, Sections>,
    steps: HashMap<usize, Step>,
    search: StepSearch,
    plain: HashMap<u64, (u64, Shown)>,
    /// The number of passes, by which texts that are out of use are found.
    pass: u64,
    rows: Vec<Row>,
    past: Past,
    found: Option<(String, u64)>,
    revealing: u8,
    hovered: Option<usize>,
    shown: f32,
    drawn_at: f32,
    estimate: f32,
    /// The height of the question that lies over the transcript.
    pub question: f32,
    pub asked: Asked,
    /// The reply whose start stopped the view, or that was there when the thread was opened.
    held: Option<usize>,
    /// Whether the view still settles at the start of that reply.
    holding: bool,
    /// Whether the last pass moved the view, so that the places of the rows are out of date.
    moved: bool,
    /// The upper edge of the view in the window.
    top: f32,
    /// The prompt above the view, whose answer fills it.
    answered: Option<usize>,
}
/// The rows before the newest prompt. They stay until something they show changes.
#[derive(Default)]
struct Past {
    stamp: u64,
    rows: usize,
    texts: Vec<u64>,
}
/// Where the entries end that only change in rare cases.
fn past_end(t: &Thread) -> usize {
    let end = t.entries.iter().rposition(|e| e.kind == EntryKind::Prompt);
    end.filter(|&end| {
        let mut parents = t.entries[end..].iter().filter_map(|e| e.parent);
        parents.all(|p| p >= end)
    })
    .unwrap_or(0)
}
fn mix(stamp: &mut u64, value: u64) {
    *stamp = (stamp.rotate_left(5) ^ value).wrapping_mul(0x517c_c1b7_2722_0a95)
}
/// One row of the virtual list.
pub enum Row {
    Gap(f32),
    Head(usize),
    Section(usize),
    /// A row of the reply at the first position.
    Text(u32, u32, Option<(f32, u32)>),
    /// Lines of the prompt at the first position with the text at the second, the part of a long
    /// line, and whether the prompt ends here.
    Prompt(usize, usize, Range<usize>, Option<(f32, u32)>, bool),
    Restored(usize),
    MissingOutput(usize),
    Fault(usize),
    /// The button that goes on with an interrupted run.
    Resume,
    Group(Box<[usize]>, bool),
    Step(usize, usize, bool, bool, Option<usize>),
    Score(Option<usize>),
    /// The documents of a turn, below the entry that ends it.
    Outputs(usize),
}
impl Row {
    fn entry(&self) -> Option<usize> {
        match self {
            Row::Head(e) | Row::Restored(e) | Row::Fault(e) => Some(*e),
            Row::Prompt(e, ..) | Row::Step(e, ..) => Some(*e),
            _ => None,
        }
    }
}
/// The bits of an identifier below the number of the part.
const PARTS: u64 = 1 << 24;
const PART: u64 = 1 << 40;
const DETAIL: u64 = 1 << 41;
pub(crate) const HEADING: u64 = 1 << 42;
pub(super) const SECTION: u64 = 1 << 43;

struct Sections {
    stamp: (u64, usize, u64),
    parts: Vec<(Range<usize>, Shown)>,
    plain: bool,
}

impl Sections {
    fn new(id: u64, text: &str, stamp: (u64, usize, u64)) -> Self {
        let mut parts = Vec::with_capacity(1);
        let mut start = 0;
        let mut add = |end| {
            let key = id | (parts.len() as u64 * SECTION);
            parts.push((start..end, Shown::deferred(key)));
            start = end
        };
        let plain = text.len() > 2048
            && text.starts_with(char::is_alphabetic)
            && text
                .bytes()
                .all(|b| !b.is_ascii() || b.is_ascii_alphanumeric() || b" ,.!?".contains(&b));
        if plain {
            let mut at = 0;
            while at + 1200 < text.len() {
                let end = text.floor_char_boundary(at + 1024);
                let from = text.floor_char_boundary(at + 800);
                at = text[from..end].rfind(' ').map_or(end, |i| from + i + 1);
                add(at)
            }
        } else if text.len() > 2048 {
            let mut fence = None;
            let mut offset = 0;
            let mut next = 384;
            let mut blank = false;
            for line in text.split_inclusive('\n') {
                let body = line.trim_start();
                // References, display maths and details can span separate paragraphs.
                if fence.is_none()
                    && (body.starts_with('[') && body.contains("]:")
                        || body.starts_with("<details")
                        || body.starts_with("$$")
                        || body.starts_with("\\["))
                {
                    return Self {
                        stamp,
                        parts: vec![],
                        plain,
                    };
                }
                if blank
                    && offset >= next
                    && fence.is_none()
                    && line.starts_with(char::is_alphabetic)
                {
                    add(offset);
                    next = offset + 384
                }
                super::markdown::fence_line(&mut fence, line);
                offset += line.len();
                blank = body.is_empty()
            }
        }
        add(text.len());
        if parts
            .iter()
            .any(|(range, _)| range.len() > 8192 || text[range.clone()].lines().nth(64).is_some())
        {
            parts.clear()
        }
        Self {
            stamp,
            parts,
            plain,
        }
    }
}

/// The most room for the text of a prompt, and the room beside it.
const BUBBLE: f32 = 532.;
const BESIDE: f32 = 90. + 28.;
/// The most width for a picture in a prompt.
const PICTURE: f32 = 280.;

/// The identifier of a step or a group of steps that can be opened.
pub fn fold_id(thread: u64, first: usize, group: bool) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (thread, first, group).hash(&mut h);
    h.finish()
}

impl Feed {
    fn plain(&mut self, id: u64, stamp: u64, make: impl FnOnce() -> Shown) {
        if self.plain.get(&id).is_none_or(|(old, _)| *old != stamp) {
            self.plain.insert(id, (stamp, make()));
        }
    }
    /// Parses what has changed since the last pass.
    fn read(
        &mut self,
        s: &State,
        t: &Thread,
        log: &ToolLog,
        newest: Option<usize>,
        steps: &Steps,
        part: Range<usize>,
    ) {
        let (files, open) = (&s.reading.files, &s.activity.open);
        for (e, item) in part.clone().zip(&t.entries[part]) {
            let id = e as u64;
            match item.kind {
                EntryKind::Reply => {
                    let text = shown_text(t, e, newest, self.shown);
                    if item.open || text.len() < item.reply().len() {
                        self.replies.remove(&e);
                    } else {
                        let stamp = (item.rev, text.len(), files.generation);
                        let reply = self
                            .replies
                            .entry(e)
                            .or_insert_with(|| Sections::new(id, text, stamp));
                        if reply.stamp.0 != item.rev || reply.stamp.1 != text.len() {
                            *reply = Sections::new(id, text, stamp)
                        } else if reply.stamp.2 != files.generation {
                            reply.stamp = stamp;
                            for (_, shown) in &mut reply.parts {
                                shown.invalidate()
                            }
                        }
                        if !reply.parts.is_empty() {
                            self.text.remove(id);
                            continue;
                        }
                    }
                    self.text
                        .update(id, (item.rev << 32) ^ text.len() as u64, text, files);
                    if newest != Some(e) {
                        self.text.settle(id)
                    }
                }
                EntryKind::Prompt | EntryKind::Fault => {
                    self.plain(id, item.rev ^ files.generation << 32, || {
                        Shown::lines(id, entry_text(item), item.kind == EntryKind::Prompt)
                    })
                }
                EntryKind::Step => {
                    let call = log.details.get(&e);
                    if steps.found.contains(&e) {
                        self.plain(id | HEADING, item.rev, || {
                            let title = super::steps::heading(item, call);
                            let mut reply = Reply::new(id | HEADING);
                            reply.blocks.push(Block::one(
                                Kind::Line(FAINT),
                                Inline::new(title.into_owned(), vec![]),
                            ));
                            Shown::new(reply)
                        })
                    }
                    if call.is_none() && super::steps::step_mark(&item.text) != "terminal" {
                        continue;
                    }
                    let found = steps.detail.contains(&e);
                    if !found && !open.contains(&fold_id(t.id, e, false)) {
                        self.steps.remove(&e);
                        continue;
                    }
                    let step = self.steps.entry(e).or_default();
                    step.read(item, call);
                    if let Some(call) = call.filter(|c| has_detail(c)) {
                        let full = found || open.contains(&expand_id(t.id, e));
                        if step.detail.as_ref().is_none_or(|d| d.full != full) {
                            step.detail = Some(Box::new(Detail::new(id | DETAIL, call, full)))
                        }
                    } else {
                        step.detail = None
                    }
                }
                EntryKind::Score => {
                    if let Some(p) = s.open_part
                        && let Some(part) = t.score.get(p)
                    {
                        let text = part_text(part);
                        self.text.update(
                            id | PART | (p as u64) << 24,
                            text.len() as u64,
                            text,
                            files,
                        );
                    }
                }
            }
        }
    }
    /// Lets go of the rows of texts that no pass from `pass` on has used.
    fn rest(&mut self, pass: u64) {
        self.text.rest(pass);
        for reply in self.replies.values_mut() {
            for (_, shown) in &mut reply.parts {
                shown.rest(pass)
            }
        }
        self.plain.retain(|id, _| id & HEADING == 0);
        let lines = self.plain.iter_mut();
        lines.for_each(|(_, (_, text))| text.rest(pass))
    }
    /// Tells whether the rows of the entries before `end` are still right.
    fn stamp(
        &self,
        s: &State,
        t: &Thread,
        look: &Look,
        width: f32,
        newest: Option<usize>,
        end: usize,
    ) -> u64 {
        let mut stamp = end as u64;
        for e in &t.entries[..end] {
            mix(&mut stamp, e.rev << 32 ^ e.text.len() as u64);
            mix(&mut stamp, e.checkpoint);
            let parent = e.parent.map_or(0, |p| p as u64 + 1);
            let flags = (e.kind as u64) << 2 | (e.child as u64) << 1 | e.failed as u64;
            mix(&mut stamp, parent << 8 | flags)
        }
        let open = s.activity.open.iter();
        mix(&mut stamp, open.fold(0, |sum, id| sum.wrapping_add(*id)));
        for part in &t.score {
            mix(&mut stamp, part.result.len() as u64);
            mix(&mut stamp, part.prompt.len() as u64)
        }
        for byte in s.reading.search.field.bytes() {
            mix(&mut stamp, byte.into())
        }
        for value in [
            s.stage.tools.get(&t.id).map_or(0, |log| log.details.len()) as u64,
            s.open_part.map_or(0, |p| p as u64 + 1),
            s.reading.files.generation,
            look.revision,
            width.to_bits().into(),
            look.size.to_bits().into(),
            look.spacing(100.).to_bits().into(),
            newest.filter(|&e| e < end).map_or(0, |_| self.shown as u64),
        ] {
            mix(&mut stamp, value)
        }
        stamp
    }
    /// Lets the newest reply run in instead of appearing in lumps.
    fn run_in(&mut self, ui: &mut Ui<'_>, look: &Look, length: usize) {
        let now = ui.elapsed().as_secs_f32();
        let passed = (now - self.drawn_at).clamp(0., 0.1);
        self.drawn_at = now;
        let left = length as f32 - self.shown;
        if look.reduced || left < 1. {
            self.shown = length as f32;
            return;
        }
        let step = left * (1. - (-2.5 * passed).exp());
        self.shown += step.max(90. * passed).min(left);
        ui.request_repaint_after(std::time::Duration::from_millis(33))
    }
}
fn part_text(part: &Part) -> &str {
    if part.result.is_empty() {
        &part.prompt
    } else if part.status == PartStatus::Failed {
        tr(&part.result)
    } else {
        &part.result
    }
}
/// The text of a prompt or a fault. Some faults are kept in English.
fn entry_text(item: &Entry) -> &str {
    if item.kind == EntryKind::Fault {
        tr(&item.text)
    } else {
        &item.text
    }
}
pub(crate) fn has_detail(call: &Tool) -> bool {
    !call.command.is_empty()
        || !call.output.is_empty()
        || call.bad_code().is_some()
        || !call.diffs.is_empty()
}
/// The part of a reply that has run in so far.
fn shown_text(t: &Thread, e: usize, newest: Option<usize>, shown: f32) -> &str {
    let text = t.entries[e].reply();
    if newest == Some(e) {
        &text[..text.floor_char_boundary(shown as usize)]
    } else {
        text
    }
}
/// The rows of a thread and the texts they show.
struct Plan<'a> {
    s: &'a State,
    t: &'a Thread,
    log: &'a ToolLog,
    steps: Steps,
    parsed: &'a HashMap<usize, Step>,
    text: &'a MarkdownCache,
    replies: &'a HashMap<usize, Sections>,
    plain: &'a HashMap<u64, (u64, Shown)>,
    newest: Option<usize>,
    shown: f32,
    pass: u64,
    texts: Vec<Text<'a>>,
    rows: Vec<Row>,
}
impl<'a> Plan<'a> {
    fn open(&self, first: usize, group: bool) -> bool {
        self.s
            .activity
            .open
            .contains(&fold_id(self.t.id, first, group))
    }
    fn reply(&mut self, id: u64) -> Option<usize> {
        let (t, files) = (self.t, &self.s.reading.files);
        let e = (id & (PARTS - 1)) as usize;
        let kind = t.entries.get(e)?.kind;
        let (text, source) = if id & DETAIL != 0 {
            (&self.parsed.get(&e)?.detail.as_ref()?.text, Source::Kept)
        } else if id & HEADING != 0 {
            (&self.plain.get(&id)?.1, Source::Kept)
        } else if id & PART != 0 {
            let part = t.score.get((id >> 24) as usize & 0xffff)?;
            (self.text.get(id)?, Source::Markdown(part_text(part), files))
        } else if kind == EntryKind::Reply {
            let text = shown_text(t, e, self.newest, self.shown);
            if let Some(full) = self.text.get(e as u64) {
                (full, Source::Markdown(text, files))
            } else {
                let reply = self.replies.get(&e)?;
                let (range, shown) = reply.parts.get((id / SECTION) as usize)?;
                let part = &text[range.clone()];
                let source = if reply.plain {
                    Source::Lines(part, files, INK)
                } else {
                    Source::Markdown(part, files)
                };
                (shown, source)
            }
        } else {
            let tone = if kind == EntryKind::Fault { FAULT } else { INK };
            let text = entry_text(&t.entries[e]);
            (&self.plain.get(&id)?.1, Source::Lines(text, files, tone))
        };
        self.texts.push(text.text(source, self.pass));
        Some(self.texts.len() - 1)
    }
    fn body(&mut self, ui: &Ui<'_>, look: &Look, id: u64, width: f32) {
        if let Some(at) = self.reply(id) {
            let rows = &mut self.rows;
            pieces(ui, look, self.texts[at], width, |row, part| {
                let part = part.map(|(width, part)| (width, part as u32));
                rows.push(Row::Text(at as u32, row as u32, part))
            })
        }
    }
    fn step(&mut self, e: usize, depth: usize) {
        let call = self.log.details.get(&e).filter(|call| has_detail(call));
        let children = self.steps.children.get(&e).cloned().unwrap_or_default();
        let open = self.open(e, false) || self.steps.detail.contains(&e);
        let missing = !self.log.details.contains_key(&e)
            && self.t.entries[e]
                .text
                .split_once("  ")
                .is_some_and(|(verb, command)| {
                    verb != "Service"
                        && !command.is_empty()
                        && super::steps::step_mark(verb) == "terminal"
                });
        let more = call.is_some() || missing || !children.is_empty();
        let title = if self.steps.found.contains(&e) {
            self.reply(e as u64 | HEADING)
        } else {
            None
        };
        self.rows.push(Row::Step(e, depth, open, more, title));
        for &child in children.iter().rev() {
            if open || !self.t.entries[e].child && self.steps.keep.contains(&child) {
                self.step(child, depth + 1)
            }
        }
        if open && missing {
            self.rows.push(Row::MissingOutput(e))
        }
        if open && call.is_some() {
            self.rows.push(Row::Gap(4.));
            if let Some(at) = self.reply(e as u64 | DETAIL) {
                let count = self.texts[at].count();
                let extra = self.parsed[&e]
                    .detail
                    .as_ref()
                    .is_some_and(|detail| detail.status_after(count));
                for row in 0..count + usize::from(extra) {
                    self.rows.push(Row::Text(at as u32, row as u32, None))
                }
            }
            self.rows.push(Row::Gap(8.))
        }
    }
    fn batch(&mut self, batch: &mut Vec<usize>, running: bool) {
        let batch = std::mem::take(batch);
        let Some(&first) = batch.first() else { return };
        let grouped = batch.len() > 1;
        let open = !grouped
            || self.open(first, true)
            || batch.iter().any(|e| self.steps.found.contains(e));
        if grouped {
            self.rows.push(Row::Group(batch.as_slice().into(), open))
        }
        // The newest step stays until the next one takes its place.
        let kept = batch.iter().any(|e| self.steps.keep.contains(e));
        let newest = batch.last().copied().filter(|_| running && !kept);
        for e in batch {
            if open || self.steps.keep.contains(&e) || newest == Some(e) {
                self.step(e, 0)
            }
        }
    }
    fn is_call(&self, e: usize, item: &Entry) -> bool {
        item.kind == EntryKind::Step
            && item.checkpoint == 0
            && (item.child
                || self.log.details.contains_key(&e)
                || item.failed
                || item.parent.is_some()
                || item.text.contains("  ")
                || self.steps.children.contains_key(&e))
    }
    fn collect(&mut self, ui: &Ui<'_>, look: &Look, width: f32, part: Range<usize>) {
        let t = self.t;
        let last = part.end == t.entries.len();
        let mut batch = vec![];
        for (e, item) in part.clone().zip(&t.entries[part]) {
            if self.is_call(e, item) {
                if item
                    .parent
                    .is_some_and(|p| p < e && self.steps.children.contains_key(&p))
                {
                    continue;
                }
                if e > 0 && batch.is_empty() && t.entries[e - 1].kind != EntryKind::Step {
                    self.rows.push(Row::Gap(look.spacing(8.)))
                }
                if item.child {
                    self.batch(&mut batch, false);
                    self.step(e, 0)
                } else {
                    batch.push(e)
                }
                continue;
            }
            self.batch(&mut batch, false);
            let gap = match (e, item.kind) {
                (0, _) => 0.,
                (_, EntryKind::Prompt) => 16.,
                _ if t.entries[e - 1].kind != EntryKind::Step => 10.,
                (_, EntryKind::Step) => 0.,
                _ => 6.,
            };
            if gap > 0. {
                self.rows.push(Row::Gap(look.spacing(gap)))
            }
            let id = e as u64;
            match item.kind {
                EntryKind::Prompt => {
                    if let Some(at) = self.reply(id) {
                        let rows = &mut self.rows;
                        let inner = (width - BESIDE).min(BUBBLE);
                        pieces(ui, look, self.texts[at], inner, |row, part| {
                            if part.is_none()
                                && let Some(Row::Prompt(of, _, lines, None, _)) = rows.last_mut()
                                && *of == e
                                && lines.len() < GROUP
                            {
                                lines.end = row + 1;
                                return;
                            }
                            let part = part.map(|(width, part)| (width, part as u32));
                            rows.push(Row::Prompt(e, at, row..row + 1, part, false))
                        });
                        if let Some(Row::Prompt(.., last)) = rows.last_mut() {
                            *last = true
                        }
                    }
                }
                EntryKind::Reply => {
                    self.rows.push(Row::Head(e));
                    if let Some(reply) =
                        self.replies.get(&e).filter(|_| self.text.get(id).is_none())
                    {
                        for part in 0..reply.parts.len() {
                            if let Some(at) = self.reply(id | (part as u64 * SECTION)) {
                                self.rows.push(Row::Section(at))
                            }
                        }
                    } else {
                        self.body(ui, look, id, width)
                    }
                }
                EntryKind::Step if item.checkpoint != 0 => self.rows.push(Row::Restored(e)),
                EntryKind::Step => self.step(e, 0),
                EntryKind::Fault => {
                    self.body(ui, look, id, width);
                    self.rows.push(Row::Fault(e))
                }
                EntryKind::Score => {
                    let open = self.s.open_part.filter(|&p| p < t.score.len());
                    let at = open.and_then(|p| self.reply(id | PART | (p as u64) << 24));
                    self.rows.push(Row::Score(at))
                }
            }
            if !item.outputs.is_empty() {
                self.rows.push(Row::Gap(look.spacing(8.)));
                self.rows.push(Row::Outputs(e))
            }
        }
        let settled = !last || !self.s.stage.busy(t.id);
        self.batch(&mut batch, !settled);
        if last && settled && t.run.is_some() {
            self.rows.push(Row::Gap(look.spacing(10.)));
            self.rows.push(Row::Resume)
        }
    }
}

/// The transcript of the open thread. Only the rows in view are drawn.
pub fn feed(ui: &mut Ui<'_>, s: &mut State, i: usize, scene: &mut Scene) {
    let Scene { look, feed, .. } = scene;
    let look = &*look;
    if s.stage.threads[i].away.is_some() {
        *feed = Feed::default();
        ui.column().fill().children(|_| {});
        return;
    }
    let id = s.stage.threads[i].id;
    let shown = Some((id, s.history.cuts));
    let newest = s.stage.threads[i]
        .entries
        .iter()
        .rposition(|e| e.kind == EntryKind::Reply);
    if feed.thread != shown {
        *feed = Feed {
            thread: shown,
            shown: f32::MAX,
            held: newest,
            ..Feed::default()
        }
    }
    let empty = ToolLog::default();
    let length = newest.map_or(0, |e| s.stage.threads[i].entries[e].reply().len());
    if feed.newest != newest {
        // Text that was there before the thread was opened does not run in.
        feed.shown = if feed.shown == f32::MAX {
            length as f32
        } else {
            0.
        };
        feed.newest = newest
    }
    feed.run_in(ui, look, length);
    let t = &s.stage.threads[i];
    let log = s.stage.tools.get(&id).unwrap_or(&empty);
    let edge = paper_edge(s, look);
    let pad = column_pad(look, 0., 0., 0.);
    let width = ui.available_width() - pad.left - pad.right;
    let query = &s.reading.search.field;
    feed.pass += 1;
    let searched = feed.found.as_ref().is_some_and(|(q, _)| !q.is_empty());
    if query.is_empty() && (searched || feed.pass.is_multiple_of(64)) {
        feed.rest(feed.pass.saturating_sub(if searched { 1 } else { 64 }))
    }
    let end = past_end(t);
    let stamp = feed.stamp(s, t, look, width, newest, end);
    let changed = feed.past.stamp != stamp || feed.rows.is_empty();
    let parts = [0..if changed { end } else { 0 }, end..t.entries.len()];
    let [before, now] = parts.map(|part| {
        let steps = feed.search.tree(t, log, query, part.clone());
        feed.read(s, t, log, newest, &steps, part.clone());
        (steps, part)
    });
    let mut plan = Plan {
        s,
        t,
        log,
        steps: before.0,
        parsed: &feed.steps,
        texts: vec![],
        text: &feed.text,
        replies: &feed.replies,
        plain: &feed.plain,
        newest,
        shown: feed.shown,
        pass: feed.pass,
        rows: std::mem::take(&mut feed.rows),
    };
    if changed {
        plan.rows.clear();
        plan.rows.push(Row::Gap(12.));
        plan.collect(ui, look, width, before.1);
        feed.past = Past {
            stamp,
            rows: plan.rows.len(),
            texts: plan.texts.iter().map(|text| text.id()).collect(),
        }
    } else {
        plan.rows.truncate(feed.past.rows);
        for &text in &feed.past.texts {
            plan.reply(text);
        }
    }
    plan.steps = now.0;
    plan.collect(ui, look, width, now.1);
    let Plan {
        texts, mut rows, ..
    } = plan;
    let below = if s.stage.question(id).is_some() {
        feed.question + 20.
    } else {
        12.
    };
    rows.push(Row::Gap(below));

    let pick = &mut feed.pick;
    pick.copy |= s.pick.copy;
    let mut stamp = rows.len() as u64 ^ (length as u64) << 32;
    if !query.is_empty() {
        for item in &t.entries {
            mix(&mut stamp, item.rev)
        }
        for text in &texts {
            mix(&mut stamp, text.id())
        }
    }
    if feed
        .found
        .as_ref()
        .is_none_or(|(q, at)| q != query || *at != stamp)
    {
        if !query.is_empty() {
            read_all(&texts)
        }
        pick.find(&texts, query);
        feed.found = Some((query.clone(), stamp))
    }
    // A result of the search over all threads names the entry to go to.
    let place_of = s.timeline.search.locate.filter(|&e| e < t.entries.len());
    let found = place_of.and_then(|e| {
        let of =
            |(node, _): &(crate::select::Node, _)| texts[node.entry].id() & (PARTS - 1) == e as u64;
        pick.hits.iter().position(of)
    });
    pick.current = found
        .unwrap_or(s.reading.search.current)
        .min(pick.hits.len().saturating_sub(1));
    pick.begin(ui);
    let generation = s.reading.files.generation;
    pick.media.enter(id, &t.folder, generation);
    let hovered = feed.hovered.take();
    let sheet_of = Sheet {
        s,
        look,
        i,
        t,
        log,
        steps: &feed.steps,
        texts: &texts,
        hovered,
    };
    let mut over = None;
    let mut opened = None;
    let mut matched_row = None;
    if feed.pass == 1 {
        let bytes = t.entries.iter().map(|e| e.text.len()).sum::<usize>();
        feed.estimate = (bytes as f32 / rows.len() as f32 / 90.).clamp(1., 12.);
    }
    let mut names = std::collections::HashSet::new();
    let mut head = None;
    let mut asked = vec![];
    let list = ui.key(("feed", id), |ui| {
        let mut list = ui
            .list(rows.len())
            .estimated_row_height((look.size * 1.3 + look.spacing(6.)) * feed.estimate)
            .fill();
        if !s.reading.above && !feed.holding {
            list = list.stick_to_end()
        }
        list.row_key(|k| row_key(&rows[k], &texts, k))
            .show(|ui, k| {
                match rows[k] {
                    Row::Section(at) | Row::Prompt(_, at, ..) | Row::Score(Some(at)) => {
                        texts[at].index(&mut names)
                    }
                    Row::Text(at, ..) => texts[at as usize].index(&mut names),
                    _ => {}
                }
                let row = ui.row().w_fill().pl(pad.left - edge).pr(pad.right - edge);
                let (_, area) = row.children_with_response(|ui| {
                    let sheet = ui.column().w_fill().px(edge);
                    sheet.children(|ui| {
                        let (link, at) = sheet_of.draw(ui, pick, &rows[k]);
                        opened = link.or(opened);
                        over = at.or(over)
                    })
                });
                match rows[k] {
                    Row::Head(e) if Some(e) == newest => head = Some(area.rect()),
                    Row::Prompt(..) if area.rect().w > 0. => asked.push((k, area.rect())),
                    _ => {}
                }
                if matched_row.is_none() && pick.current_line.is_some() {
                    matched_row = Some((k, area.rect()))
                }
            })
    });
    fade_end(ui, s, look, &list, STATUS_H);
    feed.top = ui.scroll_viewport(&list).map_or(0., |view| view.y);
    feed.hovered = over;
    if over != hovered {
        ui.request_repaint()
    }
    if s.reading.search.reveal || found.is_some() {
        feed.revealing = 5
    }
    if let Some(e) = place_of
        && found.is_none()
    {
        let files = |row: &Row| query.is_empty() && matches!(row, Row::Outputs(at) if *at == e);
        let row = rows.iter().position(files);
        if let Some(row) = row.or_else(|| rows.iter().position(|row| row.entry() == Some(e))) {
            ui.scroll_to_row(&list, row)
        }
    } else if feed.revealing > 0
        && let Some((node, hit)) = pick.hits.get(pick.current)
    {
        let holds = |at: usize, part: Option<(f32, u32)>| {
            at == node.entry
                && part.is_none_or(|(width, part)| {
                    let reply = texts[at].reply();
                    part == piece_at(ui, look, reply, node.row, width, hit.start) as u32
                })
        };
        let row = matched_row.map(|(k, _)| k).or_else(|| {
            rows.iter().position(|row| match row {
                Row::Section(at) => *at == node.entry,
                &Row::Text(at, row, part) => row as usize == node.row && holds(at as usize, part),
                Row::Prompt(_, at, lines, part, _) => {
                    lines.contains(&node.row) && holds(*at, *part)
                }
                Row::Step(.., at) | Row::Score(at) => *at == Some(node.entry),
                _ => false,
            })
        });
        if let Some(row) = row {
            // Virtual rows can wrap again once their measured width replaces the estimate.
            if let (Some((_, area)), Some(line), Some(view)) =
                (matched_row, pick.current_line, ui.scroll_viewport(&list))
                && area.h > view.h
                && view.h > 0.
            {
                let within = (line.y - area.y - (view.h - line.h).max(0.) * 0.5).max(0.);
                ui.set_top_row(&list, row, within)
            } else {
                ui.scroll_to_row(&list, row)
            }
            feed.revealing -= 1;
            if feed.revealing > 0 {
                ui.request_repaint()
            }
        }
    } else {
        feed.revealing = 0
    }
    let growing = newest.is_some_and(|e| t.entries[e].open || feed.shown < length as f32);
    let line = question_height(look);
    let view = ui.scroll_viewport(&list).filter(|view| view.h > 4. * line);
    feed.answered = None;
    let jumps = s.to_end || s.reading.jump;
    if let Some(view) = view.filter(|_| s.settings.prefs.hold_replies && !jumps) {
        let top = view.y + line;
        let start = rows
            .iter()
            .rposition(|row| matches!(row, Row::Head(e) if Some(*e) == newest));
        let first = ui.top_row(&list).0;
        let passed = match head {
            Some(head) => head.w > 0. && head.y < top,
            None => start.is_some_and(|start| start < first),
        };
        if !s.reading.above && !feed.holding && growing && passed && feed.held != newest {
            feed.held = newest;
            feed.holding = true
        }
        if feed.holding {
            let offset = ui.scroll_offset(&list);
            match (head, start) {
                // A row that was just added has no place yet.
                _ if std::mem::take(&mut feed.moved) || head.is_some_and(|head| head.w == 0.) => {}
                (Some(head), _) if top - head.y > 0.5 && offset > 0. => {
                    ui.set_scroll_offset(&list, (offset - top + head.y).max(0.));
                    feed.moved = true
                }
                (None, Some(start)) => {
                    ui.set_top_row(&list, start, 0);
                    feed.moved = true
                }
                _ => feed.holding = !s.reading.above && growing,
            }
            ui.request_repaint()
        }
        let prompt = |row: &Row| match row {
            Row::Prompt(e, ..) => Some(*e),
            _ => None,
        };
        let covered = |&&(_, area): &&(usize, cpui::Rect)| area.y < top && area.y + area.h > top;
        if (s.reading.above || feed.holding) && !asked.iter().any(|row| covered(&row)) {
            let before = asked.iter().rfind(|(_, area)| area.y + area.h <= top);
            let last = before.map_or(first, |&(k, _)| k);
            feed.answered = rows[..rows.len().min(last + 1)]
                .iter()
                .rev()
                .find_map(prompt)
        }
    } else {
        feed.holding = false
    }
    feed.rows = rows;
    pick.finish(ui, &texts, &list);
    if let Some(text) = pick.quoted(ui, look, &texts, &list) {
        s.send(Msg::Read(Read::Quote(text)))
    }
    if searched && query.is_empty() {
        crate::memory::give_back_memory()
    }
    if let Some(link) = opened {
        s.send(Msg::Read(Read::Open(Destination::Link(link.to_owned()))))
    }
    if !names.is_empty() {
        s.reading.files.pending.extend(names);
        ui.request_repaint()
    }
    let count = pick.hits.len();
    if place_of.is_some() {
        s.timeline.search.locate = None;
        s.reading.above = true
    }
    if let Some(found) = found {
        s.reading.search.current = found
    }
    place(ui, s, &list, count)
}
fn question_height(look: &Look) -> f32 {
    look.spacing(12.) + 20.
}
/// The question over the transcript while its answer fills the view.
pub fn question_line(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look, feed: &Feed, top: f32) {
    let prompt = feed
        .answered
        .and_then(|e| s.stage.threads[i].entries.get(e));
    let Some((e, prompt)) = feed.answered.zip(prompt) else {
        return;
    };
    let text = nimbeam_core::headline(&prompt.text, 200);
    let height = question_height(look);
    let edge = paper_edge(s, look);
    let pad = column_pad(look, 0., 0., 0.);
    cover_top(ui, s, look, top, height, feed.top);
    let line = ui.row().absolute().top(top).left(0).right(0).h(height);
    let line = line.pl(pad.left - edge).pr(pad.right - edge);
    line.children(|ui| {
        let r = menu_item(ui, look, false, 0.).w_fill().h_fill().px(edge);
        let r = r.gap(6).children(|ui| {
            lead_mark(ui, |ui| symbol(ui, look, "arrow.up", 11., FAINT));
            caption(ui, look, &text, 13., Face::Medium, SOFT).w_fill();
            action(ui, &t!("Go to {text}", text), false, height)
        });
        on(s, r, || Msg::Read(Read::Entry(e)))
    });
}
/// Moves the list to where the state wants it and keeps the place of the reader.
fn place(ui: &mut Ui<'_>, s: &mut State, list: &Response, count: usize) {
    use std::mem::take;
    s.pick.copy = false;
    s.reading.search.count = count;
    let reveal = take(&mut s.reading.search.reveal);
    let end = take(&mut s.to_end) | take(&mut s.reading.jump);
    if end {
        s.timeline.restore = None;
        s.reading.above = false;
        ui.scroll_to_end(list);
        return;
    }
    if ui.scroll_metrics(list).is_none() && s.timeline.restore.is_none() && !reveal {
        s.timeline.restore = s.current.and_then(|id| s.timeline.places.get(&id).copied())
    }
    if let Some(p) = s.timeline.restore.take() {
        s.reading.above = true;
        ui.set_top_row(list, p.row, p.top);
        return;
    }
    let (row, top) = ui.top_row(list);
    let offset = ui.scroll_offset(list);
    let end = ui.scroll_metrics(list).map_or(0., |m| m.max_offset());
    s.reading.above |= offset + 8. < end;
    track_passage(s, Passage { row, top }, offset, end)
}
fn row_key(row: &Row, texts: &[Text<'_>], k: usize) -> (u8, u64, usize, usize) {
    match row {
        Row::Gap(_) => (0, 0, k, 0),
        Row::Head(e) => (1, *e as u64, 0, 0),
        Row::Section(at) => (12, texts[*at].id(), 0, 0),
        &Row::Text(at, row, part) => {
            let part = part.map_or(0, |(_, part)| part as usize);
            (2, texts[at as usize].id(), row as usize, part)
        }
        Row::Prompt(e, _, lines, part, _) => {
            let part = part.map_or(0, |(_, part)| part as usize);
            (3, *e as u64, lines.start, part)
        }
        Row::Restored(e) => (4, *e as u64, 0, 0),
        Row::Fault(e) => (5, *e as u64, 0, 0),
        Row::Group(batch, _) => (6, batch[0] as u64, 0, 0),
        Row::Step(e, ..) => (7, *e as u64, 0, 0),
        Row::Score(_) => (8, 0, 0, 0),
        Row::Resume => (9, 0, 0, 0),
        Row::MissingOutput(e) => (10, *e as u64, 0, 0),
        Row::Outputs(e) => (11, *e as u64, 0, 0),
    }
}
/// What the rows of one pass are drawn from.
pub struct Sheet<'a, 'b> {
    pub s: &'a State,
    pub look: &'a Look,
    pub i: usize,
    pub t: &'a Thread,
    pub log: &'a ToolLog,
    pub steps: &'a HashMap<usize, Step>,
    pub texts: &'b [Text<'a>],
    hovered: Option<usize>,
}
impl<'a> Sheet<'a, '_> {
    /// Draws a row and returns the opened link and the entry below the pointer.
    fn draw(
        &self,
        ui: &mut Ui<'_>,
        pick: &mut Pick,
        row: &Row,
    ) -> (Option<&'a str>, Option<usize>) {
        let (s, look) = (self.s, self.look);
        match row {
            Row::Gap(height) => ui.row().size(1, *height).children(|_| {}),
            &Row::Section(at) => {
                let reply = self.texts[at].reply();
                let mut link = None;
                let (_, area) = ui
                    .column()
                    .w_fill()
                    .when(reply.id >= SECTION && !self.texts[at].continuation(), |c| {
                        c.pt(look.spacing(10.))
                    })
                    .children_with_response(|ui| {
                        for (row, block) in reply.blocks.iter().enumerate() {
                            let opened = ui.key(row, |ui| {
                                if matches!(block.kind, Kind::Media(..)) {
                                    self.media(ui, pick, at, row)
                                } else {
                                    render_row(ui, look, pick, at, reply, row, None)
                                }
                            });
                            link = opened.or(link)
                        }
                    });
                return (
                    link,
                    area.hovered().then_some((reply.id & (PARTS - 1)) as usize),
                );
            }
            &Row::Text(at, row, part) => {
                let (at, row) = (at as usize, row as usize);
                let part = part.map(|(width, part)| (width, part as usize));
                let reply = self.texts[at].reply();
                if reply.id & DETAIL != 0 {
                    return (self.console(ui, pick, at, row), None);
                }
                if matches!(reply.blocks[row].kind, Kind::Media(..)) {
                    return (self.media(ui, pick, at, row), None);
                }
                if self
                    .t
                    .entries
                    .get(reply.id as usize)
                    .is_some_and(|item| item.kind == EntryKind::Fault)
                {
                    let spot = (reply.id, 0);
                    let (link, r) = ui
                        .row()
                        .w_fill()
                        .pr(38)
                        .gap(6)
                        .items_start()
                        .when(row == 0, |r| r.min_h(34).pt(7))
                        .children_with_response(|ui| {
                            lead_mark(ui, |ui| {
                                if row == 0 {
                                    symbol(ui, look, "exclamationmark.circle.fill", 13., FAULT)
                                }
                            });
                            let link = render_row(ui, look, pick, at, reply, row, part);
                            if row == 0
                                && corner(
                                    ui,
                                    look,
                                    pick.over(spot),
                                    &[("doc.on.doc", t!("Copy error"))],
                                )
                                .is_some()
                            {
                                ui.copy_text(entry_text(&self.t.entries[reply.id as usize]))
                            }
                            link
                        });
                    if r.hovered() {
                        pick.next_code = Some(spot)
                    }
                    return (link, None);
                }
                let (link, r) = ui
                    .column()
                    .w_fill()
                    .children_with_response(|ui| render_row(ui, look, pick, at, reply, row, part));
                return (link, r.hovered().then_some(reply.id as usize));
            }
            Row::Head(e) => return (None, self.head(ui, *e).then_some(*e)),
            Row::Prompt(..) => return self.prompt(ui, pick, row),
            Row::MissingOutput(e) => {
                let alpha = arriving(ui);
                let item = &self.t.entries[*e];
                if !item.about.is_empty()
                    && let Some(command) = super::steps::command_title(&item.text, None)
                {
                    ui.row().pl(24).w_fill().opacity(alpha).children(|ui| {
                        super::code::command(ui, look, &super::code::shell(&command, None), false)
                    });
                }
                ui.row()
                    .pl(24)
                    .h(24)
                    .items_center()
                    .opacity(alpha)
                    .children(|ui| {
                        caption(
                            ui,
                            look,
                            t!("Output was not kept"),
                            12.,
                            Face::Regular,
                            FAINT,
                        );
                    });
            }
            Row::Restored(e) => {
                ui.row().h(26).gap(6).items_center().children(|ui| {
                    caption(
                        ui,
                        look,
                        tr(&self.t.entries[*e].text),
                        12.,
                        Face::Regular,
                        FAINT,
                    );
                    caption(
                        ui,
                        look,
                        &local_time(self.t.entries[*e].checkpoint),
                        12.,
                        Face::Regular,
                        FAINT,
                    );
                    if s.can_restore(&self.t.folder) {
                        let r = icon_button(ui, look, "arrow.counterclockwise", t!("Undo restore"));
                        on(s, r, || Msg::Review(ReviewMsg::Ask(*e)))
                    }
                });
            }
            Row::Fault(e) => self.fault(ui, *e),
            Row::Resume => self.resume(ui),
            Row::Outputs(e) => self.outputs(ui, *e),
            Row::Group(batch, open) => group_row(ui, self, batch, *open),
            Row::Step(..) => step_row(ui, self, pick, row),
            Row::Score(at) => return (score_card(ui, self, pick, *at), None),
        }
        (None, None)
    }
    fn head(&self, ui: &mut Ui<'_>, e: usize) -> bool {
        let item = &self.t.entries[e];
        let (_, r) = ui
            .row()
            .w_fill()
            .h(34)
            .items_center()
            .children_with_response(|ui| {
                face(ui, self.s, self.look, item.agent, 16.);
                if !item.open {
                    match corner(
                        ui,
                        self.look,
                        self.hovered == Some(e),
                        &[
                            ("doc.on.doc", t!("Copy reply")),
                            ("arrow.triangle.branch", t!("Fork from here")),
                        ],
                    ) {
                        Some(0) => ui.copy_text(item.reply()),
                        Some(1) => self.s.send(Msg::Fork(self.t.id, Some(e))),
                        _ => (),
                    }
                }
            });
        r.hovered()
    }
    fn prompt(
        &self,
        ui: &mut Ui<'_>,
        pick: &mut Pick,
        row: &Row,
    ) -> (Option<&'a str>, Option<usize>) {
        let &Row::Prompt(e, at, ref lines, part, last) = row else {
            return (None, None);
        };
        let first = lines.start == 0 && part.is_none_or(|(_, part)| part == 0);
        let part = part.map(|(width, part)| (width, part as usize));
        let (s, look) = (self.s, self.look);
        let reply = self.texts[at].reply();
        let font = look.font(look.size, Face::Regular, true);
        let known = (BUBBLE, font.size, look.revision);
        let mut width = self.texts[at].width(known, |reply| {
            let mut width = 8.0_f32;
            let words = reply.blocks.iter();
            let words = words.filter(|b| !matches!(b.kind, Kind::Media(..)));
            for body in words.filter_map(|b| b.cells.first()) {
                // A line this long fills the bubble at every text size.
                width = if body.text.len() > 400 {
                    BUBBLE
                } else {
                    width.max(ui.font_system().measure(font, &body.text).ceil() + 4.)
                };
                if width >= BUBBLE {
                    break;
                }
            }
            width
        });
        for (row, block) in reply.blocks.iter().enumerate() {
            if let Kind::Media(kind, _) = block.kind {
                let size = pick.media.size(reply.id, row, PICTURE);
                let size = size.filter(|_| kind != nimbeam_core::Media::Audio);
                width = width.max(match size {
                    Some((w, _)) => w,
                    None => {
                        let font = look.font(13., Face::Regular, false);
                        let name = ui.font_system().measure(font, &block.cells[0].text);
                        (name.ceil() + 45.).min(PICTURE)
                    }
                })
            }
        }
        let from = self.t.entries[e].from.map(|id| (id, s.sender(self.t, id)));
        if let Some((_, name)) = from {
            let font = look.font(12., Face::Medium, false);
            width = width.max(ui.font_system().measure(font, name).ceil() + 22.)
        }
        let mut opened = None;
        let radius = look.radius(14.);
        let menu = s.history.menu == Some(e);
        let shown = if self.hovered == Some(e) || menu {
            1.
        } else {
            0.
        };
        let (_, area) = ui
            .row()
            .w_fill()
            .justify_end()
            .items_start()
            .children_with_response(|ui| {
                ui.row()
                    .w(90)
                    // A first part of one line is lower than the buttons beside it.
                    .when(first, |r| r.h(34).mb(if last { 0. } else { -16. }))
                    .pr(60)
                    .items_center()
                    .justify_end()
                    .opacity(shown)
                    .focus_within(|s| s.opacity(1.))
                    .children(|ui| {
                        if !first {
                            return;
                        }
                        let r = square(ui, look, t!("Rewind to here"), menu, |ui| {
                            symbol(ui, look, "arrow.uturn.backward", 12., FAINT)
                        });
                        on(s, r, || Msg::Rewind(RewindMsg::Open(e)));
                        if menu {
                            rewind_menu(ui, self, e, r.rect())
                        }
                        match corner(
                            ui,
                            look,
                            shown > 0.,
                            &[
                                ("doc.on.doc", t!("Copy prompt")),
                                ("arrow.triangle.branch", t!("Fork from here")),
                            ],
                        ) {
                            Some(0) => ui.copy_text(&self.t.entries[e].text),
                            Some(1) => s.send(Msg::Fork(self.t.id, Some(e))),
                            _ => (),
                        }
                    });
                ui.column()
                    .w_fill()
                    .max_w(width.min(BUBBLE) + 28.)
                    .px(14)
                    .when(first, |c| c.rounded_t(radius).pt(look.spacing(9.)))
                    .when(last, |c| c.rounded_b(radius).pb(look.spacing(9.)))
                    .bg(look.color(MIST))
                    .children(|ui| {
                        if let Some((id, name)) = from.filter(|_| first) {
                            let r = ui.row().h(20).gap(5).items_center().children(|ui| {
                                symbol(ui, look, "arrow.turn.down.right", 11., FAINT);
                                caption(ui, look, name, 12., Face::Medium, SOFT);
                                action(ui, &t!("From {name}", name), false, 20.)
                            });
                            on(s, r, || Msg::Open(id))
                        }
                        for row in lines.clone() {
                            let picture = matches!(reply.blocks[row].kind, Kind::Media(..));
                            let line = ui.column().w_fill();
                            let line = line.when(picture, |r| r.max_w(PICTURE).py(4));
                            let link = line.children(|ui| {
                                ui.key(row, |ui| render_row(ui, look, pick, at, reply, row, part))
                            });
                            opened = link.or(opened)
                        }
                    })
            });
        (opened, area.hovered().then_some(e))
    }
    fn resume(&self, ui: &mut Ui<'_>) {
        let look = self.look;
        let r = ui
            .row()
            .h(28)
            .pl(10)
            .pr(13)
            .gap(7)
            .items_center()
            .rounded(look.radius(14.))
            .bg(look.color(MIST))
            .hover(|s| s.bg(look.color(look.chosen())))
            .children(|ui| {
                symbol(ui, look, "play.fill", 10., ACCENT);
                caption(ui, look, t!("Continue"), 12., Face::Medium, INK);
                action(ui, t!("Continue the interrupted run"), false, 28.)
            });
        hint_label(ui, look, &r, t!("The run was interrupted"), "");
        on(self.s, r, || Msg::Guard(GuardMsg::Resume(self.t.id)))
    }
    /// The documents a turn has made.
    fn outputs(&self, ui: &mut Ui<'_>, e: usize) {
        let (s, look) = (self.s, self.look);
        let open = |to| Msg::Read(Read::Open(to));
        ui.row().w_fill().gap(6).flex_wrap().children(|ui| {
            for (k, file) in self.t.entries[e].outputs.iter().enumerate() {
                let name = folder_name(&file.path);
                let (size, tone) = match file.size {
                    0 => (t!("Empty").into(), WAIT),
                    size => (size_label(size), FAINT),
                };
                let card = ui.row().h(32).pl(10).pr(2).gap(6).items_center();
                let card = card.rounded(look.radius(8.)).border(1, look.color(LINE));
                card.children(|ui| {
                    let r = ui.key(k, |ui| {
                        ui.row().h_fill().gap(6).items_center().children(|ui| {
                            symbol(ui, look, output_mark(name), 13., SOFT);
                            let font = look.font(13., Face::Regular, false);
                            let width = ui.font_system().measure(font, name).ceil() + 2.;
                            caption(ui, look, name, 13., Face::Regular, INK).w(width.min(260.));
                            caption(ui, look, &size, 12., Face::Regular, tone);
                            action(ui, &t!("Open {name}", name), false, 30.)
                        })
                    });
                    hint_label(ui, look, &r, &file.path, "");
                    on(s, r, || open(Destination::DefaultApp(file.path.clone())));
                    let r = ui.key((k, "show"), |ui| {
                        text_button(ui, look, "folder", tr(crate::REVEAL))
                    });
                    on(s, r, || open(Destination::Reveal(file.path.clone())))
                });
            }
        });
    }
    fn fault(&self, ui: &mut Ui<'_>, e: usize) {
        let (s, look, t) = (self.s, self.look, self.t);
        let g = &s.stage;
        let restore = t.entries[e].checkpoint != 0 && s.can_restore(&t.folder);
        let retry = e + 1 == t.entries.len() && can_retry(g, self.i);
        if !restore && !retry {
            return;
        }
        ui.row()
            .w_fill()
            .pl(24)
            .gap(2)
            .items_center()
            .children(|ui| {
                if restore {
                    let r = icon_button(ui, look, "arrow.counterclockwise", t!("Undo restore"));
                    on(s, r, || Msg::Review(ReviewMsg::Ask(e)))
                }
                if !retry {
                    return;
                }
                let r = icon_button(ui, look, "arrow.clockwise", t!("Try again"));
                on(s, r, || Msg::Read(Read::Retry));
                if t.limit_reset(&g.usage).is_some() {
                    let r = icon_button(ui, look, "clock", t!("Continue when the limit resets"));
                    on(s, r, || Msg::Cue(CueMsg::Resume(t.id)))
                }
                if can_share_proxy(&t.folder, &t.entries[e].text)
                    && let Some(host) = nimbeam_core::host_of(&t.folder)
                {
                    let host = host.display_name();
                    let label = t!("Use this computer's network");
                    let r = chip(ui, look, label, |ui| symbol(ui, look, "server", 12., WAIT));
                    let hint = t!("{host} has no proxy. Opens the Network settings.", host);
                    hint_label(ui, look, &r, &hint, "");
                    on(s, r, || Msg::Preference(Preference::Show(Section::Network)))
                }
                for m in g.alternatives(self.i) {
                    let label = t!("Continue with {name}", name = s.settings.label(m));
                    let r = ui.key(member_key(m), |ui| {
                        square(ui, look, &label, false, |ui| {
                            face(ui, s, look, m.agent, 18.);
                        })
                    });
                    let (thread, member) = (t.id, m);
                    on(s, r, || Msg::Continue { thread, member })
                }
            })
    }
}

/// Whether an agent on a host failed as it does without the proxy that this computer has.
fn can_share_proxy(folder: &str, fault: &str) -> bool {
    const SIGNS: [&str; 15] = [
        "unable to connect",
        "connection error",
        "failed to connect",
        "econn",
        "etimedout",
        "enotfound",
        "eai_again",
        "timed out",
        "timeout",
        "fetch failed",
        "resolve",
        "network",
        "sending request",
        "region",
        "location",
    ];
    let fault = fault.to_ascii_lowercase();
    SIGNS.iter().any(|sign| fault.contains(sign)) && nimbeam_core::could_share_proxy(folder)
}

/// What goes back to the point before a prompt. The files are only offered with a checkpoint.
fn rewind_menu(ui: &mut Ui<'_>, sheet: &Sheet<'_, '_>, e: usize, at: cpui::Rect) {
    let (s, look, t) = (sheet.s, sheet.look, sheet.t);
    let files = t.entries[e].checkpoint != 0 && s.can_restore(&t.folder);
    menu_at(ui, s, look, at, 216., |ui| {
        if files {
            let r = menu_line(
                ui,
                look,
                "arrow.uturn.backward",
                t!("Conversation and files"),
                "",
            );
            claim(ui, s, &r, Focus::Menu("rewind"));
            on(s, r, || Msg::Rewind(RewindMsg::Both(e)));
        }
        let r = menu_line(ui, look, "text.bubble", t!("Conversation"), "");
        if !files {
            claim(ui, s, &r, Focus::Menu("rewind"))
        }
        on(s, r, || Msg::Rewind(RewindMsg::Conversation(e)));
        if files {
            let r = menu_line(ui, look, "doc", t!("Files"), "");
            on(s, r, || Msg::Rewind(RewindMsg::Files(e)))
        }
    })
}

fn output_mark(name: &str) -> &'static str {
    let end = name.rsplit('.').next().unwrap_or_default();
    match nimbeam_core::media(name) {
        Some(nimbeam_core::Media::Picture) => "photo",
        Some(nimbeam_core::Media::Video) => "video",
        Some(nimbeam_core::Media::Audio) => "music",
        None => match end.to_ascii_lowercase().as_str() {
            "xls" | "xlsx" | "ods" | "csv" | "tsv" | "numbers" => "tablecells",
            "zip" => "archivebox",
            _ => "doc",
        },
    }
}
/// Tells that the agent keeps getting the same result.
fn repeating(ui: &mut Ui<'_>, look: &Look, step: &str) {
    let alpha = arriving(ui);
    let r = ui.row().h(28).px(6).gap(4).items_center().opacity(alpha);
    let r = r.children(|ui| {
        symbol(ui, look, "arrow.clockwise", 12., WAIT);
        caption(ui, look, t!("Repeats itself"), 12., Face::Regular, WAIT);
        action(ui, t!("Repeats itself"), false, 26.)
    });
    let count = nimbeam_core::REPEATS;
    let step = super::steps::step_words(step);
    let hint = t!("The same result {count} times: {step}", count, step);
    hint_label(ui, look, &r, &hint, "");
}
fn run_time(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s:02}s"),
        (h, m, _) => format!("{h}h {m:02}m"),
    }
}

/// A turning mark. What goes on is read out.
pub fn working(ui: &mut Ui<'_>, look: &Look, text: &str) {
    if look.reduced {
        lead_mark(ui, |ui| symbol(ui, look, "ellipsis", 12., ACCENT));
        return;
    }
    let alpha = arriving(ui);
    ui.row()
        .opacity(alpha)
        .children(|ui| lead_mark(ui, |ui| spinner(ui, look, 11., ACCENT, text)))
}
/// Tells that an agent goes on without a connection to its host.
fn parted(ui: &mut Ui<'_>, s: &State, look: &Look, folder: &str) {
    let Some(host) = nimbeam_core::host_of(folder) else {
        return;
    };
    let name = host.display_name();
    let asks = s.redialing.asking.contains(&host);
    let text = if asks {
        t!("Reconnect")
    } else {
        t!("Reconnecting")
    };
    let r = chip(ui, look, text, |ui| symbol(ui, look, "server", 12., WAIT));
    let hint = t!("No connection to {name}. The agent goes on there.", name);
    hint_label(ui, look, &r, &hint, "");
    on(s, r, || Msg::Host(HostMsg::Again))
}
/// The height of the line below the transcript.
const STATUS_H: f32 = 30.;
/// A line below the transcript that shows whether agents are at work. It keeps its place while it is empty.
pub fn status(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look) {
    let t = &s.stage.threads[i];
    let busy = s.stage.busy(t.id);
    let at_work = busy && s.stage.question(t.id).is_none();
    let preparing = s.project.preparing(t.id);
    let cut_off = s.stage.parted.contains(&t.id);
    let edge = paper_edge(s, look);
    let pad = column_pad(look, 0., 0., 0.);
    let line = ui
        .row()
        .w_fill()
        .h(STATUS_H)
        .pl(pad.left - edge)
        .pr(pad.right - edge);
    line.children(|ui| {
        let sheet = ui.row().fill().items_center().px(edge);
        sheet.children(|ui| {
            if at_work && !retry_button(ui, s, look, t.id) {
                let name = t.conductor.label();
                let text = match t.phase {
                    Phase::Planning => t!("{name} is writing the score", name),
                    Phase::Playing => t!("The ensemble is playing").into(),
                    Phase::Finale => t!("{name} is checking the result", name),
                    Phase::Idle => t!("{name} is working", name),
                };
                working(ui, look, &text)
            }
            if at_work && s.meters.thread == Some(t.id) && s.meters.elapsed > 0 {
                let time = run_time(s.meters.elapsed);
                digits(ui, look, &time, 12., Face::Regular, FAINT);
            }
            if at_work && let Some(step) = s.stage.repeats.get(&t.id) {
                repeating(ui, look, step)
            }
            if cut_off {
                parted(ui, s, look, &t.folder)
            } else if at_work && s.meters.thread == Some(t.id) && s.meters.quiet > 0 {
                quiet_time(ui, look, s.meters.quiet)
            }
            if preparing {
                let text = t!("Setting up the copy");
                working(ui, look, text);
                caption(ui, look, text, 12., Face::Regular, SOFT);
                ui.row().size(8, 1).children(|_| {});
                let r = chip(ui, look, t!("Stop"), |_| {});
                on(s, r, || Msg::Project(ProjectMsg::Stop(t.id)))
            }
            ui.spacer();
            if s.review.open {
                collect_comments(ui, s, t.id, look)
            }
            if !t.plan.is_empty() {
                ui.row()
                    .pr(look.spacing(2.))
                    .items_center()
                    .focus_within(|r| r.ring(1, look.color(ACCENT)))
                    .children(|ui| plan_button(ui, s, look, &t.plan))
            }
            if !s.review.open {
                let alpha = slide(ui, "jump", s.reading.above);
                ui.row().size(28, 28).opacity(alpha).children(|ui| {
                    if alpha > 0. {
                        let r = icon_button(ui, look, "arrow.down", t!("Jump to end"));
                        on(s, r, || Msg::Read(Read::End))
                    }
                })
            }
        })
    })
}
