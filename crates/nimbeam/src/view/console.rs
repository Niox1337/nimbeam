use super::{DETAIL, PARTS, Sheet, fold_id};
use crate::{
    select::{Drawn, Node, Pick},
    view::{
        code::{code_line, shell},
        inline::{Inline, Marks},
        markdown::{Block, Kind, Reply, Shown, media_row},
        terminal::colors::{TerminalPalette, readable},
        theme::caption,
        widgets::*,
    },
    *,
};
use cpui::{Color, Ui};
use nimbeam_core::{Tool, media, stored_media};
use nimbeam_locale::t;
use std::{collections::HashMap, ops::Range};

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Tests {
    passed: usize,
    failed: usize,
}

/// The counts in the result line of one test program.
fn result_counts(line: &str) -> Option<Tests> {
    let line = plain_console(line);
    let result = line.trim().strip_prefix("test result: ")?;
    let counts = result
        .strip_prefix("ok. ")
        .or_else(|| result.strip_prefix("FAILED. "))?;
    let mut fields = counts.split("; ");
    let passed = fields.next()?.strip_suffix(" passed")?.parse().ok()?;
    let failed = fields.next()?.strip_suffix(" failed")?.parse().ok()?;
    Some(Tests { passed, failed })
}

fn summary(output: &str) -> Option<Tests> {
    for raw in output.lines().rev().take(16) {
        let line = plain_console(raw);
        let line = line.trim().trim_matches('=').trim();
        let mut total = None;
        let fields = if line.starts_with("test result: ") {
            return output
                .lines()
                .filter(|line| line.contains("test result: "))
                .filter_map(result_counts)
                .reduce(|a, b| Tests {
                    passed: a.passed.saturating_add(b.passed),
                    failed: a.failed.saturating_add(b.failed),
                });
        } else if let Some(counts) = line.strip_prefix("Tests:") {
            counts.trim()
        } else if let Some(counts) = line.strip_prefix("Tests ") {
            let (counts, n) = counts.trim().rsplit_once(" (")?;
            total = Some(n.strip_suffix(')')?.parse::<usize>().ok()?);
            counts
        } else if let Some((counts, time)) = line.rsplit_once(" in ")
            && time
                .split_whitespace()
                .next()
                .and_then(|s| s.strip_suffix('s'))
                .is_some_and(|s| s.parse::<f32>().is_ok())
            && line.starts_with(|c: char| c.is_ascii_digit())
        {
            counts
        } else {
            continue;
        };
        let mut passed = None;
        let mut failed = None;
        let mut accounted = 0usize;
        for field in fields.split([',', '|']) {
            let (count, label) = field.trim().split_once(' ')?;
            let count = count.parse::<usize>().ok()?;
            match label {
                "passed" if passed.is_none() => passed = Some(count),
                "failed" if failed.is_none() => failed = Some(count),
                "total" if total.is_none() => {
                    total = Some(count);
                    continue;
                }
                "skipped" | "todo" => (),
                "deselected" | "xfailed" | "xpassed" | "warning" | "warnings" | "error"
                | "errors" => continue,
                _ => return None,
            }
            accounted = accounted.checked_add(count)?;
        }
        if total.is_some_and(|n| n != accounted) {
            return None;
        }
        if passed.is_some() || failed.is_some() {
            return Some(Tests {
                passed: passed.unwrap_or_default(),
                failed: failed.unwrap_or_default(),
            });
        }
    }
    None
}

