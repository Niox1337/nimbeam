use super::{
    common::*,
    feed::working,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Rect, Ui};
use nimbeam_core::{Check, CheckResult, PullPhase};
use nimbeam_locale::t;

/// The pull request of the branch and its checks, or the way to create one.
pub fn pull_status(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let Some(branch) = s.pull_branch() else {
        return;
    };
    let Some(pull) = &branch.pull else {
        if branch.refusal().is_none() {
            let r = chip(ui, look, t!("Create pull request"), |ui| {
                symbol(ui, look, "arrow.triangle.merge", 12., SOFT)
            });
            on(s, r, || Msg::Pull(PullMsg::New))
        }
        return;
    };
    let (phase, tone) = match pull.phase {
        PullPhase::Open => (t!("Open" @ "pull"), DONE),
        PullPhase::Draft => (t!("Draft"), FAINT),
        PullPhase::Merged => (t!("Merged"), ACCENT),
        PullPhase::Closed => (t!("Closed"), FAULT),
    };
    let number = format!("#{}", pull.number);
    let r = menu_item(ui, look, false, 8.).h(26).gap(6).children(|ui| {
        symbol(ui, look, "arrow.triangle.merge", 12., tone);
        caption(ui, look, &number, 12., Face::Medium, INK);
        caption(ui, look, phase, 12., Face::Regular, SOFT);
        action(
            ui,
            &t!("Pull request {number} {phase}", number, phase),
            false,
            26.,
        )
    });
    hint_label(ui, look, &r, t!("Open on GitHub"), "");
    on(s, r, || Msg::Pull(PullMsg::Visit(pull.url.clone())));
    // The first check has the result that matters most.
    let Some(first) = pull.checks.first() else {
        return;
    };
    let (mark, tone, _) = check_mark(first.result);
    let label = match first.result {
        CheckResult::Failed => t!("Checks failed"),
        CheckResult::Running => t!("Checks running"),
        CheckResult::Passed => t!("Checks passed"),
        CheckResult::Skipped => t!("Checks skipped"),
    };
    let r = toggle(ui, look, mark, label, s.pull.checks, tone);
    on(s, r, || Msg::Pull(PullMsg::Checks));
    if s.pull.checks {
        checks_menu(ui, s, look, r.rect(), &pull.checks)
    }
}

/// What is new about the pull request of the thread, above the prompt.
pub fn pull_news(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let Some(watch) = s.pull_news() else { return };
    let failed = !watch.checks.is_empty();
    let comments = match watch.comments.len() {
        0 => String::new(),
        1 => t!("1 new comment").into(),
        n => t!("{n} new comments", n),
    };
    let mut parts = vec![format!("#{}", watch.number)];
    if failed {
        parts.push(t!("Checks failed").into())
    }
    parts.extend(Some(comments).filter(|text| !text.is_empty()));
    let text = parts.join(" · ");
    let alpha = arriving(ui);
    let row = ui.row().w_fill().h(30).gap(5).pl(7).opacity(alpha);
    row.items_center().children(|ui| {
        let tone = if failed { FAULT } else { ACCENT };
        lead_mark(ui, |ui| symbol(ui, look, "arrow.triangle.merge", 12., tone));
        caption(ui, look, &text, 12., Face::Medium, INK).w_fill();
        let r = icon_button(ui, look, "wand.and.stars", t!("Ask agent"));
        on(s, r, || Msg::Pull(PullMsg::Hand(true)));
        let link = format!("https://{}/pull/{}", watch.repo, watch.number);
        let r = icon_button(ui, look, "arrow.up.right", t!("Open on GitHub"));
        on(s, r, || Msg::Pull(PullMsg::Visit(link)));
        let r = icon_button(ui, look, "xmark", t!("Dismiss"));
        on(s, r, || Msg::Pull(PullMsg::Hand(false)))
    });
}

fn check_mark(result: CheckResult) -> (&'static str, Tone, &'static str) {
    match result {
        CheckResult::Failed => ("exclamationmark.circle.fill", FAULT, t!("Failed")),
        CheckResult::Running => ("clock", SOFT, t!("Running")),
        CheckResult::Passed => ("checkmark.circle.fill", DONE, t!("Passed")),
        CheckResult::Skipped => ("minus.circle", FAINT, t!("Skipped")),
    }
}

