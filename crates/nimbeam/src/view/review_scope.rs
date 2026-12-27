use super::{
    common::*,
    feed::working,
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Key, Rect, Response, Ui};
use nimbeam_core::{EntryKind, Preview, RestoreKind, Scope, Thread, headline};

const RESTORE_ROW: f32 = 26.;

/// Returns the label of a review scope for the given thread.
pub fn scope_name(scope: Scope, t: &Thread) -> String {
    match scope {
        Scope::Working => "Working tree".into(),
        Scope::Staged => "Staged".into(),
        Scope::Last => "Last run".into(),
        Scope::Branch => "Branch".into(),
        Scope::Prompt(n) => t
            .entries
            .iter()
            .find(|e| e.kind == EntryKind::Prompt && e.checkpoint == n)
            .map(|e| headline(&e.text, 36))
            .unwrap_or_default(),
    }
}

/// Draws the review toolbar with scope picker, split toggle and find bar.
pub fn review_scope(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look) {
    let side = if s.timeline.hidden { 0. } else { look.side };
    ui.row()
        .w_fill()
        .h(30)
        .px(24)
        .gap(4)
        .items_center()
        .children(|ui| {
            let label = scope_name(s.review.scope, &s.stage.threads[i]);
            let max_w = if s.review.find.open { 154. } else { 300. };
            let tracked = s.review.report.tracked;
            let source = menu_item(ui, look, s.review.menu, 8.)
                .max_w(max_w)
                .h(26)
                .gap(6)
                .children(|ui| {
                    caption(ui, look, &label, 13., Face::Medium, INK);
                    symbol(ui, look, "chevron.down", 9., SOFT);
                    let theme = cpui::Theme {
                        control_height: 26.,
                        ..ui.theme()
                    };
                    ui.row().absolute().inset(0).children(|ui| {
                        ui.with_theme(theme, |ui| {
                            ui.button("")
                                .link()
                                .w_fill()
                                .disabled(!tracked)
                                .aria_label(format_args!("Changes in {label}"))
                                .when(s.review.menu, |b| b.aria_value("expanded"))
                                .response()
                        })
                    })
                });
            claim(ui, s, &source, Focus::Menu("source"));
            if tracked {
                on(s, source, || Msg::Inspect(Inspect::Menu));
            }
            if s.review.menu {
                scope_menu(ui, s, i, look, source.rect());
            }
            if ui.window_size().0 - side >= 900. {
                let r = toggle(
                    ui,
                    look,
                    "rectangle.split.2x1",
                    "Split view",
                    s.settings.prefs.split_diff,
                    SOFT,
                );
                on(s, r, || Msg::Inspect(Inspect::Split));
            }
            ui.row().w_fill().children(|_| {});
            if s.review.find.open {
                find_changes(ui, s, look);
            }
        });
}

fn find_changes(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let f = &s.review.find;
    let r = ui
        .row()
        .w(132)
        .h(26)
        .px(6)
        .items_center()
        .rounded(look.radius(6.))
        .bg(look.color(MIST))
        .children(|ui| {
            field(ui, look, "Find in changes", &f.field, |text| {
                s.send(Msg::Inspect(Inspect::Query(text)))
            })
        });
    claim(ui, s, &r, Focus::Menu("diff_find"));
    if r.focused() {
        if ui.take_key(Key::Escape) {
            s.send(Msg::Inspect(Inspect::Close));
        }
        for (id, back) in [("field_confirm", false), ("field_previous", true)] {
            if pressed(ui, s, id) {
                s.send(Msg::Inspect(Inspect::Move(back)));
            }
        }
    }
    let count = if f.field.is_empty() {
        String::new()
    } else if f.hits.is_empty() {
        "0".into()
    } else {
        format!("{}/{}", f.current + 1, f.hits.len())
    };
    caption(ui, look, &count, 12., Face::Regular, SOFT).w(56);
    let r = icon_button(ui, look, "chevron.up", "Previous match");
    on(s, r, || Msg::Inspect(Inspect::Move(true)));
    let r = icon_button(ui, look, "chevron.down", "Next match");
    on(s, r, || Msg::Inspect(Inspect::Move(false)));
    let r = icon_button(ui, look, "xmark", "Close find");
    on(s, r, || Msg::Inspect(Inspect::Close));
}

