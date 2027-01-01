use super::{
    feed::{Row, Sheet, fold_id},
    theme::{Face, caption},
    widgets::*,
};
use crate::{
    select::{Drawn, Node, Pick},
    *,
};
use cpui::Ui;
use nimbeam_core::{STEP_TEXTS, STEP_VERBS, TIME_LIMIT, score_title};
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
        _ if text == TIME_LIMIT => "clock",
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
pub fn command_title<'a>(
    text: &'a str,
    call: Option<&'a nimbeam_core::Tool>,
) -> Option<Cow<'a, str>> {
    let command = if step_mark(text) == "terminal"
        && let Some((_, command)) = text.split_once("  ")
    {
        command
    } else {
        call?.command.lines().next()?
    };
    Some(plain_console(command))
}

pub fn heading<'a>(text: &'a str, call: Option<&'a nimbeam_core::Tool>) -> Cow<'a, str> {
    if let Some(diff) = call.and_then(|c| c.diffs.first()) {
        return folder_name(&diff.path).into();
    }
    command_title(text, call).unwrap_or_else(|| step_words(text))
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

pub(super) fn marked_title(
    ui: &mut Ui<'_>,
    look: &Look,
    pick: &Pick,
    node: Node,
    body: &super::inline::Inline,
    tone: Tone,
) {
    let font = look.font(12., Face::Mono, false);
    let height = look.line_height(ui.font_system(), font);
    ui.row()
        .w_fill()
        .h(height)
        .overflow_hidden()
        .children(|ui| {
            let text = &body.text;
            let mut range = 0..text.len();
            if let Some((_, hit)) = pick.hits.get(pick.current).filter(|(n, _)| *n == node) {
                let width = ui.available_width();
                let lines = body.layout(ui.font_system(), font, width, look.revision);
                if let Some(line) = lines.iter().find(|line| line.contains(&hit.start)) {
                    range = line.clone()
                }
            }
            caption(ui, look, &text[range.clone()], 12., Face::Mono, tone).w_fill();
            pick.marks(
                ui,
                look,
                &Drawn {
                    node,
                    text,
                    font,
                    range,
                    runs: &[],
                },
                height,
            )
        })
}

/// A step of an agent. `more` tells whether it can be opened.
pub fn step_row(ui: &mut Ui<'_>, sheet: &Sheet<'_, '_>, pick: &mut Pick, row: &Row) {
    let &Row::Step(e, depth, open, more, title) = row else {
        return;
    };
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
    let mut title_step = ui.local_mut(
        ("step", &item.text),
        super::feed::console::Step::default,
        std::mem::take,
    );
    let step = sheet.steps.get(&e).unwrap_or_else(|| {
        title_step.read(item, call);
        &title_step
    });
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
            let edits = step.edits;
            if let Some(entry) = title {
                let reply = sheet.texts[entry].reply();
                let node = Node {
                    entry,
                    id: reply.id,
                    row: 0,
                    cell: 0,
                    source: 0,
                };
                marked_title(
                    ui,
                    look,
                    pick,
                    node,
                    &reply.blocks[0].cells[0],
                    if edits.is_some() { SOFT } else { tone },
                );
            } else if let Some(call) = call.filter(|_| edits.is_some()) {
                caption(
                    ui,
                    look,
                    folder_name(&call.diffs[0].path),
                    12.,
                    Face::Mono,
                    SOFT,
                )
                .w_fill();
            } else if let Some(title) = step.title.as_ref() {
                super::code::command(ui, look, title, true);
            } else {
                caption(ui, look, &words, 12., Face::Mono, tone).w_fill();
            }
            if let Some((plus, minus)) = edits
                && let Some(call) = call
            {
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
            }
            // An open command shows both in its status line.
            let told = open && call.is_some() && item.exit_code.is_some();
            if !told && let Some(tests) = step.tests {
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
    });
    ui.local_mut(
        ("step", &item.text),
        super::feed::console::Step::default,
        |step| *step = title_step,
    );
}

pub fn fold(ui: &mut Ui<'_>, look: &Look, open: bool) {
    ui.row()
        .size(16, 20)
        .center()
        .children(|ui| symbol(ui, look, fold_mark(open), 11., FAINT))
}