fn checks_menu(ui: &mut Ui<'_>, s: &State, look: &Look, at: Rect, checks: &[Check]) {
    let width = 448.;
    let at = Rect::new(at.x + at.w - width, at.y, width, at.h);
    menu_at(ui, s, look, at, width, |ui| {
        if checks[0].result == CheckResult::Failed {
            let r = menu_line(ui, look, "wand.and.stars", t!("Ask agent to fix"), "");
            on(s, r, || Msg::Pull(PullMsg::Fix));
            menu_rule(ui, look)
        }
        for (i, check) in checks.iter().enumerate() {
            let (mark, tone, result) = check_mark(check.result);
            let r = ui.key(i, |ui| {
                menu_row(ui, look, false).children(|ui| {
                    menu_mark(ui, look, mark, tone);
                    menu_text(ui, look, &check.name, INK, Face::Regular);
                    caption(ui, look, result, 12., Face::Medium, SOFT)
                        .w(62)
                        .text_align(cpui::Align::End);
                    action(ui, &format!("{} {result}", check.name), false, MENU_H)
                })
            });
            hint_label(ui, look, &r, &check.name, "");
            on(s, r, || Msg::Pull(PullMsg::Visit(check.link.clone())))
        }
    })
}

/// The dialog for a new pull request.
pub fn pull_dialog(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let Some(form) = s.pull.dialog() else {
        return;
    };
    let (w, h) = ui.window_size();
    let width = 480f32.min(w - 24.);
    let creating = s.pull.creating;
    let send = |msg| s.send(Msg::Pull(msg));
    behind(ui, s, look);
    popup(ui, look, (w - width) / 2., h / 8., width, false, |ui| {
        ui.column().w_fill().p(12).gap(10).children(|ui| {
            caption(
                ui,
                look,
                t!("Create pull request"),
                14.,
                Face::Semibold,
                INK,
            )
            .aria_role(cpui::accesskit::Role::Heading);
            let text = &form.text;
            let r = text_box(ui, look, t!("Title"), &text.title, 1, |t| {
                send(PullMsg::Title(t))
            });
            claim(ui, s, &r, Focus::Menu("pull_title"));
            text_box(ui, look, t!("Description"), &text.body, 6, |t| {
                send(PullMsg::Body(t))
            });
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.row().max_w(180).children(|ui| {
                    caption(ui, look, &form.branch.branch, 12., Face::Mono, SOFT);
                });
                symbol(ui, look, "chevron.right", 9., FAINT);
                ui.row().w_fill().min_w(0).children(|ui| {
                    text_box(ui, look, t!("Base branch"), &text.base, 1, |t| {
                        send(PullMsg::Base(t))
                    });
                });
                caption(ui, look, t!("Draft"), 13., Face::Regular, INK);
                if on_off(ui, look, t!("Draft"), text.draft).changed() {
                    send(PullMsg::Draft(!text.draft))
                }
            });
            if !form.error.is_empty() {
                ink(ui, look, &form.error, 13., Face::Regular, FAULT, false).w_fill();
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let push = match form.branch.push {
                    None => String::new(),
                    Some(0) => t!("Pushes the branch first").into(),
                    Some(1) => t!("Pushes 1 commit first").into(),
                    Some(n) => t!("Pushes {n} commits first", n),
                };
                caption(ui, look, &push, 12., Face::Regular, SOFT).w_fill();
                if creating {
                    working(ui, look, t!("Creating the pull request"))
                }
                let close = if creating { t!("Close") } else { t!("Cancel") };
                on(s, chip(ui, look, close, |_| {}), || Msg::Dismiss);
                ui.row().size(66, 26).justify_end().children(|ui| {
                    if form.ready() && !creating {
                        let r = main_button(ui, look, t!("Create"), INK);
                        on(s, r, || Msg::Pull(PullMsg::Create))
                    }
                });
            });
        });
    });
}
