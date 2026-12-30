use super::{blocks::code_line, parts::*};
use crate::session::{Panel, Session};
use cpui::{IconName, Ui};
use nimbeam_link::{File, Found, Place};
use nimbeam_locale::t;
use nimbeam_style::palettes::*;

pub fn count(n: usize) -> String {
    if n == 1 {
        t!("Commit 1 file").into()
    } else {
        t!("Commit {n} files", n)
    }
}

pub enum FileRow {
    Expanded(bool),
    Included(bool),
}

pub fn file_row(ui: &mut Ui<'_>, l: &Look, file: &File, row: FileRow) -> bool {
    let (edge, icon, state) = match row {
        FileRow::Expanded(true) => (EDGE, Some(IconName::ChevronDown), t!("Expanded")),
        FileRow::Expanded(false) => (EDGE, Some(IconName::ChevronRight), t!("Collapsed")),
        FileRow::Included(true) => (0., Some(IconName::Check), t!("Selected")),
        FileRow::Included(false) => (0., None, t!("Not selected")),
    };
    let scale = ui.theme().text_scale;
    let added = format!("+{}", file.added);
    let removed = format!("−{}", file.removed);
    let counts = [(&added, file.added, DONE), (&removed, file.removed, FAULT)];
    let font = cpui::Font::mono(SUB * scale);
    let width = counts
        .iter()
        .filter(|(_, n, _)| *n > 0)
        .map(|(text, _, _)| ui.font_system().measure(font, text).ceil() + GAP)
        .sum::<f32>();
    let stacked = width + edge * 2. + ROUND + GAP + TOUCH > ui.available_width();
    ui.column()
        .w_fill()
        .min_h(ROW)
        .py(SMALL)
        .pl(edge + ROUND + GAP)
        .pr(edge + if stacked { 0. } else { width })
        .justify_center()
        .children(|ui| {
            if let Some(icon) = icon {
                let mark = ui.row().absolute().left(edge).top(0).bottom(0).w(ROUND);
                mark.center().children(|ui| {
                    let (size, tone) = if icon == IconName::Check {
                        (ICON, ACCENT)
                    } else {
                        (ROUND, INK)
                    };
                    ui.icon(icon).size(size).text_color(l.color(tone));
                });
            }
            let font = cpui::Font::mono(CODE * scale).weight(cpui::FontWeight::MEDIUM);
            let mut name = file.path.as_str();
            if ui.font_system().measure(font, name) > ui.available_width()
                && let Some(i) = name.rfind('/')
            {
                words(ui, l, &name[..=i], CODE, SOFT).mono().w_fill();
                name = &name[i + 1..];
            }
            words(ui, l, name, CODE, INK).mono().font_medium().w_fill();
            let numbers = if stacked {
                ui.flow().w_fill().justify_end()
            } else {
                ui.row()
                    .absolute()
                    .right(edge)
                    .top(0)
                    .bottom(0)
                    .items_center()
            };
            numbers.gap(GAP).children(|ui| {
                for (text, n, tone) in counts {
                    if n > 0 {
                        words(ui, l, text, SUB, tone).mono();
                    }
                }
            });
            described(
                ui,
                &file.path,
                &t!(
                    "{state}, {added} added, {removed} removed",
                    state,
                    added = file.added,
                    removed = file.removed
                ),
            )
            .clicked()
        })
}

pub fn page(ui: &mut Ui<'_>, l: &Look, s: &mut Session) {
    let o = s.open.as_ref().unwrap();
    let c = o.changes.as_ref().unwrap();
    let mut toggle = None;
    let mut panel = None;
    if !c.ready {
        centre(ui, l, t!("Loading…"))
    } else if c.files.is_empty() {
        centre(
            ui,
            l,
            if c.blocked.is_empty() {
                t!("No changes")
            } else {
                &c.blocked
            },
        )
    } else {
        ui.scroll().fill().pt(PAD).children(|ui| {
            for f in &c.files {
                let found = o.files.get(&f.path);
                let loading = s.loading_file(&f.path);
                let expanded = found.is_some() || loading;
                ui.key(&f.path, |ui| {
                    if file_row(ui, l, f, FileRow::Expanded(expanded)) {
                        toggle = Some(f.path.clone())
                    }
                    match found {
                        Some(Found::File(places)) => {
                            for place in places {
                                if let Some(next) =
                                    lines(ui, l, &f.path, place, &c.seen, c.blocked.is_empty())
                                {
                                    panel = Some(next)
                                }
                            }
                        }
                        Some(Found::Nothing(reason)) => {
                            ui.column().w_fill().px(EDGE).children(|ui| {
                                words(ui, l, reason, CODE, SOFT).w_fill();
                            });
                        }
                        _ if loading => ui
                            .row()
                            .w_fill()
                            .min_h(ROW)
                            .center()
                            .children(|ui| ring(ui, l, None)),
                        _ => {}
                    }
                })
            }
        });
        ui.column()
            .w_fill()
            .px(EDGE)
            .pt(GAP)
            .pb(UNIT)
            .children(|ui| {
                if !c.blocked.is_empty() {
                    words(ui, l, &c.blocked, TEXT, SOFT)
                        .w_fill()
                        .text_align(cpui::Align::Center);
                } else if action(ui, &count(c.files.len()), true) {
                    panel = Some(Panel::Commit(c.seen.clone()))
                }
            })
    }
    if let Some(f) = toggle {
        s.toggle_file(f)
    }
    if let Some(panel) = panel {
        s.present(panel)
    }
    note(ui, l, s)
}
fn lines(
    ui: &mut Ui<'_>,
    l: &Look,
    path: &str,
    place: &Place,
    seen: &str,
    allowed: bool,
) -> Option<Panel> {
    let mut next = None;
    ui.column()
        .w_fill()
        .bg(l.color(MIST))
        .py(GAP)
        .children(|ui| {
            let last = place.lines.iter().map(|line| line.number).max();
            let digits = last.unwrap_or_default().to_string().len();
            for line in &place.lines {
                let sign = if line.sign.is_empty() {
                    " "
                } else {
                    &line.sign
                };
                let number = format!("{:>digits$}", line.number);
                let mut text = vec![(sign, l.color(INK))];
                if line.spans.is_empty() {
                    text.push((&line.text, l.color(INK)))
                }
                for span in &line.spans {
                    text.push((&span.text, l.named(&span.tone).unwrap_or(l.color(INK))))
                }
                ui.column().w_fill().children(|ui| {
                    code_line(ui, l, (EDGE, GROUP), &number, &text, false);
                    let quote = format!("{path}:{}\n> {} {}", line.number, line.sign, line.text);
                    if press(ui, &quote).clicked() {
                        next = Some(Panel::Remark(quote))
                    }
                });
            }
            if allowed && !place.id.is_empty() {
                ui.row().w_fill().px(EDGE).justify_end().children(|ui| {
                    if ui.row().min_h(TOUCH).center().children(|ui| {
                        words(ui, l, t!("Discard"), CODE, SOFT);
                        press(ui, t!("Discard")).clicked()
                    }) {
                        next = Some(Panel::Discard(seen.into(), path.into(), place.id.clone()))
                    }
                })
            }
        });
    next
}
