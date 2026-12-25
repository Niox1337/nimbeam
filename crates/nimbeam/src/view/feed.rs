use super::{
    code::{code_block, code_line},
    inline::{Files, inline_text},
    markdown::{Block, Kind, MarkdownCache, Reply},
    reply::{piece_at, pieces, render_row},
    review::collect_comments,
    score::score_card,
    steps::{group_row, step_row},
    theme::{Face, caption},
    usage::{plan_button, quiet_time, retry_button},
    widgets::*,
};
use crate::{
    lexer::{LexState, file_language},
    select::{Pick, matches},
    *,
};
use cpui::{Response, Ui};
use nimbeam_core::{Entry, EntryKind, Phase, Thread, Tool, ToolLog};
use std::collections::HashMap;

/// What the transcript of the open thread keeps between two passes.
#[derive(Default)]
pub struct Feed {
    pub pick: Pick,
    thread: Option<u64>,
    newest: Option<usize>,
    text: MarkdownCache,
    /// Prompts, faults and details of steps, each with the stamp of its source.
    plain: HashMap<u64, (u64, Reply)>,
    found: Option<(String, u64)>,
    hovered: Option<usize>,
    shown: f32,
    drawn_at: f32,
    /// The height of the question that lies over the transcript.
    pub question: f32,
}
/// One row of the virtual list.
pub enum Row {
    Gap(f32),
    Head(usize),
    /// A row of the reply at the first position.
    Text(usize, usize, Option<(f32, usize)>),
    Prompt(usize, usize),
    Restored(usize),
    Fault(usize),
    Group(Vec<usize>, bool),
    Step(usize, usize, bool, bool),
    Score(Option<usize>),
}
impl Row {
    fn entry(&self) -> Option<usize> {
        match self {
            Row::Head(e) | Row::Prompt(e, _) | Row::Restored(e) | Row::Fault(e) => Some(*e),
            Row::Step(e, ..) => Some(*e),
            _ => None,
        }
    }
}
/// The bits of an identifier below the number of the part.
const PARTS: u64 = 1 << 24;
const PART: u64 = 1 << 40;
const DETAIL: u64 = 1 << 41;

/// The identifier of a step or a group of steps that can be opened.
pub fn fold_id(thread: u64, first: usize, group: bool) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (thread, first, group).hash(&mut h);
    h.finish()
}