fn scope_menu(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look, at: Rect) {
    let t = &s.stage.threads[i];
    let report = &s.review.report;
    menu_at(ui, s, look, at, 334., |ui| {
        let r = scope_item(ui, s, look, Scope::Working, t);
        claim(ui, s, &r, Focus::Menu("working"));
        if report.staged {
            scope_item(ui, s, look, Scope::Staged, t);
        }
        if report.checkpoints.contains(&t.last_checkpoint) {
            scope_item(ui, s, look, Scope::Last, t);
        }
        if !report.merge_base.is_empty() {
            scope_item(ui, s, look, Scope::Branch, t);
        }
        for &n in &report.checkpoints {
            if n != t.last_checkpoint {
                ui.key(n, |ui| {
                    scope_item(ui, s, look, Scope::Prompt(n), t);
                });
            }
        }
        menu_rule(ui, look);
        menu_row(ui, look, false).children(|ui| {
            menu_text(ui, look, "Hide whitespace changes", INK, Face::Regular);
            let r = on_off(ui, look, "Hide whitespace changes", s.review.ignore);
            if r.changed() {
                s.send(Msg::Inspect(Inspect::Whitespace));
            }
        });
    });
}

fn scope_item(ui: &mut Ui<'_>, s: &State, look: &Look, scope: Scope, t: &Thread) -> Response {
    let active = scope == s.review.scope;
    let name = scope_name(scope, t);
    let time = match scope {
        Scope::Prompt(ms) => thread_age(s.now_ms, ms),
        _ => String::new(),
    };
    let label = if time.is_empty() {
        name.clone()
    } else {
        format!("{name} {time}")
    };
    let r = menu_row(ui, look, active).children(|ui| {
        menu_check(ui, look, active);
        menu_text(ui, look, &name, INK, Face::Regular);
        if !time.is_empty() {
            caption(ui, look, &time, 11., Face::Regular, FAINT);
        }
        action(ui, label.trim(), active, MENU_H)
    });
    on(s, r, || Msg::Inspect(Inspect::Scope(scope)));
    r
}

fn thread_age(now: u64, id: u64) -> String {
    let minutes = now.saturating_sub(id) / 60_000;
    if minutes == 0 {
        "now".into()
    } else if minutes < 60 {
        format!("{minutes}m")
    } else if minutes < 1440 {
        format!("{}h", minutes / 60)
    } else {
        format!("{}d", minutes / 1440)
    }
}

/// Draws the toggle for an own repository copy beside the folder chip.
pub fn own_copy(ui: &mut Ui<'_>, s: &State, look: &Look) {
    ui.row().size(28, 26).children(|ui| {
        if s.git.own || s.git.tracked && s.git.folder == s.setup.folder {
            let tone = if s.git.own { ACCENT } else { FAINT };
            let r = toggle(ui, look, "square.on.square", "Own copy", s.git.own, tone);
            on(s, r, || Msg::Git(GitMsg::Own));
        }
    });
}

/// Draws the commit message field and repository action buttons.
pub fn commit_bar(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look) {
    let report = &s.review.report;
    let ready = s.can_apply()
        && !s.review.message.trim().is_empty()
        && report
            .changes
            .iter()
            .any(|f| !s.review.excluded.contains(&f.path));
    let alpha = arriving(ui);
    ui.row()
        .w_fill()
        .max_w(look.column)
        .h(32)
        .gap(4)
        .items_center()
        .opacity(alpha)
        .children(|ui| {
            let r = ui
                .row()
                .w_fill()
                .h(28)
                .px(8)
                .items_center()
                .rounded(look.radius(6.))
                .hover(|st| st.bg(look.color(MIST)))
                .active(|st| st.bg(look.color(MIST)))
                .children(|ui| {
                    field(ui, look, "Commit message", &s.review.message, |text| {
                        s.send(Msg::Git(GitMsg::Message(text)))
                    })
                });
            if r.focused() && pressed(ui, s, "field_confirm") {
                s.send(Msg::Git(GitMsg::Commit));
            }
            let r = icon_button(ui, look, "wand.and.stars", "Draft from title");
            on(s, r, || Msg::Git(GitMsg::Draft));
            let commit = ui
                .row()
                .size(68, 28)
                .center()
                .when(ready, |st| {
                    st.rounded(look.radius(7.))
                        .hover(|h| h.bg(look.color(HOVER)))
                        .active(|a| a.bg(look.color(LINE)))
                })
                .children(|ui| {
                    caption(
                        ui,
                        look,
                        "Commit",
                        12.,
                        Face::Medium,
                        if ready { ACCENT } else { FAINT },
                    );
                    let theme = cpui::Theme {
                        control_height: 28.,
                        ..ui.theme()
                    };
                    ui.row().absolute().inset(0).children(|ui| {
                        ui.with_theme(theme, |ui| {
                            ui.button("")
                                .link()
                                .w_fill()
                                .disabled(!ready)
                                .aria_label("Commit")
                                .response()
                        })
                    })
                });
            if ready {
                on(s, commit, || Msg::Git(GitMsg::Commit));
            }
            if report.ahead > 0 {
                let r = menu_item(ui, look, false, 8.).h(26).gap(5).children(|ui| {
                    symbol(ui, look, "arrow.up", 12., SOFT);
                    caption(ui, look, &report.ahead.to_string(), 12., Face::Medium, SOFT);
                    action(ui, &format!("Push {}", report.ahead), false, 26.)
                });
                on(s, r, || Msg::Git(GitMsg::Push));
            }
            if s.stage.threads[i].worktree.is_some() {
                let r = icon_button(ui, look, "arrow.triangle.merge", "Merge into origin");
                on(s, r, || Msg::Git(GitMsg::Merge));
                let r = icon_button(ui, look, "trash", "Remove copy");
                on(s, r, || Msg::Git(GitMsg::Remove));
            }
        });
}

