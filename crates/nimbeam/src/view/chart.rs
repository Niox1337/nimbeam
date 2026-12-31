use super::{
    inline::Inline,
    markdown::{Block, Kind},
    palettes::*,
    theme::{Face, Look},
};
use cpui::{Date, Font, Key, Painter, Rect, Sizing, Ui};
use nimbeam_locale::t;
use std::cell::{Cell, RefCell};

fn sign(s: &str) -> (&str, f64) {
    if let Some(rest) = s.strip_prefix(['-', '−']) {
        (rest, -1.)
    } else {
        (s.strip_prefix('+').unwrap_or(s), 1.)
    }
}

/// Reads a decimal with optional groups of three, a scale and one unit.
pub(super) fn number(text: &str) -> Option<(f64, &str)> {
    let text = text.trim();
    let (mut s, mut factor) = sign(text);
    let currency = s.starts_with(['$', '£', '€', '¥', '₹']);
    let mut unit = "";
    if currency {
        (unit, s) = s.split_at(s.chars().next()?.len_utf8());
        s = s.trim_start();
        if text.starts_with(unit) {
            (s, factor) = sign(s);
        }
    }
    let end = s
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ','))
        .unwrap_or(s.len());
    let (digits, tail) = s.split_at(end);
    let mut tail = tail.trim_start();
    if let Some(rest) = tail.strip_prefix(['k', 'K'])
        && !matches!(tail, "KB" | "KiB" | "kB")
    {
        factor *= 1000.;
        tail = rest.trim_start();
    }
    if !tail.is_empty() {
        if currency
            || !matches!(
                tail,
                "%" | "ms"
                    | "s"
                    | "ns"
                    | "µs"
                    | "us"
                    | "min"
                    | "h"
                    | "B"
                    | "KB"
                    | "kB"
                    | "MB"
                    | "GB"
                    | "TB"
                    | "KiB"
                    | "MiB"
                    | "GiB"
                    | "Hz"
                    | "rpm"
                    | "USD"
                    | "EUR"
                    | "GBP"
                    | "CNY"
            )
        {
            return None;
        }
        unit = tail;
    }
    let value: f64 = if digits.contains(',') {
        let (integer, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        let mut groups = integer.split(',');
        if !(1..=3).contains(&groups.next()?.len())
            || groups.any(|g| g.len() != 3)
            || fraction.contains(',')
        {
            return None;
        }
        digits.replace(',', "").parse().ok()?
    } else {
        digits.parse().ok()?
    };
    let value = value * factor;
    value.is_finite().then_some((value, unit))
}

fn date(s: &str) -> Option<f64> {
    let mut parts = s.trim().split(['-', '/']);
    let year = parts.next()?;
    let month = parts.next()?;
    let day = parts.next().unwrap_or("1");
    if year.len() != 4 || parts.next().is_some() {
        return None;
    }
    let d = Date::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)?;
    Some(Date::new(1, 1, 1)?.days_until(d) as f64)
}

pub(super) struct Chart {
    label: usize,
    x: Vec<f32>,
    series: Vec<Series>,
    cursor: Cell<usize>,
}

struct Series {
    column: usize,
    values: Vec<f64>,
    unit: Box<str>,
    low: f64,
    high: f64,
    path: RefCell<Option<LinePath>>,
}

struct LinePath {
    bounds: Rect,
    path: cpui::Path,
}