impl Feed {
    fn plain(&mut self, id: u64, stamp: u64, make: impl FnOnce() -> Reply) {
        if self.plain.get(&id).is_none_or(|(old, _)| *old != stamp) {
            self.plain.insert(id, (stamp, make()));
        }
    }
    /// Parses what has changed since the last pass.
    fn read(&mut self, t: &Thread, log: &ToolLog, files: &Files, newest: Option<usize>) {
        for (e, item) in t.entries.iter().enumerate() {
            let id = e as u64;
            match item.kind {
                EntryKind::Reply => {
                    let text = if newest == Some(e) {
                        &item.text[..item.text.floor_char_boundary(self.shown as usize)]
                    } else {
                        &item.text
                    };
                    self.text
                        .update(id, (item.rev << 32) ^ text.len() as u64, text, files);
                }
                EntryKind::Prompt | EntryKind::Fault => {
                    let tone = if item.kind == EntryKind::Fault {
                        FAULT
                    } else {
                        INK
                    };
                    self.plain(id, item.rev ^ files.generation << 32, || {
                        lines(id, &item.text, files, tone)
                    })
                }
                EntryKind::Step => {
                    if let Some(call) = log.details.get(&e)
                        && has_detail(call)
                    {
                        let stamp = item.rev << 32 ^ (call.output.len() + call.diffs.len()) as u64;
                        self.plain(id | DETAIL, stamp, || detail(id | DETAIL, call))
                    }
                }
                EntryKind::Score => {
                    for (p, part) in t.score.iter().enumerate() {
                        let text = if part.result.is_empty() {
                            &part.prompt
                        } else {
                            &part.result
                        };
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
        self.shown += (left * (1. - (-10. * passed).exp())).clamp(1., left);
        ui.request_repaint_after(std::time::Duration::from_millis(33))
    }
}
fn has_detail(call: &Tool) -> bool {
    !call.command.is_empty() || !call.output.is_empty() || call.code != 0 || !call.diffs.is_empty()
}
fn lines(id: u64, text: &str, files: &Files, tone: Tone) -> Reply {
    let mut reply = Reply::new(id);
    reply.blocks.extend(
        text.split('\n')
            .map(|line| Block::one(Kind::Line(tone), inline_text(line, files, tone))),
    );
    reply
}
/// The command, output and changes of a tool call.
fn detail(id: u64, call: &Tool) -> Reply {
    let source = step_text(call);
    let mut reply = if source.is_empty() {
        Reply::new(id)
    } else {
        code_block(id, "", &source, &call.output)
    };
    for diff in &call.diffs {
        let path = inline_text(&diff.path, &Files::default(), SOFT);
        reply.blocks.push(Block::one(Kind::Line(SOFT), path));
        let old: Vec<&str> = split(&diff.before);
        let new: Vec<&str> = split(&diff.after);
        let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let rest = old.len().min(new.len()) - head;
        let tail = old.iter().rev().zip(new.iter().rev());
        let tail = tail.take(rest).take_while(|(a, b)| a == b).count();
        let language = file_language(&diff.path);
        for (side, lines) in [
            (REMOVED, &old[head..old.len() - tail]),
            (ADDED, &new[head..new.len() - tail]),
        ] {
            let mut state = LexState::default();
            reply.blocks.extend(
                lines.iter().map(|l| {
                    Block::one(Kind::Diff(side), code_line(l, language, &mut state, false))
                }),
            )
        }
    }
    reply
}
fn split(text: &str) -> Vec<&str> {
    if text.is_empty() {
        vec![]
    } else {
        text.split('\n').collect()
    }
}

/// The rows of a thread and the texts they show.
struct Plan<'a> {
    s: &'a State,
    t: &'a Thread,
    log: &'a ToolLog,
    steps: Steps,
    text: &'a MarkdownCache,
    plain: &'a HashMap<u64, (u64, Reply)>,
    texts: Vec<&'a Reply>,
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
        let reply = self
            .text
            .get(id)
            .or_else(|| self.plain.get(&id).map(|(_, r)| r))?;
        self.texts.push(reply);
        Some(self.texts.len() - 1)
    }
    fn body(&mut self, ui: &Ui<'_>, look: &Look, id: u64, width: f32) {
        if let Some(at) = self.reply(id) {
            let rows = &mut self.rows;
            pieces(ui, look, self.texts[at], width, |row, part| {
                rows.push(Row::Text(at, row, part))
            })
        }
    }
    fn step(&mut self, ui: &Ui<'_>, look: &Look, e: usize, depth: usize, width: f32) {
        let call = self.log.details.get(&e).filter(|call| has_detail(call));
        let children = self.steps.children.get(&e).cloned().unwrap_or_default();
        let open = self.open(e, false) || self.steps.detail.contains(&e);
        let more = call.is_some() || !children.is_empty();
        self.rows.push(Row::Step(e, depth, open, more));
        for &child in children.iter().rev() {
            if open || !self.t.entries[e].child && self.steps.keep.contains(&child) {
                self.step(ui, look, child, depth + 1, width)
            }
        }
        if open && call.is_some() {
            self.body(ui, look, e as u64 | DETAIL, width)
        }
    }
    fn batch(
        &mut self,
        ui: &Ui<'_>,
        look: &Look,
        batch: &mut Vec<usize>,
        settled: bool,
        width: f32,
    ) {
        let batch = std::mem::take(batch);
        let Some(&first) = batch.first() else { return };
        let grouped = settled && batch.len() > 1;
        let open = !grouped
            || self.open(first, true)
            || batch.iter().any(|e| self.steps.found.contains(e));
        if grouped {
            self.rows.push(Row::Group(batch.clone(), open))
        }
        for e in batch {
            if open || self.steps.keep.contains(&e) {
                self.step(ui, look, e, 0, width)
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
    fn collect(&mut self, ui: &Ui<'_>, look: &Look, width: f32) {
        let t = self.t;
        let mut batch = vec![];
        for (e, item) in t.entries.iter().enumerate() {
            if self.is_call(e, item) {
                if item
                    .parent
                    .is_some_and(|p| p < e && self.steps.children.contains_key(&p))
                {
                    continue;
                }
                if item.child {
                    self.batch(ui, look, &mut batch, true, width);
                    self.step(ui, look, e, 0, width)
                } else {
                    batch.push(e)
                }
                continue;
            }
            self.batch(ui, look, &mut batch, true, width);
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
                        self.rows.push(Row::Prompt(e, at))
                    }
                }
                EntryKind::Reply => {
                    self.rows.push(Row::Head(e));
                    self.body(ui, look, id, width)
                }
                EntryKind::Step if item.checkpoint != 0 => self.rows.push(Row::Restored(e)),
                EntryKind::Step => self.rows.push(Row::Step(e, 0, false, false)),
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
        }
        let settled = !self.s.stage.busy(t.id);
        self.batch(ui, look, &mut batch, settled, width)
    }
}

/// The transcript of the open thread. Only the rows in view are drawn.
pub fn feed(ui: &mut Ui<'_>, s: &mut State, i: usize, scene: &mut Scene) {
    let Scene { look, feed, .. } = scene;
    let look = &*look;
    let id = s.stage.threads[i].id;
    if feed.thread != Some(id) {
        *feed = Feed {
            thread: Some(id),
            shown: f32::MAX,
            ..Feed::default()
        }
    }
    let empty = ToolLog::default();
    let newest = s.stage.threads[i]
        .entries
        .iter()
        .rposition(|e| e.kind == EntryKind::Reply);
    let length = newest.map_or(0, |e| s.stage.threads[i].entries[e].text.len());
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
    feed.read(t, log, &s.reading.files, newest);
    let edge = paper_edge(s, look);
    let pad = column_pad(ui, look, 0., 0., 0.);
    let width = ui.available_width() - pad.left - pad.right;
    let query = &s.reading.search.field;
    let mut plan = Plan {
        s,
        t,
        log,
        steps: step_tree(t, log, query),
        text: &feed.text,
        plain: &feed.plain,
        texts: vec![],
        rows: vec![Row::Gap(12.)],
    };
    plan.collect(ui, look, width);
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
    let stamp = rows.len() as u64 ^ (length as u64) << 32;
    if feed
        .found
        .as_ref()
        .is_none_or(|(q, at)| q != query || *at != stamp)
    {
        pick.hits = matches(&texts, query);
        feed.found = Some((query.clone(), stamp))
    }
    // A result of the search over all threads names the entry to go to.
    let place_of = s.timeline.search.locate.filter(|&e| e < t.entries.len());
    let found = place_of.and_then(|e| {
        let of =
            |(node, _): &(crate::select::Node, _)| texts[node.entry].id & (PARTS - 1) == e as u64;
        pick.hits.iter().position(of)
    });
    pick.current = found
        .unwrap_or(s.reading.search.current)
        .min(pick.hits.len().saturating_sub(1));
    pick.begin(ui);
    let paper = picture_paper(s, look);
    let hovered = feed.hovered.take();
    let sheet_of = Sheet {
        s,
        look,
        i,
        t,
        log,
        texts: &texts,
        hovered,
    };
    let mut over = None;
    let mut opened = None;
    let list = ui.key(("feed", id), |ui| {
        let mut list = ui
            .list(rows.len())
            .estimated_row_height(look.size * 1.3 + look.spacing(6.))
            .fill();
        if !s.reading.above {
            list = list.stick_to_end()
        }
        list.row_key(|k| row_key(&rows[k], &texts, k))
            .show(|ui, k| {
                let row = ui.row().w_fill().pl(pad.left - edge).pr(pad.right - edge);
                row.children(|ui| {
                    let sheet = ui.column().w_fill().px(edge);
                    sheet
                        .when_some(paper, |c, paper| c.bg(paper))
                        .children(|ui| {
                            let (link, at) = sheet_of.draw(ui, pick, &rows[k]);
                            opened = link.or(opened);
                            over = at.or(over)
                        })
                })
            })
    });
    feed.hovered = over;
    if over != hovered {
        ui.request_repaint()
    }
    if let Some(e) = place_of
        && found.is_none()
    {
        if let Some(row) = rows.iter().position(|row| row.entry() == Some(e)) {
            ui.scroll_to_row(&list, row)
        }
    } else if (s.reading.search.reveal || found.is_some())
        && let Some((node, hit)) = pick.hits.get(pick.current)
    {
        let row = rows.iter().position(|row| match row {
            Row::Text(at, row, part) => {
                *at == node.entry
                    && *row == node.row
                    && part.is_none_or(|(width, part)| {
                        part == piece_at(ui, look, texts[*at], *row, width, hit.start)
                    })
            }
            Row::Prompt(_, at) => *at == node.entry,
            Row::Score(at) => *at == Some(node.entry),
            _ => false,
        });
        if let Some(row) = row {
            ui.scroll_to_row(&list, row)
        }
    }
    pick.finish(ui, &texts, &list);
    if let Some(link) = opened {
        s.send(Msg::Read(Read::Open(Destination::Link(link.to_owned()))))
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
/// Moves the list to where the state wants it and keeps the place of the reader.
fn place(ui: &mut Ui<'_>, s: &mut State, list: &Response, count: usize) {
    use std::mem::take;
    s.pick.copy = false;
    s.reading.search.count = count;
    s.reading.search.reveal = false;
    let end = take(&mut s.to_end) | take(&mut s.reading.jump);
    if end {
        s.timeline.restore = None;
        s.reading.above = false;
        ui.scroll_to_end(list);
        return;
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
fn row_key(row: &Row, texts: &[&Reply], k: usize) -> (u8, u64, usize, usize) {
    match row {
        Row::Gap(_) => (0, 0, k, 0),
        Row::Head(e) => (1, *e as u64, 0, 0),
        Row::Text(at, row, part) => (2, texts[*at].id, *row, part.map_or(0, |(_, part)| part)),
        Row::Prompt(e, _) => (3, *e as u64, 0, 0),
        Row::Restored(e) => (4, *e as u64, 0, 0),
        Row::Fault(e) => (5, *e as u64, 0, 0),
        Row::Group(batch, _) => (6, batch[0] as u64, 0, 0),
        Row::Step(e, ..) => (7, *e as u64, 0, 0),
        Row::Score(_) => (8, 0, 0, 0),
    }
}
/// What the rows of one pass are drawn from.
pub struct Sheet<'a, 'b> {
    pub s: &'a State,
    pub look: &'a Look,
    pub i: usize,
    pub t: &'a Thread,
    pub log: &'a ToolLog,
    pub texts: &'b [&'a Reply],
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
            Row::Text(at, row, part) => {
                return (
                    render_row(ui, look, pick, *at, self.texts[*at], *row, *part),
                    None,
                );
            }
            Row::Head(e) => self.head(ui, *e),
            Row::Prompt(e, at) => return self.prompt(ui, pick, *e, *at),
            Row::Restored(e) => {
                ui.row().h(26).gap(6).items_center().children(|ui| {
                    caption(
                        ui,
                        look,
                        &self.t.entries[*e].text,
                        12.,
                        Face::Regular,
                        FAINT,
                    );
                    if s.can_restore(&self.t.folder) {
                        let r = icon_button(ui, look, "arrow.counterclockwise", "Undo restore");
                        on(s, r, || Msg::Review(ReviewMsg::Ask(*e)))
                    }
                });
            }
            Row::Fault(e) => self.fault(ui, *e),
            Row::Group(batch, open) => group_row(ui, self, batch, *open),
            Row::Step(e, depth, open, more) => step_row(ui, self, *e, *depth, *open, *more),
            Row::Score(at) => return (score_card(ui, self, pick, *at), None),
        }
        (None, None)
    }
    fn head(&self, ui: &mut Ui<'_>, e: usize) {
        let item = &self.t.entries[e];
        ui.row()
            .w_fill()
            .h(26)
            .gap(7)
            .items_center()
            .justify_between()
            .children(|ui| {
                face(ui, self.s, self.look, item.agent, 16.);
                if !item.open {
                    let r = text_button(ui, self.look, "doc.on.doc", "Copy reply");
                    on(self.s, r, || Msg::Copy(e))
                }
            });
    }
    fn prompt(
        &self,
        ui: &mut Ui<'_>,
        pick: &mut Pick,
        e: usize,
        at: usize,
    ) -> (Option<&'a str>, Option<usize>) {
        let (s, look) = (self.s, self.look);
        let reply = self.texts[at];
        let font = look.font(look.size, Face::Regular, true);
        let most = (ui.available_width() - 90.).clamp(60., 560.) - 28.;
        let mut width = 8.0_f32;
        for body in reply.blocks.iter().filter_map(|b| b.cells.first()) {
            // A line this long fills the bubble at every text size.
            width = if body.text.len() > 400 {
                most
            } else {
                width.max(ui.font_system().measure(font, &body.text).ceil() + 4.)
            };
            if width >= most {
                break;
            }
        }
        let mut opened = None;
        let shown = if self.hovered == Some(e) { 1. } else { 0. };
        let (_, area) = ui
            .row()
            .w_fill()
            .justify_end()
            .items_start()
            .children_with_response(|ui| {
                ui.row()
                    .w(90)
                    .py(5)
                    .pr(3)
                    .justify_end()
                    .opacity(shown)
                    .focus_within(|s| s.opacity(1.))
                    .children(|ui| {
                        if s.can_restore(&self.t.folder) && self.t.entries[e].checkpoint != 0 {
                            let label = "Restore files to before this";
                            let r = text_button(ui, look, "arrow.uturn.backward", label);
                            on(s, r, || Msg::Review(ReviewMsg::Ask(e)))
                        }
                        let r = text_button(ui, look, "doc.on.doc", "Copy prompt");
                        on(s, r, || Msg::Copy(e));
                        let r = text_button(ui, look, "pencil", "Edit and send again");
                        on(s, r, || Msg::Read(Read::Edit(e)))
                    });
                ui.column()
                    .w(width.min(most) + 28.)
                    .px(14)
                    .py(10)
                    .rounded(look.radius(14.))
                    .bg(look.color(MIST))
                    .children(|ui| {
                        for row in 0..reply.blocks.len() {
                            let link =
                                ui.key(row, |ui| render_row(ui, look, pick, at, reply, row, None));
                            opened = link.or(opened)
                        }
                    })
            });
        (opened, area.hovered().then_some(e))
    }
    fn fault(&self, ui: &mut Ui<'_>, e: usize) {
        let (s, look, t) = (self.s, self.look, self.t);
        let g = &s.stage;
        let restore = t.entries[e].checkpoint != 0 && s.can_restore(&t.folder);
        let retry = e + 1 == t.entries.len() && can_retry(g, self.i);
        if !restore && !retry {
            return;
        }
        ui.row().pt(4).gap(2).items_center().children(|ui| {
            if restore {
                let r = icon_button(ui, look, "arrow.counterclockwise", "Undo restore");
                on(s, r, || Msg::Review(ReviewMsg::Ask(e)))
            }
            if !retry {
                return;
            }
            let r = icon_button(ui, look, "arrow.clockwise", "Try again");
            on(s, r, || Msg::Read(Read::Retry));
            if t.limit_reset(&g.usage).is_some() {
                let r = icon_button(ui, look, "clock", "Continue when the limit resets");
                on(s, r, || Msg::Cue(CueMsg::Resume(t.id)))
            }
            for m in g.alternatives(self.i) {
                let label = format!("Continue with {}", s.settings.label(m));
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

/// A turning mark. What goes on is read out.
pub fn working(ui: &mut Ui<'_>, look: &Look, text: &str) {
    let alpha = arriving(ui);
    ui.row()
        .opacity(alpha)
        .children(|ui| lead_mark(ui, |ui| spinner(ui, look, 11., ACCENT, text)))
}
/// A line below the transcript that shows whether agents are at work. It keeps its place while it is empty.
pub fn status(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look) {
    let t = &s.stage.threads[i];
    let busy = s.stage.busy(t.id);
    let at_work = busy && s.stage.question(t.id).is_none();
    let shown = !t.plan.is_empty() || at_work || s.review.open || t.run.is_some() && !busy;
    let edge = paper_edge(s, look);
    let pad = column_pad(ui, look, 0., 0., 0.);
    let paper = picture_paper(s, look).filter(|_| shown);
    let line = ui
        .row()
        .w_fill()
        .h(30)
        .pl(pad.left - edge)
        .pr(pad.right - edge);
    line.children(|ui| {
        let sheet = ui.row().fill().items_center().px(edge);
        sheet
            .when_some(paper, |c, paper| c.bg(paper).rounded(8))
            .children(|ui| {
                if at_work && !retry_button(ui, s, look, t.id) {
                    let name = t.conductor.label();
                    let text = match t.phase {
                        Phase::Planning => format!("{name} is writing the score"),
                        Phase::Playing => "The ensemble is playing".into(),
                        Phase::Finale => format!("{name} is checking the result"),
                        Phase::Idle => format!("{name} is working"),
                    };
                    working(ui, look, &text)
                }
                if at_work && s.meters.thread == Some(t.id) && s.meters.quiet > 0 {
                    quiet_time(ui, look, s.meters.quiet)
                }
                if !s.review.open && t.run.is_some() && !busy {
                    caption(ui, look, "Run interrupted", 12., Face::Regular, FAINT);
                    ui.row().size(8, 1).children(|_| {});
                    let r = chip(ui, look, "Continue", |_| {});
                    on(s, r, || Msg::Guard(GuardMsg::Resume(t.id)))
                }
                ui.spacer();
                if s.review.open {
                    collect_comments(ui, s, t.id, look)
                }
                if !t.plan.is_empty() {
                    plan_button(ui, s, look, &t.plan)
                }
            })
    })
}
