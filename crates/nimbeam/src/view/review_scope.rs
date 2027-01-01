use super::{
    common::*,
    feed::working,
    pull::pull_status,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Key, Rect, Response, Ui};
use nimbeam_core::{EntryKind, Preview, RestoreKind, Scope, Thread, headline};
use nimbeam_locale::t;

const RESTORE_ROW: f32 = 26.;

/// Returns the label of a review scope for the given thread.
pub fn scope_name(scope: Scope, t: &Thread) -> String {
    match scope {
        Scope::Working => t!("Working tree").into(),
        Scope::Staged => t!("Staged").into(),
        Scope::Last => t!("Last run").into(),
        Scope::Branch => t!("Branch").into(),
        Scope::Prompt(n) => t
            .entries
            .iter()
            .find(|e| e.kind == EntryKind::Prompt && e.checkpoint == n)
            .map(|e| headline(&e.text, 36))
            .unwrap_or_default(),
    }
}

/// Draws the review toolbar with scope picker, split toggle and find bar.
pub fn review_scope(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look) -> bool {
    let mut copy = false;
    ui.row()
        .w_fill()
        .h(38)
        .pt(8)
        .px(16)
        .gap(4)
        .items_center()
        .children(|ui| {
            let mut label = scope_name(s.review.scope, &s.stage.threads[i]);
            if !s.review.repo.is_empty() {
                label = format!("{} · {label}", s.review.repo)
            }
            let max_w = if s.review.find.open { 154. } else { 300. };
            let tracked = s.review.report.tracked || !s.review.repos.is_empty();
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
                                .aria_label(t!("Changes in {label}", label))
                                .when(s.review.menu, |b| b.aria_value(t!("expanded")))
                                .response()
                        })
                    })
                });
            claim(ui, s, &source, Focus::Menu("source"));
            if tracked {
                on(s, source, || Msg::Inspect(Inspect::Menu));
            }
            if s.review.menu {
                copy = scope_menu(ui, s, i, look, source.rect());
            }
            if look.page >= 900. {
                let r = toggle(
                    ui,
                    look,
                    "rectangle.split.2x1",
                    t!("Split view"),
                    s.settings.prefs.split_diff,
                    SOFT,
                );
                on(s, r, || Msg::Inspect(Inspect::Split));
            }
            review_progress(ui, s, look);
            ui.row().w_fill().children(|_| {});
            if !s.review.find.open || look.page >= 900. {
                pull_status(ui, s, look);
            }
            if s.review.find.open {
                find_changes(ui, s, look);
            }
        });
    copy
}

/// How many files were reviewed. A click opens the next one that was not.
fn review_progress(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let files = s.review.report.changes.iter().filter(|c| !c.large);
    let (seen, total) = (s.review.seen.len(), files.count());
    if seen == 0 || total == 0 {
        return;
    }
    let label = t!("{seen} of {total} files reviewed", seen, total);
    let tone = if seen < total { SOFT } else { DONE };
    let r = menu_item(ui, look, false, 8.).h(26).gap(5).children(|ui| {
        symbol(ui, look, "checkmark", 11., tone);
        digits(
            ui,
            look,
            &format!("{seen}/{total}"),
            12.,
            Face::Medium,
            tone,
        );
        action(ui, &label, false, 26.)
    });
    hint_label(ui, look, &r, &label, "");
    if seen < total {
        on(s, r, || Msg::NextFile)
    }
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
            field(ui, look, t!("Find in changes"), &f.field, |text| {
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
    digits(ui, look, &count, 13., Face::Regular, SOFT);
    let r = icon_button(ui, look, "chevron.up", t!("Previous match"));
    on(s, r, || Msg::Inspect(Inspect::Move(true)));
    let r = icon_button(ui, look, "chevron.down", t!("Next match"));
    on(s, r, || Msg::Inspect(Inspect::Move(false)));
    let r = icon_button(ui, look, "xmark", t!("Close find"));
    on(s, r, || Msg::Inspect(Inspect::Close));
}

fn scope_menu(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look, at: Rect) -> bool {
    let mut copy = false;
    let t = &s.stage.threads[i];
    let report = &s.review.report;
    menu_at(ui, s, look, at, 334., |ui| {
        for (name, count) in &s.review.repos {
            let r = ui.key(name, |ui| repository_item(ui, s, look, name, *count));
            on(s, r, || Msg::Inspect(Inspect::Repository(name.clone())))
        }
        if !s.review.repos.is_empty() {
            menu_rule(ui, look)
        }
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
        if report.checkpoints.iter().any(|&n| n != t.last_checkpoint) {
            menu_rule(ui, look);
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
            menu_text(ui, look, t!("Hide whitespace changes"), INK, Face::Regular);
            let r = on_off(ui, look, t!("Hide whitespace changes"), s.review.ignore);
            if r.changed() {
                s.send(Msg::Inspect(Inspect::Whitespace));
            }
        });
        if !report.changes.is_empty() && !s.review.loading && !s.review.wanted {
            let r = menu_line(ui, look, "doc.on.doc", t!("Copy all changes"), "");
            if r.clicked() {
                copy = true;
                s.send(Msg::Dismiss);
            }
        }
        if s.review.repos.len() > 1 {
            ui.row().w_fill().px(8).h(26).items_center().children(|ui| {
                caption(
                    ui,
                    look,
                    t!("Files outside repositories are not listed"),
                    12.,
                    Face::Regular,
                    FAINT,
                );
            });
        }
    });
    copy
}

fn repository_item(ui: &mut Ui<'_>, s: &State, look: &Look, name: &str, count: usize) -> Response {
    let active = name == s.review.repo;
    menu_row(ui, look, active).children(|ui| {
        menu_check(ui, look, active);
        menu_text(ui, look, name, INK, Face::Regular);
        if count > 0 {
            digits(ui, look, &count.to_string(), 12., Face::Regular, SOFT);
        }
        action(ui, name, active, MENU_H)
    })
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
            digits(ui, look, &time, 12., Face::Regular, SOFT);
        }
        action(ui, label.trim(), active, MENU_H)
    });
    on(s, r, || Msg::Inspect(Inspect::Scope(scope)));
    r
}