impl Chart {
    pub fn read(rows: &[Block], numeric: &[bool]) -> Option<Self> {
        if !(2..=5).contains(&numeric.len()) || rows.len() < 3 {
            return None;
        }
        let label = numeric.iter().position(|&n| !n).unwrap_or(0);
        let data = &rows[1..];
        let names = || data.iter().map(|row| row.cells[label].text.trim());
        if names().any(str::is_empty) {
            return None;
        }
        if numeric[label] {
            let unit = number(names().next()?)?.1;
            if names().any(|s| number(s).is_none_or(|pair| pair.1 != unit)) {
                return None;
            }
        }
        let mut x = Vec::new();
        if data.len() >= 5 {
            let dates = names().map(date).collect::<Option<Vec<_>>>();
            let ordered = dates.or_else(|| names().map(|s| number(s).map(|pair| pair.0)).collect());
            if let Some(values) = ordered {
                let delta = values[values.len() - 1] - values[0];
                if delta.is_finite()
                    && values
                        .windows(2)
                        .all(|pair| (pair[1] - pair[0]) * delta > 0.)
                {
                    x = values
                        .iter()
                        .map(|v| ((v - values[0]) / delta) as f32)
                        .collect();
                }
            }
        }
        if numeric[label] && x.is_empty() && data.len() >= 5 {
            return None;
        }
        let mut series = Vec::new();
        for column in 0..numeric.len() {
            if column == label {
                continue;
            }
            let unit = number(&data[0].cells[column].text)?.1;
            let values = data
                .iter()
                .map(|row| {
                    let (n, u) = number(&row.cells[column].text)?;
                    (unit == u).then_some(n)
                })
                .collect::<Option<Vec<_>>>()?;
            let low = values.iter().copied().fold(0., f64::min);
            let high = values.iter().copied().fold(0., f64::max);
            series.push(Series {
                column,
                unit: unit.into(),
                path: RefCell::default(),
                values,
                low,
                high,
            });
        }
        for i in 0..series.len() {
            let (mut low, mut high) = (series[i].low, series[i].high);
            for other in &series {
                if other.unit == series[i].unit {
                    low = low.min(other.low);
                    high = high.max(other.high);
                }
            }
            if !(high - low).is_finite() {
                return None;
            }
            series[i].low = low;
            series[i].high = high;
        }
        Some(Self {
            label,
            x,
            series,
            cursor: Cell::new(0),
        })
    }
}

pub(super) struct XYChart {
    rows: Vec<Block>,
    horizontal: String,
    bars: Chart,
    lines: Chart,
}