/// Draws the confirmation dialog for removing a repository copy.
pub fn remove_copy(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if outside(ui) {
        s.send(Msg::Dismiss);
    }
    let (w, h) = ui.window_size();
    let side = if s.timeline.hidden { 0. } else { look.side };
    let left = (w + side - 210.) / 2.;
    popup(ui, look, left, h / 2. - 50., 210., false, |ui| {
        let r = menu_row(ui, look, false).children(|ui| {
            menu_text(ui, look, "Remove copy and branch", FAULT, Face::Medium);
            action(ui, "Remove copy and branch", false, MENU_H)
        });
        on(s, r, || Msg::Git(GitMsg::Remove));
        let r = menu_row(ui, look, false).children(|ui| {
            menu_text(ui, look, "Cancel", INK, Face::Regular);
            action(ui, "Cancel", false, MENU_H)
        });
        on(s, r, || Msg::Dismiss);
    });
}

/// Draws the checkpoint restore preview and confirmation dialog.
pub fn restore_dialog(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if outside(ui) {
        s.send(Msg::Dismiss);
    }
    let (w, h) = ui.window_size();
    let side = if s.timeline.hidden { 0. } else { look.side };
    let width = 480.0_f32.min((w - 24.).max(0.));
    let height = (h - MENU_TOP - 108.).clamp(RESTORE_ROW, 8. * RESTORE_ROW);
    let busy = !s.history.restoring.is_empty();
    let left = (w + side - width) / 2.;
    let top = (h - height - 88.) / 2.;
    popup(ui, look, left, top, width, false, |ui| {
        ui.row()
            .w_fill()
            .h(42)
            .px(12)
            .items_center()
            .children(|ui| {
                if let Some(p) = &s.history.preview {
                    let base = match p.count {
                        0 => "No files will change".to_owned(),
                        1 => "1 file will change".to_owned(),
                        n => format!("{n} files will change"),
                    };
                    let label = if s.history.changed {
                        format!("Files changed. {base}")
                    } else {
                        base
                    };
                    caption(ui, look, &label, 14., Face::Semibold, INK)
                        .aria_role(cpui::accesskit::Role::Heading);
                } else {
                    let label = if busy {
                        "Restoring files"
                    } else {
                        "Comparing files"
                    };
                    working(ui, look, label);
                }
            });
        if let Some(p) = &s.history.preview {
            restore_files(ui, look, p, height);
        } else {
            ui.row().w_fill().h(height).children(|_| {});
        }
        ui.row().w_fill().justify_end().gap(8).p(6).children(|ui| {
            let cancel = chip(ui, look, if busy { "Close" } else { "Cancel" }, |_| {});
            claim(ui, s, &cancel, Focus::Menu("cancel"));
            on(s, cancel, || Msg::Dismiss);
            ui.row().size(70, 26).justify_end().children(|ui| {
                if let Some(p) = &s.history.preview
                    && p.count > 0
                    && s.can_restore(&s.setup.folder)
                {
                    let accept = chip(ui, look, "Restore", |_| {});
                    on(s, accept, || Msg::Review(ReviewMsg::Restore));
                }
            });
        });
    });
}

fn restore_files(ui: &mut Ui<'_>, look: &Look, p: &Preview, height: f32) {
    ui.list(p.files.len())
        .row_height(RESTORE_ROW)
        .h(height)
        .show(|ui, i| {
            let file = &p.files[i];
            let (name, tone) = match file.kind {
                RestoreKind::Added => ("plus", DONE),
                RestoreKind::Changed => ("pencil", SOFT),
                RestoreKind::Removed => ("minus", FAULT),
            };
            let alpha = arriving(ui);
            ui.row()
                .w_fill()
                .h(RESTORE_ROW)
                .px(12)
                .gap(8)
                .items_center()
                .opacity(alpha)
                .children(|ui| {
                    symbol(ui, look, name, 12., tone);
                    if file.path.contains(['\n', '\r', '\t']) {
                        let shown =
                            serde_json::to_string(&file.path).unwrap_or_else(|_| file.path.clone());
                        caption(ui, look, &shown, 12., Face::Mono, INK).w_fill();
                    } else {
                        caption(ui, look, &file.path, 12., Face::Mono, INK).w_fill();
                    }
                });
        });
}