fn thread_age(now: u64, id: u64) -> String {
    let minutes = now.saturating_sub(id) / 60_000;
    if minutes == 0 {
        t!("now").into()
    } else if minutes < 60 {
        t!("{minutes}m", minutes)
    } else if minutes < 1440 {
        t!("{hours}h", hours = minutes / 60)
    } else {
        t!("{days}d", days = minutes / 1440)
    }
}

/// Draws the toggle for an own repository copy beside the folder chip.
pub fn own_copy(ui: &mut Ui<'_>, s: &State, look: &Look) {
    ui.row().size(28, 26).children(|ui| {
        if s.git.own || s.git.tracked && s.git.folder == s.setup.folder {
            let tone = if s.git.own { ACCENT } else { FAINT };
            let r = toggle(
                ui,
                look,
                "square.on.square",
                t!("Own copy"),
                s.git.own,
                tone,
            );
            on(s, r, || Msg::Git(GitMsg::Own));
        }
    });
}

fn commit_text(s: &State, t: &Thread) -> Option<String> {
    let files = &s.review.report.changes;
    let mut included = files.iter().filter(|f| s.included(&f.path));
    let count = included.clone().count();
    if count == files.len() {
        return Some(headline(&t.title, 72));
    }
    let first = folder_name(&included.next()?.path);
    Some(match count {
        1 => format!("Update {first}"),
        2 => format!("Update {first} and {}", folder_name(&included.next()?.path)),
        _ => format!("Update {first} and {} more", count - 1),
    })
}

/// Draws the commit message field and repository action buttons.
pub fn commit_bar(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look) {
    let report = &s.review.report;
    let ready = s.can_apply()
        && !s.review.message.trim().is_empty()
        && report.changes.iter().any(|f| s.included(&f.path));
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
                .bg(look.color(MIST))
                .border(1, look.color(LINE))
                .focus_within(|st| st.ring(1, look.color(ACCENT)))
                .children(|ui| {
                    ui.key(
                        (s.current, &s.stage.threads[i].folder, &s.review.repo),
                        |ui| {
                            field(ui, look, t!("Commit message"), &s.review.message, |text| {
                                s.send(Msg::Git(GitMsg::Message(text)))
                            })
                        },
                    )
                });
            if r.focused() && pressed(ui, s, "field_confirm") && ready {
                s.send(Msg::Git(GitMsg::Commit));
            }
            if icon_button(ui, look, "wand.and.stars", t!("Draft from title")).clicked()
                && let Some(text) = commit_text(s, &s.stage.threads[i])
            {
                ui.replace_text(&r, 0..s.review.message.len(), &text);
                ui.focus(&r)
            }
            let (commit, area) = ui
                .row()
                .size(68, 28)
                .center()
                .when(ready, |st| {
                    st.rounded(look.radius(7.))
                        .bg(look.color(ACCENT).alpha(0.09))
                        .hover(|h| h.bg(look.color(HOVER)))
                        .active(|a| a.bg(look.color(look.chosen())))
                })
                .children_with_response(|ui| {
                    caption(
                        ui,
                        look,
                        t!("Commit"),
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
                                .aria_label(t!("Commit"))
                                .response()
                        })
                    })
                });
            if s.unsaved_edits().next().is_some() {
                let target = if ready { &commit } else { &area };
                hint_label(ui, look, target, t!("Unsaved edits won't be committed"), "");
            }
            if ready {
                on(s, commit, || Msg::Git(GitMsg::Commit));
            }
            if report.ahead > 0
                && let Some((remote, target)) = &report.push
            {
                let target = target.strip_prefix("refs/heads/").unwrap_or(target);
                let label = t!(
                    "Push {count} to {remote}/{target}",
                    count = report.ahead,
                    remote,
                    target
                );
                let shown = if target == report.branch {
                    report.ahead.to_string()
                } else if look.page < 620. {
                    t!("{count} to {target}", count = report.ahead, target)
                } else {
                    t!("Push {count} to {target}", count = report.ahead, target)
                };
                let item = menu_item(ui, look, false, 8.)
                    .max_w((look.page - 374.).clamp(96., 240.))
                    .h(26)
                    .gap(5);
                let r = item.children(|ui| {
                    symbol(ui, look, "arrow.up", 12., SOFT);
                    caption(ui, look, &shown, 12., Face::Medium, SOFT);
                    action(ui, &label, false, 26.)
                });
                hint_label(ui, look, &r, &label, "");
                on(s, r, || Msg::Git(GitMsg::Push));
            }
            if let Some(copy) = &s.stage.threads[i].worktree {
                let label = if copy.repos.len() > 1 {
                    t!("Merge all repositories into origin")
                } else {
                    t!("Merge into origin")
                };
                let r = icon_button(ui, look, "arrow.triangle.merge", label);
                on(s, r, || Msg::Git(GitMsg::Merge));
                let r = icon_button(ui, look, "trash", t!("Remove copy"));
                on(s, r, || Msg::Git(GitMsg::Remove));
            }
        });
}