impl XYChart {
    pub fn read(text: &str) -> Option<Self> {
        fn label(s: &str) -> Option<&str> {
            let s = s.trim();
            let s = if let Some(s) = s.strip_prefix('"') {
                s.strip_suffix('"')?
            } else {
                s
            };
            (!s.trim().is_empty() && !s.contains(['"', '[', ']'])).then_some(s)
        }
        fn values(s: &str) -> Option<impl Iterator<Item = &str>> {
            Some(
                s.trim()
                    .strip_prefix('[')?
                    .strip_suffix(']')?
                    .split(',')
                    .map(str::trim),
            )
        }
        let mut input = text.lines().map(str::trim).filter(|line| !line.is_empty());
        if !matches!(input.next()?, "xychart-beta" | "xychart") {
            return None;
        }
        let mut title = None;
        let mut categories = None;
        let mut horizontal = "";
        let mut axis = None;
        let mut series = Vec::new();
        for line in input {
            let (kind, rest) = line.split_once(char::is_whitespace)?;
            let rest = rest.trim();
            match kind {
                "title" if title.is_none() => title = Some(label(rest)?),
                "x-axis" if categories.is_none() => {
                    let list = rest.find('[')?;
                    if list > 0 {
                        horizontal = label(&rest[..list])?
                    }
                    categories = Some(values(&rest[list..])?)
                }
                "y-axis" if axis.is_none() => axis = Some(rest),
                "bar" | "line" => series.push((kind, values(rest)?)),
                _ => return None,
            }
        }
        let title = title?;
        let mut unit = "";
        let mut bounds = None;
        if let Some(axis) = axis {
            let mut range = axis;
            if let Some(named) = axis.strip_prefix('"') {
                let (name, rest) = named.split_once('"')?;
                unit = label(name)?;
                range = rest.trim();
            }
            if !range.is_empty() {
                let (low, high) = range.split_once("-->")?;
                let low = low.trim().parse::<f64>().ok()?;
                let high = high.trim().parse::<f64>().ok()?;
                if high <= low || !(high - low).is_finite() {
                    return None;
                }
                bounds = Some((low, high));
            }
        }
        let row = |s: &str| Block::one(Kind::Paragraph, Inline::plain(s));
        let mut rows = vec![row(title)];
        for name in categories? {
            rows.push(row(label(name)?))
        }
        let mut lines = Vec::new();
        let bars = series.iter().filter(|(kind, _)| *kind == "bar").count();
        let trends = series.len() - bars;
        for (kind, mut data) in series {
            lines.push(kind == "line");
            let label = if (if kind == "bar" { bars } else { trends }) > 1 {
                format!("{unit} {}", lines.len())
            } else {
                unit.into()
            };
            rows[0].cells.push(Inline::new(label, vec![]));
            for row in &mut rows[1..] {
                let value = data.next()?;
                if !value.parse::<f64>().ok()?.is_finite() {
                    return None;
                }
                row.cells.push(Inline::plain(value));
            }
            if data.next().is_some() {
                return None;
            }
        }
        let mut numeric = vec![true; lines.len() + 1];
        numeric[0] = false;
        let mut chart = Chart::read(&rows, &numeric)?;
        chart.x = (0..rows.len() - 1)
            .map(|i| i as f32 / (rows.len() - 2) as f32)
            .collect();
        if let Some((low, high)) = bounds {
            for s in &mut chart.series {
                if s.values.iter().any(|v| !(low..=high).contains(v)) {
                    return None;
                }
                s.low = low;
                s.high = high;
            }
        }
        let (line, bar) = chart.series.into_iter().partition(|s| lines[s.column - 1]);
        chart.series = line;
        let bars = Chart {
            label: 0,
            x: vec![],
            series: bar,
            cursor: Cell::default(),
        };
        Some(Self {
            rows,
            horizontal: horizontal.into(),
            bars,
            lines: chart,
        })
    }
    pub fn draw(&self, ui: &mut Ui<'_>, look: &Look) {
        let rows = &self.rows;
        let font = look.font(12., Face::Medium, false);
        ui.row()
            .w_fill()
            .h(34)
            .pr(64)
            .items_center()
            .children(|ui| {
                super::theme::caption(ui, look, &rows[0].cells[0].text, 13., Face::Semibold, INK);
                if self.bars.series.len() == 1
                    && self.lines.series.is_empty()
                    && !rows[0].cells[1].text.is_empty()
                {
                    ui.spacer();
                    super::theme::caption(
                        ui,
                        look,
                        &rows[0].cells[1].text,
                        12.,
                        Face::Regular,
                        SOFT,
                    );
                }
            });
        if !self.bars.series.is_empty() {
            for (i, row) in rows[1..].iter().enumerate() {
                self.bars.bars(ui, look, &rows[0], row, i, font)
            }
        }
        if !self.lines.series.is_empty() {
            let height = look.line_height(ui.font_system(), font);
            self.lines.trends(ui, look, rows, font, height)
        }
        if !self.horizontal.is_empty() {
            ui.row().w_fill().justify_center().children(|ui| {
                super::theme::caption(ui, look, &self.horizontal, 12., Face::Regular, SOFT);
            })
        }
    }
}

fn colour(look: &Look, index: usize) -> cpui::Color {
    let mut c = look.color([ACCENT, NUMBER, CALL, LITERAL][index]);
    if index == 0 {
        return c;
    }
    let grey = (c.r + c.g + c.b) / 3.;
    let saturation = if look.dark { 2.2 } else { 1.5 };
    let channel = |v: f32| (grey + (v - grey) * saturation).clamp(0., 1.);
    (c.r, c.g, c.b) = (channel(c.r), channel(c.g), channel(c.b));
    let mix = if look.dark {
        [0.27, 0.27, 0.32, 0.27]
    } else {
        [0., 0., 0., 0.05]
    };
    c.mix(look.color(PAPER), mix[index])
}

fn fit<'a>(p: &Painter<'_>, font: Font, text: &'a str, width: f32) -> std::borrow::Cow<'a, str> {
    if p.measure(font, text) <= width {
        return text.into();
    }
    let mut end = 0;
    let remaining = width - p.measure(font, "…");
    for (i, c) in text.char_indices() {
        let next = i + c.len_utf8();
        if p.measure(font, &text[..next]) > remaining {
            break;
        }
        end = next;
    }
    format!("{}…", &text[..end]).into()
}