impl Tests {
    pub fn draw(self, ui: &mut Ui<'_>, look: &Look, bar: bool) {
        let total = self.passed.saturating_add(self.failed);
        if bar && total > 0 {
            let w = look.spacing(72.);
            let split = w * self.passed as f32 / total as f32;
            ui.canvas(w, 3)
                .aria_label(t!(
                    "{passed} passed, {failed} failed",
                    passed = self.passed,
                    failed = self.failed
                ))
                .paint(|p| {
                    for (x, width, tone) in [(0., split, DONE), (split, w - split, FAULT)] {
                        if width > 0. {
                            p.rounded(
                                cpui::Rect::new(x, 0., width, 3.),
                                look.radius(1.5),
                                look.color(tone),
                            )
                        }
                    }
                });
        }
        for (value, label, icon, tone) in [
            (
                self.passed,
                t!("{n} passed", n = self.passed),
                "checkmark",
                DONE,
            ),
            (
                self.failed,
                t!("{count} failed", count = self.failed),
                "xmark",
                FAULT,
            ),
        ] {
            let tone = if value == 0 { FAINT } else { tone };
            ui.row().gap(3).items_center().children(|ui| {
                symbol(ui, look, icon, 10., tone);
                caption(ui, look, &value.to_string(), 12., Face::Mono, tone).aria_label(label);
            });
        }
    }
}

