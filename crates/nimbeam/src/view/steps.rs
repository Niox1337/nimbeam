use super::{
    feed::{Sheet, fold_id},
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::Ui;

fn step_mark(text: &str) -> &'static str {
    match text.split(' ').next().unwrap_or_default() {
        "Bash" | "bash" | "Run" | "Service" => "terminal",
        "Read" | "read" => "doc",
        "Edit" | "edit" | "Write" | "write" | "NotebookEdit" => "pencil",
        "Search" | "Grep" | "grep" | "find" | "Glob" | "WebSearch" => "magnifyingglass",
        "Fetch" | "WebFetch" => "arrow.up.right",
        "Agent" | "Task" => "person.crop.circle",
        _ => "bolt",
    }
}
fn fold_mark(open: bool) -> &'static str {
    if open {
        "chevron.down"
    } else {
        "chevron.right"
    }
}
fn fold_label(open: bool, label: &str) -> String {
    format!("{} {label}", if open { "Collapse" } else { "Expand" })
}

/// The line that opens and closes a run of steps.
pub fn group_row(ui: &mut Ui<'_>, sheet: &Sheet<'_, '_>, batch: &[usize], open: bool) {
    let (s, look, t) = (sheet.s, sheet.look, sheet.t);
    let mut marks: Vec<&str> = vec![];
    for &e in batch {
        let mark = step_mark(&t.entries[e].text);
        if !marks.contains(&mark) {
            marks.push(mark)
        }
    }
    let label = format!("{} steps", batch.len());
    let r = menu_item(ui, look, false, 0.)
        .h(26)
        .gap(6)
        .pr(6)
        .children(|ui| {
            lead_mark(ui, |ui| symbol(ui, look, fold_mark(open), 11., FAINT));
            caption(ui, look, &label, 12., Face::Regular, FAINT);
            for mark in marks {
                symbol(ui, look, mark, 12., FAINT)
            }
            action(ui, &fold_label(open, &label), false, 26.)
        });
    on(s, r, || {
        Msg::Activity(ActivityMsg::Fold(fold_id(t.id, batch[0], true)))
    })
}

/// A step of an agent. `more` tells whether it can be opened.
pub fn step_row(
    ui: &mut Ui<'_>,
    sheet: &Sheet<'_, '_>,
    e: usize,
    depth: usize,
    open: bool,
    more: bool,
) {
    let (s, look, t) = (sheet.s, sheet.look, sheet.t);
    let item = &t.entries[e];
    let call = sheet.log.details.get(&e);
    let running = call.is_some_and(|c| !c.done && !c.pending && !c.unreported);
    let mut state = match call {
        Some(c) if c.pending => "Pending".to_owned(),
        Some(c) if item.child && !c.done => String::new(),
        _ if item.child && item.failed => "Failed".into(),
        Some(c) if item.child && !c.result.is_empty() => c.result.clone(),
        _ if item.child => "Ended".into(),
        _ => String::new(),
    };
    if let Some(code) = item.exit_code.filter(|&code| code != 0) {
        state = format!("Exit code {code}")
    }
    let tone = match (item.failed, running) {
        (true, _) => FAULT,
        (_, true) => SOFT,
        _ => FAINT,
    };
    let height = look.font(12., Face::Mono, false).size + 10.;
    let row = ui.row().w_fill().pl(18. * depth.min(5) as f32);
    row.children(|ui| {
        let line = if more {
            menu_item(ui, look, false, 0.)
        } else {
            ui.row().items_center()
        };
        line.w_fill().h(height).gap(6).children(|ui| {
            lead_mark(ui, |ui| {
                if running {
                    spinner(ui, look, 11., ACCENT, "Working")
                } else if item.failed {
                    symbol(ui, look, "exclamationmark.circle.fill", 12., tone)
                } else {
                    symbol(ui, look, step_mark(&item.text), 12., tone)
                }
            });
            caption(ui, look, &item.text, 12., Face::Mono, tone).w_fill();
            if !state.is_empty() {
                caption(ui, look, &state, 12., Face::Mono, tone);
            }
            if !more {
                return;
            }
            ui.row()
                .size(28, 20)
                .center()
                .children(|ui| symbol(ui, look, fold_mark(open), 11., FAINT));
            let label = if running {
                format!("Running {}", item.text)
            } else if item.failed && state.is_empty() {
                format!("Failed {}", item.text)
            } else {
                format!("{state} {}", item.text).trim_start().to_owned()
            };
            let r = action(ui, &fold_label(open, &label), false, height);
            on(s, r, || {
                Msg::Activity(ActivityMsg::Fold(fold_id(t.id, e, false)))
            })
        })
    })
}
