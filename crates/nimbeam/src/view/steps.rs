use super::{
    feed::{Sheet, fold_id},
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::Ui;
use nimbeam_core::{STEP_TEXTS, STEP_VERBS, score_title};
use nimbeam_locale::{t, tr};
use std::borrow::Cow;

pub fn step_mark(text: &str) -> &'static str {
    match text.split(' ').next().unwrap_or_default() {
        "Bash" | "bash" | "Run" | "Shell" | "PowerShell" | "powershell" | "pwsh" | "sh" | "zsh"
        | "Service" => "terminal",
        "Read" | "read" => "doc",
        "Edit" | "edit" | "Write" | "write" | "NotebookEdit" => "pencil",
        "Search" | "Grep" | "grep" | "find" | "Glob" | "WebSearch" => "magnifyingglass",
        "Fetch" | "WebFetch" => "arrow.up.right",
        "Agent" | "Task" => "person.crop.circle",
        _ => "bolt",
    }
}
/// The text of a step, which is kept in English, with its verb as the user reads it.
pub fn step_words(text: &str) -> Cow<'_, str> {
    let Some((verb, rest)) = text.split_once("  ") else {
        if STEP_TEXTS.contains(&text) {
            return tr(text).into();
        }
        return score_title(text).map_or(text.into(), Cow::from);
    };
    if !STEP_VERBS.contains(&verb) {
        return text.into();
    }
    let rest = match verb {
        "Allowed once" | "Cancelled" => step_words(rest),
        _ => rest.into(),
    };
    format!("{}  {rest}", tr(verb)).into()
}
pub fn fold_mark(open: bool) -> &'static str {
    if open {
        "chevron.down"
    } else {
        "chevron.right"
    }
}
fn fold_label(open: bool, label: &str) -> String {
    if open {
        t!("Collapse {name}", name = label)
    } else {
        t!("Expand {name}", name = label)
    }
}

/// How many steps have succeeded and how many have failed.
pub fn step_counts(ui: &mut Ui<'_>, look: &Look, done: usize, failed: usize) {
    for (count, mark, tone, label) in [
        (
            done,
            "checkmark",
            DONE,
            t!("{count} succeeded", count = done),
        ),
        (failed, "xmark", FAULT, t!("{count} failed", count = failed)),
    ] {
        if count > 0 {
            let (_, r) = ui
                .row()
                .h(20)
                .gap(3)
                .items_center()
                .children_with_response(|ui| {
                    symbol(ui, look, mark, 11., tone);
                    digits(ui, look, &count.to_string(), 12., Face::Medium, tone);
                });
            hint_label(ui, look, &r, &label, "");
        }
    }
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
    let n = batch.len();
    let failed = batch.iter().filter(|&&e| t.entries[e].failed).count();
    let ended = |e: &&usize| sheet.log.details.get(e).is_none_or(|c| c.done);
    let done = batch.iter().filter(ended).count().saturating_sub(failed);
    let r = menu_item(ui, look, false, 0.)
        .w_fill()
        .h(28)
        .gap(6)
        .pr(8)
        .children(|ui| {
            lead_mark(ui, |ui| symbol(ui, look, "bolt", 12., SOFT));
            caption(
                ui,
                look,
                &t!("{count} steps", count = n),
                12.,
                Face::Medium,
                SOFT,
            );
            step_counts(ui, look, done, failed);
            for mark in marks {
                symbol(ui, look, mark, 12., FAINT)
            }
            ui.spacer();
            fold(ui, look, open);
            action(
                ui,
                &fold_label(
                    open,
                    &t!(
                        "{n} steps, {done} succeeded, {failed} failed",
                        n,
                        done,
                        failed
                    ),
                ),
                false,
                28.,
            )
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
        Some(c) if c.unreported => t!("Unreported").to_owned(),
        _ if running && look.reduced => t!("Running").to_owned(),
        Some(c) if c.pending => t!("Pending").to_owned(),
        Some(c) if item.child && !c.done => String::new(),
        _ if item.child && item.failed => t!("Failed").into(),
        Some(c) if item.child && !c.result.is_empty() => tr(&c.result).to_owned(),
        _ if item.child => t!("Ended").into(),
        _ => String::new(),
    };
    if let Some(code) = item.exit_code.filter(|&code| code != 0) {
        state = t!("Exit code {code}", code)
    }
    let tone = match (item.failed, running) {
        (true, _) => FAULT,
        (_, true) => SOFT,
        _ => FAINT,
    };
    let height = (look.font(12., Face::Mono, false).size + look.spacing(14.)).max(26.);
    let step = sheet.steps.get(&e);
    let words = step_words(&item.text);
    let row = ui.row().w_fill().pl(18. * depth.min(5) as f32);
    row.children(|ui| {
        let line = if more {
            menu_item(ui, look, false, 0.)
        } else {
            ui.row().items_center()
        };
        line.w_fill().h(height).pr(8).gap(6).children(|ui| {
            lead_mark(ui, |ui| {
                if running && !look.reduced {
                    spinner(ui, look, 11., ACCENT, t!("Working"))
                } else if item.failed {
                    symbol(ui, look, "xmark.circle.fill", 12., tone)
                } else {
                    symbol(ui, look, step_mark(&item.text), 12., tone)
                }
            });
            if let Some((plus, minus)) = step.and_then(|step| step.edits)
                && let Some(call) = call
            {
                let path = &call.diffs[0].path;
                caption(ui, look, folder_name(path), 12., Face::Mono, SOFT).w_fill();
                if call.diffs.len() > 1 {
                    caption(
                        ui,
                        look,
                        &t!("{n} files", n = call.diffs.len()),
                        12.,
                        Face::Regular,
                        FAINT,
                    );
                }
                caption(ui, look, &format!("+{plus}"), 12., Face::Mono, DONE);
                caption(ui, look, &format!("-{minus}"), 12., Face::Mono, FAULT);
            } else if let Some(title) = step.and_then(|step| step.title.as_ref()) {
                super::code::command(ui, look, title, true);
            } else {
                caption(ui, look, &words, 12., Face::Mono, tone).w_fill();
            }
            // An open command shows both in its status line.
            let told = open && item.exit_code.is_some();
            if !told && let Some(tests) = step.and_then(|step| step.tests) {
                tests.draw(ui, look, false)
            }
            if !told && !state.is_empty() {
                caption(ui, look, &state, 12., Face::Mono, tone);
            }
            if !more {
                return;
            }
            fold(ui, look, open);
            let label = if running {
                t!("Running {step}", step = words)
            } else if item.failed && state.is_empty() {
                t!("Failed {step}", step = words)
            } else {
                format!("{state} {words}").trim_start().to_owned()
            };
            let r = action(ui, &fold_label(open, &label), false, height);
            on(s, r, || {
                Msg::Activity(ActivityMsg::Fold(fold_id(t.id, e, false)))
            })
        })
    })
}

pub fn fold(ui: &mut Ui<'_>, look: &Look, open: bool) {
    ui.row()
        .size(16, 20)
        .center()
        .children(|ui| symbol(ui, look, fold_mark(open), 11., FAINT))
}