#[derive(Default)]
pub struct Step {
    stamp: Option<(u64, usize, usize)>,
    pub title: Option<Inline>,
    pub tests: Option<Tests>,
    pub edits: Option<(usize, usize)>,
    pub detail: Option<Box<Detail>>,
}
impl Step {
    pub fn read(&mut self, item: &nimbeam_core::Entry, call: Option<&Tool>) {
        let stamp = Some((
            item.rev,
            item.text.len(),
            call.map_or(0, |c| c.output.len() + c.command.len() + c.diffs.len()),
        ));
        if self.stamp == stamp {
            return;
        }
        *self = Self {
            stamp,
            ..Self::default()
        };
        self.title =
            super::super::steps::command_title(&item.text, call).map(|text| shell(&text, None));
        let Some(call) = call else { return };
        if call.done {
            self.tests = summary(&call.output);
        }
        if !call.diffs.is_empty() {
            let mut plus = 0;
            let mut minus = 0;
            for diff in &call.diffs {
                let (old, new, head, tail) = diff.lines();
                plus += new.len() - head - tail;
                minus += old.len() - head - tail;
            }
            self.edits = Some((plus, minus))
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Shade {
    #[default]
    Default,
    Index(u8),
    Rgb(u8, u8, u8),
}
impl Shade {
    fn resolve(self, palette: &TerminalPalette, default: Color) -> Color {
        let rgb = |r: u8, g: u8, b: u8| Color::hex((r as u32) << 16 | (g as u32) << 8 | b as u32);
        match self {
            Self::Default => default,
            Self::Index(n @ 0..=15) => palette.ansi[n as usize],
            Self::Index(n @ 16..=231) => {
                let n = n - 16;
                let v = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
                rgb(v(n / 36), v(n / 6 % 6), v(n % 6))
            }
            Self::Index(n) => {
                let n = 8 + 10 * (n - 232);
                rgb(n, n, n)
            }
            Self::Rgb(r, g, b) => rgb(r, g, b),
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Style {
    fg: Shade,
    bg: Shade,
    marks: Marks,
    dim: bool,
    underline: bool,
    reverse: bool,
}
impl Style {
    fn set(&mut self, params: &str) {
        let mut values = params.split([';', ':']).map(|s| {
            if s.is_empty() {
                Some(0)
            } else {
                s.parse::<u8>().ok()
            }
        });
        while let Some(Some(n)) = values.next() {
            match n {
                0 => *self = Self::default(),
                1 => self.marks.strong = true,
                2 => self.dim = true,
                3 | 23 => self.marks.italic = n == 3,
                4 | 21 | 24 => self.underline = n != 24,
                7 | 27 => self.reverse = n == 7,
                9 | 29 => self.marks.strike = n == 9,
                22 => {
                    self.marks.strong = false;
                    self.dim = false
                }
                30..=37 => self.fg = Shade::Index(n - 30),
                40..=47 => self.bg = Shade::Index(n - 40),
                90..=97 => self.fg = Shade::Index(n - 90 + 8),
                100..=107 => self.bg = Shade::Index(n - 100 + 8),
                39 => self.fg = Shade::Default,
                49 => self.bg = Shade::Default,
                38 | 48 => {
                    let mut next = || values.next().flatten();
                    let colour = match next() {
                        Some(5) => next().map(Shade::Index),
                        Some(2) => next()
                            .zip(next())
                            .zip(next())
                            .map(|((r, g), b)| Shade::Rgb(r, g, b)),
                        _ => None,
                    };
                    let Some(colour) = colour else { return };
                    if n == 38 {
                        self.fg = colour
                    } else {
                        self.bg = colour
                    }
                }
                _ => (),
            }
        }
    }
    fn colours(self, palette: &TerminalPalette, ground: Color) -> (Color, Color) {
        let mut fg = self.fg.resolve(palette, palette.fg);
        let mut bg = self.bg.resolve(palette, ground);
        if self.reverse {
            std::mem::swap(&mut fg, &mut bg)
        }
        if self.dim {
            fg = fg.mix(bg, 0.3)
        }
        if fg == bg {
            fg = if bg == palette.fg {
                palette.bg
            } else {
                palette.fg
            }
        }
        (readable(fg, bg), bg)
    }
}

fn diagnostic(line: &str) -> Inline {
    let mut out = Inline::default();
    let mut urls = web_addresses(line).into_iter().peekable();
    let mut i = 0;
    for word in line.split_inclusive(char::is_whitespace) {
        let end = i + word.len();
        let token = word
            .trim_matches(|c: char| c.is_whitespace() || "[]():,".contains(c))
            .trim_end_matches('.');
        let start = i + word.find(token).unwrap_or(0);
        let mut link = "";
        let mut span = start..start + token.len();
        let tone = if urls.peek().is_some_and(|url| url.start < end) {
            let url = urls.next().unwrap();
            span = url.start..url.end;
            link = &line[span.clone()];
            ACCENT
        } else if let Some((path, pos)) = token.split_once(':')
            && (path.contains('/') || path.contains('.'))
            && !path.starts_with("//")
            && !path.split('/').any(|part| part == "..")
            && let Some(n) = pos.split(':').next().filter(|n| n.parse::<usize>().is_ok())
        {
            span.end = start + path.len() + 1 + n.len();
            link = &line[span.clone()];
            ACCENT
        } else if ["error", "failed", "fail", "failure", "fatal", "panic"]
            .iter()
            .any(|s| token.eq_ignore_ascii_case(s))
            || token.starts_with("error[")
        {
            FAULT
        } else if token.eq_ignore_ascii_case("warning") || token.eq_ignore_ascii_case("warn") {
            WAIT
        } else if ["ok", "passed", "pass"]
            .iter()
            .any(|s| token.eq_ignore_ascii_case(s))
        {
            DONE
        } else {
            i = end;
            continue;
        };
        let from = out.text.len();
        out.push(&line[from..span.start], INK, "", Marks::default());
        out.push(&line[span], tone, link, Marks::default());
        i = end;
    }
    if out.runs.is_empty() {
        return Inline::plain(line);
    }
    out.push(&line[out.text.len()..], INK, "", Marks::default());
    out
}

fn styled_line(line: &str, parts: &[(usize, Style)]) -> Inline {
    let plain = diagnostic(line);
    let mut out = Inline::default();
    let mut i = 0;
    for (n, &(from, style)) in parts.iter().enumerate() {
        let end = parts.get(n + 1).map_or(line.len(), |p| p.0);
        if plain.runs.is_empty() {
            out.push(&line[from..end], INK, "", style.marks);
            continue;
        }
        while let Some(r) = plain.runs.get(i) {
            if r.range.start >= end {
                break;
            }
            out.push(
                &line[from.max(r.range.start)..end.min(r.range.end)],
                r.style,
                &r.link,
                style.marks,
            );
            if r.range.end > end {
                break;
            }
            i += 1;
        }
    }
    out
}

const FIRST: usize = 5;
const LAST: usize = 7;

pub struct Detail {
    pub text: Shown,
    pub full: bool,
    output: Range<usize>,
    hidden: usize,
    styles: HashMap<usize, Vec<(usize, Style)>>,
    patch: usize,
}

pub fn expand_id(thread: u64, e: usize) -> u64 {
    fold_id(thread, e | DETAIL as usize, false)
}

impl Detail {
    pub fn status_after(&self, count: usize) -> bool {
        self.output.start == count
    }
    pub fn new(id: u64, call: &Tool, full: bool) -> Self {
        let mut reply = Reply::new(id);
        let blocks = &mut reply.blocks;
        if !call.command.is_empty() {
            for line in plain_console(&call.command).split('\n') {
                blocks.push(Block::one(Kind::Code { first: 0 }, shell(line, None)))
            }
        }
        let first = blocks.len();
        let mut styles = HashMap::new();
        let mut hidden = 0;
        if !call.output.is_empty() {
            let redrawn = redrawn(&call.output);
            let mut changes = Vec::new();
            let mut style = Style::default();
            let clean;
            let text = if redrawn.contains(|c: char| c.is_control() && !matches!(c, '\t' | '\n')) {
                clean = clean_console(&redrawn, |at, params| {
                    style.set(params);
                    changes.push((at, style))
                });
                clean.as_str()
            } else {
                &redrawn
            };
            let count = text.lines().count();
            if !full && count > FIRST + LAST + 3 {
                hidden = count - FIRST - LAST
            }
            let mut offset = 0;
            let mut first_byte = 0;
            let mut current = Style::default();
            let mut changes = changes.into_iter().peekable();
            for (i, line) in text.lines().enumerate() {
                offset += line.len() + 1;
                if (FIRST..FIRST + hidden).contains(&i) {
                    first_byte = offset;
                    continue;
                }
                if full
                    && count > 512
                    && i + 1 < count
                    && !(i + 1).is_multiple_of(16)
                    && offset - first_byte < 4096
                {
                    continue;
                }
                let start = first_byte;
                first_byte = offset;
                let line = &text[start..offset - 1];
                while let Some((_, s)) = changes.next_if(|(at, _)| *at <= start) {
                    current = s
                }
                let body = if current == Style::default()
                    && changes.peek().is_none_or(|(at, _)| *at >= offset)
                {
                    diagnostic(line)
                } else {
                    let mut parts = vec![(0, current)];
                    while let Some((at, s)) = changes.next_if(|(at, _)| *at < offset) {
                        current = s;
                        parts.push((at - start, current))
                    }
                    let body = styled_line(line, &parts);
                    styles.insert(blocks.len(), parts);
                    body
                };
                blocks.push(Block::one(Kind::Code { first }, body))
            }
        }
        let output = first..blocks.len();
        for link in stored_media(&call.output) {
            if let Some(kind) = media(link) {
                blocks.push(media_row(kind, link, ""))
            }
        }
        let patch = blocks.len();
        for diff in &call.diffs {
            let path = Inline::plain(&diff.path);
            blocks.push(Block::one(Kind::Line(SOFT), path));
            let (old, new, head, tail) = diff.lines();
            let language = file_language(&diff.path);
            for (side, sign, lines) in [
                (REMOVED, "- ", &old[head..old.len() - tail]),
                (ADDED, "+ ", &new[head..new.len() - tail]),
            ] {
                let mut state = LexState::default();
                for line in lines {
                    let mut body = code_line(line, language, &mut state, false);
                    body.text.insert_str(0, sign);
                    for run in &mut body.runs {
                        run.range.start += 2;
                        run.range.end += 2;
                    }
                    body.runs.insert(
                        0,
                        crate::view::inline::Run {
                            range: 0..2,
                            style: if side == ADDED { DONE } else { FAULT },
                            marks: Marks::default(),
                            link: "".into(),
                        },
                    );
                    blocks.push(Block::one(Kind::Diff(side), body))
                }
            }
        }
        Self {
            text: Shown::new(reply),
            full,
            output,
            hidden,
            styles,
            patch,
        }
    }
}

fn patch_text(call: &Tool) -> String {
    use std::fmt::Write;
    let mut patch = String::new();
    for diff in &call.diffs {
        let (old, new, head, tail) = diff.lines();
        let old = &old[head..old.len() - tail];
        let new = &new[head..new.len() - tail];
        let _ = writeln!(patch, "--- a/{}\n+++ b/{}", diff.path, diff.path);
        let _ = writeln!(
            patch,
            "@@ -{},{} +{},{} @@",
            head + usize::from(!old.is_empty()),
            old.len(),
            head + usize::from(!new.is_empty()),
            new.len()
        );
        for (sign, lines) in [('-', old), ('+', new)] {
            for line in lines {
                let _ = writeln!(patch, "{sign}{line}");
            }
        }
    }
    patch
}

fn tools(
    ui: &mut Ui<'_>,
    sheet: &Sheet<'_, '_>,
    shown: bool,
    what: &str,
    [copy, save]: [&str; 2],
    source: impl FnOnce() -> String,
) {
    let buttons = [("doc.on.doc", copy), ("square.and.arrow.down", save)];
    if let Some(button) = corner(ui, sheet.look, shown, &buttons) {
        let text = source();
        if button == 0 {
            ui.copy_text(text)
        } else {
            sheet.s.send(Msg::Export(Export {
                name: format!("{what}.txt"),
                bytes: text.into_bytes(),
            }))
        }
    }
}

impl<'a> Sheet<'a, '_> {
    pub fn console(
        &self,
        ui: &mut Ui<'_>,
        pick: &mut Pick,
        at: usize,
        row: usize,
    ) -> Option<&'a str> {
        let reply = self.texts[at].reply();
        let e = (reply.id & (PARTS - 1)) as usize;
        let step = &self.steps[&e];
        let detail = step.detail.as_ref()?;
        let call = &self.log.details[&e];
        let look = self.look;
        let output = &detail.output;
        let status = output.start;
        let body = reply.blocks.get(row).and_then(|b| b.cells.first());
        let both = (reply.id, usize::MAX);
        if row == status && (status != 0 || !output.is_empty() || call.bad_code().is_some()) {
            let (_, r) = ui
                .row()
                .w_fill()
                .items_center()
                .gap(8)
                .h(34)
                .px(12)
                .bg(look.color(HOVER))
                .when(status == 0, |r| r.rounded_t(look.radius(8.)))
                .when(output.is_empty(), |r| r.rounded_b(look.radius(8.)))
                .children_with_response(|ui| {
                    let (label, tone) = if call.pending {
                        (t!("Pending").into(), WAIT)
                    } else if call.unreported {
                        (t!("Unreported").into(), FAINT)
                    } else if !call.done {
                        (t!("Running").into(), SOFT)
                    } else if let Some(code) = call.bad_code() {
                        (t!("Exit code {code}", code), FAULT)
                    } else if self.t.entries[e].failed {
                        (t!("Failed").into(), FAULT)
                    } else if status == 0 || call.code.is_none() {
                        (t!("Output").into(), SOFT)
                    } else {
                        (t!("Exit code 0").into(), SOFT)
                    };
                    caption(ui, look, &label, 12., Face::Medium, tone);
                    if let Some(tests) = step.tests {
                        tests.draw(ui, look, true)
                    }
                    if !output.is_empty() && status > 0 {
                        tools(
                            ui,
                            self,
                            pick.over(both),
                            "command and output",
                            [t!("Copy command and output"), t!("Save command and output")],
                            || {
                                format!(
                                    "{}\n{}",
                                    plain_console(&call.command),
                                    plain_console(&call.output)
                                )
                            },
                        );
                    } else if output.is_empty() && call.done && status > 0 {
                        caption(ui, look, t!("No output"), 12., Face::Regular, FAINT);
                    }
                });
            if r.hovered() {
                pick.next_code = Some(both)
            }
        }
        let body = body?;
        let node = Node {
            id: reply.id,
            entry: at,
            row,
            cell: 0,
            source: row,
        };
        if matches!(reply.blocks[row].kind, Kind::Media(..)) {
            return self.media(ui, pick, at, row);
        }
        if row >= output.end {
            let spot = (reply.id, detail.patch);
            if row == detail.patch {
                let (_, r) = ui
                    .row()
                    .w_fill()
                    .h(34)
                    .pl(look.spacing(22.))
                    .pr(40)
                    .items_center()
                    .children_with_response(|ui| {
                        super::super::steps::marked_title(ui, look, pick, node, body, SOFT);
                        if corner(
                            ui,
                            look,
                            pick.over(spot),
                            &[("doc.on.doc", t!("Copy patch"))],
                        )
                        .is_some()
                        {
                            ui.copy_text(patch_text(call))
                        }
                    });
                if r.hovered() {
                    pick.next_code = Some(spot)
                }
                return None;
            }
            let (link, r) = ui.column().w_fill().children_with_response(|ui| {
                crate::view::reply::render_row(ui, look, pick, at, reply, row, None)
            });
            if row > detail.patch && r.hovered() {
                pick.next_code = Some(spot)
            }
            return link;
        }
        if detail.hidden > 0 && row == status + FIRST {
            let label = t!("Show {n} more lines", n = detail.hidden);
            let r = ui.row().w_fill().bg(look.color(MIST)).children(|ui| {
                let line = menu_item(ui, look, false, 12.).w_fill().h(28).gap(6);
                line.children(|ui| {
                    symbol(ui, look, "chevron.down", 10., SOFT);
                    caption(ui, look, &label, 12., Face::Medium, SOFT);
                    action(ui, &label, false, 28.)
                })
            });
            on(self.s, r, || {
                Msg::Activity(ActivityMsg::Fold(expand_id(self.t.id, e)))
            })
        }
        let command = row < status;
        let top = if command { 0 } else { status };
        let spot = (reply.id, top);
        let (link, r) = ui
            .column()
            .w_fill()
            .pl(12)
            .pr(if row == top { 64. } else { 12. })
            .bg(look.color(MIST))
            .when(row == 0 && command, |r| r.rounded_t(look.radius(8.)))
            .when(row == top, |r| r.pt(8))
            .when(row + 1 == status, |r| r.pb(8))
            .when(row + 1 == output.end && !command, |r| {
                r.pb(8).rounded_b(look.radius(8.))
            })
            .children_with_response(|ui| {
                let link = console_line(ui, look, pick, node, body, detail.styles.get(&row));
                if row == top {
                    if command {
                        tools(
                            ui,
                            self,
                            pick.over(spot),
                            "command",
                            [t!("Copy command"), t!("Save command")],
                            || plain_console(&call.command).into_owned(),
                        )
                    } else {
                        tools(
                            ui,
                            self,
                            pick.over(spot),
                            "output",
                            [t!("Copy output"), t!("Save output")],
                            || plain_console(&call.output).into_owned(),
                        )
                    }
                }
                link
            });
        if r.hovered() {
            pick.next_code = Some(spot)
        }
        link
    }
}

fn console_line<'a>(
    ui: &mut Ui<'_>,
    look: &Look,
    pick: &mut Pick,
    node: Node,
    body: &'a Inline,
    styles: Option<&Vec<(usize, Style)>>,
) -> Option<&'a str> {
    let font = look.font(13., Face::Mono, false);
    let fonts = ui.font_system().clone();
    let height = look.line_height(&fonts, font);
    let lines = body.layout(&fonts, font, ui.available_width(), look.revision);
    let mut opened = None;
    let palette = styles.map(|_| TerminalPalette::from_look(look));
    for range in lines.iter().cloned() {
        let t = Drawn {
            node,
            text: &body.text,
            font,
            range,
            runs: body.styled(),
        };
        let (link, r) = ui
            .row()
            .h(height)
            .w_fill()
            .font(font.kind)
            .children_with_response(|ui| {
                // The line is already cut to its room, so a wider drawing must not wrap it again.
                let width = ui.available_width() + height;
                let place = ui.row().absolute().left(0).top(0).w(width).h(height);
                let link = place.children(|ui| {
                    ui.rich_text(|rich| {
                        if body.runs.is_empty() {
                            rich.text(&body.text[t.range.clone()]);
                            return;
                        }
                        let start = body.runs.partition_point(|r| r.range.end <= t.range.start);
                        let parts = styles.map_or(&[][..], Vec::as_slice);
                        let mut index = parts
                            .partition_point(|p| p.0 <= t.range.start)
                            .saturating_sub(1);
                        for r in &body.runs[start..] {
                            if r.range.start >= t.range.end {
                                break;
                            }
                            let mut from = r.range.start.max(t.range.start);
                            let end = r.range.end.min(t.range.end);
                            while from < end {
                                while parts.get(index + 1).is_some_and(|p| p.0 <= from) {
                                    index += 1
                                }
                                let to = parts.get(index + 1).map_or(end, |p| end.min(p.0));
                                let piece = &body.text[from..to];
                                from = to;
                                let mut run = if r.link.is_empty() {
                                    rich.text(piece)
                                } else {
                                    rich.link(piece, &*r.link).underline()
                                };
                                let style = parts.get(index).map_or(Style::default(), |p| p.1);
                                if let Some(palette) = &palette
                                    && style != Style::default()
                                {
                                    let (fg, bg) = style.colours(palette, look.color(MIST));
                                    run = run.text_color(fg).bg(bg);
                                    if style.marks.strong {
                                        run = run.font_bold()
                                    }
                                    if style.marks.italic {
                                        run = run.italic()
                                    }
                                    if style.underline {
                                        run = run.underline()
                                    }
                                    if style.marks.strike {
                                        run.line_through();
                                    }
                                } else {
                                    run.text_color(look.foreground(r.style));
                                }
                            }
                        }
                    })
                    .w_fill()
                    .text_size(font.size)
                    .line_height(height)
                    .text_color(look.color(INK))
                    .clicked_key()
                });
                pick.marks(ui, look, &t, height);
                link
            });
        pick.observe(&fonts, &t, r.rect());
        if !pick.held || !pick.moved {
            opened = link.or(opened)
        }
    }
    opened
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escapes_never_reach_copied_output() {
        for (raw, visible) in [
            ("\x1b[31;1mfail\x1b[0m\x1b[2K\nok", "fail\nok"),
            ("\x1b]8;;https://example.org\x07link\x1b]8;;\x1b\\", "link"),
            ("\x1b[38;2;255", ""),
            ("hello\x1b[12\n世界\x1b[0m\x1b", "hello\n世界"),
            ("safe\x1b]unfinished\nnext", "safe\nnext"),
            ("a\x1b[31mé\x1b[0m\rfinal\r\n", "final\n"),
            ("hello\x1b[3λ", "helloλ"),
        ] {
            assert_eq!(plain_console(raw), visible)
        }
    }
    #[test]
    fn an_address_ends_at_any_space_or_wide_comma() {
        for line in [
            "See https://example.com/a\u{a0}ok",
            "https://docs.rs/foo\u{3000}src/main.rs:12",
            "https://a.com/x，然后",
        ] {
            let shown = diagnostic(line);
            assert_eq!(shown.text, line);
            assert!(
                shown
                    .runs
                    .iter()
                    .all(|r| !r.link.contains(|c: char| c.is_whitespace() || c == '，'))
            )
        }
    }
    #[test]
    fn counts_require_a_summary_at_the_end() {
        for text in [
            "test result: FAILED. 7 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s",
            "test result: FAILED. 7 passed; 2 failed; 0 ignored\n\ntest result: ok. 0 passed; 0 failed; 0 ignored",
            "==== 2 failed, 7 passed in 0.12s ====",
            "Tests:       2 failed, 7 passed, 9 total",
            " Tests  \x1b[31m2 failed\x1b[0m | 7 passed (9)",
        ] {
            assert_eq!(
                summary(text),
                Some(Tests {
                    passed: 7,
                    failed: 2
                })
            )
        }
        for text in [
            "test widget ... ok\nPASS\nok\tparser\t0.4s",
            "2 failed, 7 passed",
            "Tests: bad",
            "Tests: 2 passed, 5 total",
            "Tests 2 failed (3)",
            "log says 2 passed in 0.1s",
            &format!("Tests: 2 passed, 2 total\n{}", "log\n".repeat(20)),
        ] {
            assert_eq!(summary(text), None)
        }
    }
}