fn axis_number(value: f64) -> String {
    if value.abs() >= 1_000_000. {
        format!("{:.1}M", value / 1_000_000.)
    } else if value.abs() >= 10_000. {
        format!("{:.1}k", value / 1000.)
    } else if value != 0. && value.abs() < 0.01 {
        format!("{value:.1e}")
    } else {
        format!("{value:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

impl Series {
    fn position(&self, value: f64) -> f32 {
        if self.high == self.low {
            return 0.;
        }
        ((value - self.low) / (self.high - self.low)).clamp(0., 1.) as f32
    }
}

impl Chart {
    pub fn lines(&self) -> bool {
        !self.x.is_empty()
    }

    fn separate(&self) -> bool {
        self.series.iter().any(|s| s.unit != self.series[0].unit)
    }

    pub fn draw(&self, ui: &mut Ui<'_>, look: &Look, rows: &[Block], row: usize) {
        let title = &rows[0].cells[self.label].text;
        let font = look.font(12., Face::Medium, false);
        let line = look.line_height(ui.font_system(), font);
        if row == 0 {
            ui.row()
                .w_fill()
                .pr(90)
                .h(34)
                .items_center()
                .children(|ui| {
                    let name = if self.series.len() == 1 {
                        t!(
                            "{name} by {title}",
                            name = rows[0].cells[self.series[0].column].text,
                            title
                        )
                    } else {
                        title.clone()
                    };
                    super::theme::caption(ui, look, &name, 13., Face::Semibold, INK);
                });
            if !self.lines() && self.separate() {
                let start = (ui.available_width() * 0.23).min(140.).floor();
                ui.row().w_fill().pl(start).items_center().children(|ui| {
                    for s in &self.series {
                        ui.column().w_fill().min_w(0).children(|ui| {
                            super::theme::caption(
                                ui,
                                look,
                                &rows[0].cells[s.column].text,
                                12.,
                                Face::Medium,
                                SOFT,
                            );
                        });
                    }
                })
            }
        }
        if self.lines() {
            self.trends(ui, look, rows, font, line);
        } else if row > 0 {
            self.bars(ui, look, &rows[0], &rows[row], row - 1, font);
        }
    }

    fn bars(
        &self,
        ui: &mut Ui<'_>,
        look: &Look,
        header: &Block,
        row: &Block,
        i: usize,
        font: Font,
    ) {
        let category = &row.cells[self.label].text;
        let pitch = look
            .spacing(25.)
            .max(look.line_height(ui.font_system(), font) + 6.);
        let panels = self.separate();
        let height = if panels {
            pitch + look.line_height(ui.font_system(), font)
        } else {
            pitch * self.series.len() as f32
        };
        let many = self.series.len() > 1;
        let mut name = category.clone();
        for s in &self.series {
            name.push_str(&format!(
                ", {} {}",
                header.cells[s.column].text, row.cells[s.column].text
            ))
        }
        let value_font = look.font(12., Face::Mono, false);
        let r = ui
            .canvas(Sizing::FILL, height)
            .focusable()
            .aria_label(&name)
            .paint(|p| {
                let w = p.size().0;
                if w < 100. {
                    return;
                }
                let hot = p.response().hovered() || p.response().focused();
                if hot {
                    p.rounded(
                        Rect::new(0., 0., w, height),
                        look.radius(4.),
                        look.color(MIST),
                    )
                }
                let left = (w * 0.23).min(140.).floor();
                let centre = |y: f32| (y - font.size * 0.6).round();
                p.text(
                    font,
                    (4., centre(height / 2.)),
                    fit(p, font, category, left - 12.),
                    look.color(INK),
                );
                let panel = (w - left) / self.series.len() as f32;
                let start = left
                    + if many {
                        (w * 0.2).min(120.).floor()
                    } else {
                        0.
                    };
                let margin = (w * 0.18).min(96.).floor();
                for (j, s) in self.series.iter().enumerate() {
                    let y = if panels {
                        height - 10.
                    } else {
                        (pitch * (j as f32 + 0.5)).round()
                    };
                    if many && !panels {
                        p.text(
                            font,
                            (left, centre(y)),
                            fit(p, font, &header.cells[s.column].text, start - left - 8.),
                            look.color(SOFT),
                        );
                    }
                    let (low, high) = if panels {
                        let x = (left + panel * j as f32).round();
                        (x, x + panel - look.spacing(12.))
                    } else {
                        (start + if s.low < 0. { margin } else { 0. }, w - margin)
                    };
                    let x = |v| (low + (high - low) * s.position(v)).round();
                    let (zero, end) = (x(0.), x(s.values[i]));
                    let bar = (end - zero).abs();
                    let radius = look.radius(4.).min(bar);
                    let negative = s.values[i] < 0.;
                    let corners = if negative {
                        [radius, 0., 0., radius]
                    } else {
                        [0., radius, radius, 0.]
                    };
                    let axis = if panels { 18. } else { pitch };
                    p.rect(Rect::new(zero, y - axis / 2., 1., axis), look.color(LINE));
                    if bar > 0. {
                        let half = if hot { 7. } else { 6. };
                        p.rounded(
                            Rect::new(zero.min(end), y - half, bar, half * 2.),
                            corners,
                            colour(look, if panels { 0 } else { j }),
                        );
                    }
                    let value = &row.cells[s.column].text;
                    let width = p.measure(value_font, value);
                    let at = if negative { end - width - 7. } else { end + 7. };
                    if panels {
                        if width <= high - low {
                            p.text(value_font, (low, 4.), value, look.color(INK));
                        }
                    } else if at >= start && at + width <= w {
                        p.text(
                            value_font,
                            (at, (y - value_font.size * 0.6).round()),
                            value,
                            look.color(INK),
                        );
                    }
                }
            });
        if r.hovered() || r.focused() {
            super::widgets::hint_label(ui, look, &r, &name, "");
        }
    }

    fn trends(&self, ui: &mut Ui<'_>, look: &Look, rows: &[Block], font: Font, line: f32) {
        let last = self.x.len() - 1;
        let label = |i: usize| &rows[i + 1].cells[self.label].text;
        let pitch = look.spacing(68.) + line * 3.;
        let height = pitch * self.series.len() as f32;
        let pointer = ui.pointer();
        let selected = self.cursor.get().min(last);
        let mut name = t!(
            "Line chart by {title}",
            title = rows[0].cells[self.label].text
        );
        let mut value = label(selected).clone();
        for s in &self.series {
            name.push_str(&format!(", {}", rows[0].cells[s.column].text));
            value.push_str(&format!(", {}", rows[selected + 1].cells[s.column].text))
        }
        let mut next = selected;
        let r = ui
            .canvas(Sizing::FILL, height)
            .keys(&[Key::Left, Key::Right])
            .track_pointer()
            .aria_label(name)
            .aria_value(value)
            .paint(|p| {
                let w = p.size().0;
                if w < 120. {
                    return;
                }
                let (left, right) = (look.spacing(56.).min(w * 0.22), w - look.spacing(10.));
                let x = |i: usize| left + self.x[i] * (right - left);
                let active = p.response().hovered() || p.response().focused();
                if p.response().hovered()
                    && p.response().focus_ring() == 0.
                    && let Some((px, _)) = pointer
                {
                    let at = px - p.response().rect().x;
                    let i = self
                        .x
                        .partition_point(|v| left + v * (right - left) < at)
                        .min(last);
                    next = if i > 0 && at < (x(i - 1) + x(i)) / 2. {
                        i - 1
                    } else {
                        i
                    };
                }
                let point = if active { next } else { last };
                for (j, s) in self.series.iter().enumerate() {
                    let top = j as f32 * pitch;
                    let bottom = top + pitch - line - 10.;
                    let y = |i| bottom - s.position(s.values[i]) * (bottom - top - line - 12.);
                    let c = colour(look, 0);
                    let title = &rows[0].cells[s.column].text;
                    let detail = format!(
                        "{}    {}",
                        label(point),
                        rows[point + 1].cells[s.column].text
                    );
                    let detail = fit(p, font, &detail, w * 0.58);
                    let dx = right - p.measure(font, &detail);
                    p.text(
                        font,
                        (left, top),
                        fit(p, font, title, dx - left - 12.),
                        look.color(INK),
                    );
                    p.text(font, (dx, top), detail, look.color(INK));
                    let span = bottom - top - line - 12.;
                    let zero = bottom - s.position(0.) * span;
                    let limits = [(s.high, bottom - span), (s.low, bottom)]
                        .into_iter()
                        .filter(|(value, pos)| *value != 0. && (pos - zero).abs() >= line);
                    for (value, pos) in
                        std::iter::once((0f64.clamp(s.low, s.high), zero)).chain(limits)
                    {
                        let tick = axis_number(value);
                        let tw = p.measure(font, &tick);
                        if tw + 8. <= left {
                            p.text(
                                font,
                                (left - tw - 8., pos - line * 0.5),
                                tick,
                                look.color(SOFT),
                            );
                        }
                        p.line((left, pos), (right, pos), 1., look.color(LINE));
                    }
                    if active {
                        p.line(
                            (x(point), top + line + 4.),
                            (x(point), bottom),
                            1.,
                            look.color(OFF),
                        )
                    }
                    let bounds = Rect::new(left, bottom - span, right - left, span);
                    let mut cache = s.path.borrow_mut();
                    if cache.as_ref().is_none_or(|line| line.bounds != bounds) {
                        let mut path = cpui::Path::new();
                        path.move_to(left, y(0));
                        for i in 1..=last {
                            path.line_to(x(i), y(i));
                        }
                        *cache = Some(LinePath { bounds, path });
                    }
                    if let Some(line) = cache.as_ref() {
                        p.stroke_path(
                            &line.path,
                            cpui::StrokeStyle::new(2.).cap(cpui::LineCap::Round),
                            c,
                        );
                    }
                    let mut dot = |i: usize| {
                        let radius = if i == point && active { 5. } else { 4. };
                        p.circle((x(i), y(i)), radius + 1., 2., look.color(PAPER));
                        p.circle((x(i), y(i)), radius / 2., radius, c)
                    };
                    if last < 12 {
                        for i in 0..=last {
                            if i != point
                                && (i == 0 || x(i) - x(i - 1) > 16.)
                                && (i == last || x(i + 1) - x(i) > 16.)
                            {
                                dot(i)
                            }
                        }
                    }
                    dot(point);
                    for i in [0, last] {
                        let date = fit(p, font, label(i), w * 0.43);
                        let a = if i == 0 {
                            left
                        } else {
                            right - p.measure(font, &date)
                        };
                        p.text(font, (a, bottom + 6.), date, look.color(SOFT))
                    }
                }
            });
        if ui.key_pressed_on(&r, Key::Left) {
            next = selected.saturating_sub(1)
        }
        if ui.key_pressed_on(&r, Key::Right) {
            next = (selected + 1).min(last)
        }
        if self.cursor.replace(next) != next {
            ui.request_repaint()
        }
    }
}

#[cfg(test)]
#[test]
fn chart_values_keep_their_unit_and_scale() {
    for (s, expected) in [
        ("12 ms", (12., "ms")),
        ("-1,520.5 MB", (-1520.5, "MB")),
        ("0.2%", (0.2, "%")),
        ("£2.4k", (2400., "£")),
        ("+3k", (3000., "")),
        ("$-1,000", (-1000., "$")),
        ("8 KB", (8., "KB")),
    ] {
        assert_eq!(number(s), Some(expected), "{s}");
    }
    for bad in [
        "1,5", "1.4.3", "2,300,", "1 ms MB", "=1+2", "-1+2", "100k%k", "NaN", "",
    ] {
        assert_eq!(number(bad), None, "{bad}");
    }
}