/// Draws the confirmation dialog for removing a repository copy.
pub fn remove_copy(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if outside_dialog(ui, look) {
        s.send(Msg::Dismiss);
    }
    let (w, h) = ui.window_size();
    let side = if s.timeline.hidden { 0. } else { look.side };
    let left = (w + side - 210.) / 2.;
    popup(ui, look, left, h / 2. - 50., 210., false, |ui| {
        let r = menu_row(ui, look, false).children(|ui| {
            menu_text(ui, look, t!("Remove copy and branch"), FAULT, Face::Medium);
            action(ui, t!("Remove copy and branch"), false, MENU_H)
        });
        on_single(s, r, || Msg::Git(GitMsg::Remove));
        let r = menu_row(ui, look, false).children(|ui| {
            menu_text(ui, look, t!("Cancel"), INK, Face::Regular);
            action(ui, t!("Cancel"), false, MENU_H)
        });
        on(s, r, || Msg::Dismiss);
    });
}

/// Draws the checkpoint restore preview and confirmation dialog.
pub fn restore_dialog(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if outside_dialog(ui, look) {
        s.send(Msg::Dismiss);
    }
    let (w, h) = ui.window_size();
    let side = if s.timeline.hidden { 0. } else { look.side };
    let width = 480.0_f32.min((w - 24.).max(0.));
    let rows = s.history.preview.as_ref().map_or(3, |p| p.files.len());
    let combined = s.history.cut.is_some() && s.history.preview.is_some();
    let extra = if combined { 42. } else { 0. };
    let most = (h * 0.75 - 108. - extra).clamp(RESTORE_ROW, 8. * RESTORE_ROW);
    let height = (rows as f32 * RESTORE_ROW).min(most);
    let busy = !s.history.restoring.is_empty();
    let left = (w + side - width) / 2.;
    popup(ui, look, left, h / 4., width, false, |ui| {
        ui.row()
            .w_fill()
            .h(42)
            .px(12)
            .items_center()
            .children(|ui| {
                if let Some(p) = &s.history.preview {
                    let base = match p.count {
                        0 => t!("No files will change").to_owned(),
                        1 => t!("1 file will change").to_owned(),
                        n => t!("{n} files will change", n),
                    };
                    let label = if s.history.changed {
                        t!("Files changed. {base}", base)
                    } else {
                        base
                    };
                    caption(ui, look, &label, 14., Face::Semibold, INK)
                        .aria_role(cpui::accesskit::Role::Heading);
                } else {
                    let label = if busy {
                        t!("Restoring files")
                    } else {
                        t!("Comparing files")
                    };
                    working(ui, look, label);
                }
            });
        if let Some(p) = &s.history.preview {
            if combined {
                ui.row().w_fill().px(12).pb(8).children(|ui| {
                    let text = t!(
                        "The prompt becomes a draft. The full conversation stays in the archive."
                    );
                    ink(ui, look, text, 13., Face::Regular, SOFT, false).w_fill();
                });
            }
            restore_files(ui, look, p, height);
        } else {
            ui.row().w_fill().h(height).children(|_| {});
        }
        ui.row()
            .w_fill()
            .justify_end()
            .gap(8)
            .px(12)
            .py(8)
            .children(|ui| {
                let cancel = chip(
                    ui,
                    look,
                    if busy { t!("Close") } else { t!("Cancel") },
                    |_| {},
                );
                claim(ui, s, &cancel, Focus::Menu("cancel"));
                on(s, cancel, || Msg::Dismiss);
                ui.row().size(74, 26).justify_end().children(|ui| {
                    if let Some(p) = &s.history.preview
                        && (p.count > 0 || s.history.cut.is_some())
                        && s.can_restore(&s.setup.folder)
                    {
                        let label = if s.history.cut.is_some() {
                            t!("Rewind")
                        } else {
                            t!("Restore")
                        };
                        let accept = main_button(ui, look, label, INK);
                        on_single(s, accept, || Msg::Review(ReviewMsg::Restore));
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
                        path_text(ui, look, &file.path, 12.);
                    }
                });
        });
}
