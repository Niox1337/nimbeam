pub use super::file::file_panel;
pub use super::review_scope::{own_copy, remove_copy, restore_dialog};
use super::{
    common::*,
    diff_pick::DiffPick,
    feed::working,
    review_scope::{commit_bar, review_scope},
    review_words::{diff_cell, note_row, ribbon},
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::Ui;
use nimbeam_core::{Change, Comparison, LineKind, Scope, load_change};
use nimbeam_locale::{t, tr};

/// Toolbar, staged notice, top padding, one file and the commit bar.
pub(super) fn review_height(s: &State) -> f32 {
    let notice = if s.review.report.staged_only > 0 {
        26.
    } else {
        0.
    };
    38. + notice + 26. * s.lost_edits().count() as f32 + 12. + FILE_STEP + 44.
}

/// Draws the changed files view and diff viewer for the active thread.
pub fn review(ui: &mut Ui<'_>, s: &mut State, i: usize, look: &Look, pick: &mut DiffPick) {
    let mut surface = ui.column().fill().min_h(review_height(s));
    if let Some(paper) = picture_paper(s, look) {
        surface = surface.bg(paper);
    }
    surface.children(|ui| {
        let copy_all = review_scope(ui, s, i, look);
        let alpha = arriving(ui);
        let staged = s.review.report.staged_only;
        if staged > 0 {
            let label = if staged == 1 {
                t!("1 file still staged").to_owned()
            } else {
                t!("{n} files still staged", n = staged)
            };
            ui.row()
                .w_fill()
                .pl(16)
                .h(26)
                .opacity(alpha)
                .children(|ui| {
                    let r = menu_item(ui, look, false, 8.).h(26).children(|ui| {
                        caption(ui, look, &label, 13., Face::Regular, SOFT);
                        action(ui, &label, false, 26.)
                    });
                    on(s, r, || Msg::Inspect(Inspect::Scope(Scope::Staged)))
                });
        }
        for (k, e) in s.lost_edits() {
            let row = ui.row().w_fill().pl(24).pr(16).h(26).gap(6);
            row.items_center().opacity(alpha).children(|ui| {
                let path = format!("{}:{}", e.path, e.edit.line());
                let label = if s.review.ignore {
                    t!(
                        "Unsaved edit of {path} hidden by the whitespace filter",
                        path
                    )
                } else {
                    t!("Unsaved edit of {path}, whose change is gone", path)
                };
                let r = caption(ui, look, &label, 13., Face::Regular, WAIT).w_fill();
                let r = r.response();
                hint_label(ui, look, &r, &e.field, "");
                if s.review.ignore {
                    let r = icon_button(ui, look, "eye", t!("Show whitespace changes"));
                    on(s, r, || Msg::Inspect(Inspect::Whitespace));
                    return;
                }
                if icon_button(ui, look, "doc.on.doc", t!("Copy")).clicked() {
                    ui.copy_text(&e.field)
                }
                let r = icon_button(ui, look, "xmark", t!("Discard edit"));
                on(s, r, || Msg::Review(ReviewMsg::Forget(k)));
            });
        }
        pick.begin(ui, s);
        let area = ui.stack().fill().children(|ui| {
            let (_, area) = ui
                .scroll()
                .fill()
                .opacity(alpha)
                .children_with_response(|ui| {
                    ui.column().w_fill().px(24).pt(12).pb(24).children(|ui| {
                        let report = &s.review.report;
                        if !report.tracked {
                            if s.review.loading || s.review.wanted {
                                working(ui, look, t!("Looking for changes"));
                            } else if s.review.failed {
                                ui.row().gap(4).items_center().children(|ui| {
                                    let label = t!("Couldn't read changes");
                                    ink(ui, look, label, 13., Face::Regular, FAINT, false);
                                    let r =
                                        icon_button(ui, look, "arrow.clockwise", t!("Try again"));
                                    on(s, r, || Msg::Inspect(Inspect::Scope(s.review.scope)));
                                });
                            } else {
                                ink(
                                    ui,
                                    look,
                                    t!("Changes unavailable"),
                                    13.,
                                    Face::Regular,
                                    FAINT,
                                    false,
                                );
                            }
                        } else if report.changes.is_empty() {
                            if staged == 0 {
                                ink(ui, look, t!("No changes"), 13., Face::Regular, FAINT, false);
                            }
                        } else {
                            visible_files(ui, s, i, look, pick);
                        }
                    });
                });
            overview(ui, &s.review, look, &area);
            area
        });
        pick.finish(ui, &s.review.grid, &area);
        export_patch(ui, s, i, pick.export_file.take(), copy_all);
        if let Some(rect) = ui.scroll_viewport(&area)
            && rect.w > 0.
            && rect.h > 0.
        {
            let before = (
                s.review.offset,
                s.review.height,
                s.review.grid.columns,
                s.review.grid.split,
            );
            let offset = ui.scroll_offset(&area);
            if let Some(y) = place_review(s, rect, offset) {
                ui.set_scroll_offset(&area, y);
            }
            let after = (
                s.review.offset,
                s.review.height,
                s.review.grid.columns,
                s.review.grid.split,
            );
            if before != after {
                ui.request_repaint();
            }
        }
        if s.review.scope != Scope::Working || !s.review.report.tracked {
            return;
        }
        let pad = column_pad(look, 0., 0., 0.);
        ui.column()
            .w_fill()
            .h(44)
            .pl(pad.left)
            .pr(pad.right)
            .gap(6)
            .children(|ui| {
                ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
                commit_bar(ui, s, i, look);
            });
    });
}

fn overview(ui: &mut Ui<'_>, r: &Review, look: &Look, area: &cpui::Response) {
    if r.grid.marks.is_empty() {
        return;
    }
    let track = ui
        .row()
        .absolute()
        .right(10)
        .top(0)
        .bottom(0)
        .children(|ui| {
            ui.canvas(12, cpui::Sizing::FILL).paint(|p| {
                for &(y, bottom, tone) in &r.grid.marks {
                    let color = look.foreground(tone);
                    p.rect(
                        cpui::Rect::new(6., y, 4., bottom - y),
                        color.alpha(color.a * 0.72),
                    );
                }
            })
        });
    if track.hovered()
        && let Some((_, y)) = ui.pointer()
        && let Some(to) = r.mark_offset(y - track.rect().y)
    {
        ui.set_cursor(cpui::CursorIcon::Pointer);
        if track.clicked() {
            ui.set_scroll_offset(area, to);
        }
    }
}

/// Draws the button in the status line that collects inline diff comments.
pub fn collect_comments(ui: &mut Ui<'_>, s: &State, thread: u64, look: &Look) {
    let n = s
        .history
        .comments
        .iter()
        .filter(|c| c.line.thread == thread)
        .count();
    if n == 0 {
        return;
    }
    let label = if n == 1 {
        t!("Add 1 comment").to_owned()
    } else {
        t!("Add {n} comments", n)
    };
    let r = chip(ui, look, &label, |_| {});
    on(s, r, || Msg::Review(ReviewMsg::Collect));
}

// A text field keeps its caret and undo history only while built every frame.
fn with_edits(start: usize, end: usize, edits: &[usize]) -> impl Iterator<Item = usize> {
    let edits = edits.iter().copied();
    edits
        .clone()
        .take_while(move |&k| k < start)
        .chain(start..end)
        .chain(edits.skip_while(move |&k| k < end))
}

fn visible_files(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look, pick: &mut DiffPick) {
    let files = &s.review.report.changes;
    let top = (s.review.offset - 12.).max(0.);
    let view_h = if s.review.height > 0. {
        s.review.height
    } else {
        ui.window_size().1
    };
    let bottom = top + view_h + 12.;
    let open = s.review.selected.unwrap_or(files.len());
    let extra = if open == files.len() {
        0.
    } else if s.review.grid.rows.is_empty() {
        30.
    } else {
        s.review.grid.height
    };
    let file_at = |y: f32| {
        if y >= (open + 1) as f32 * FILE_STEP + extra {
            ((y - extra) / FILE_STEP) as usize
        } else {
            open.min((y / FILE_STEP) as usize)
        }
    };
    let start = file_at(top);
    let end = (file_at(bottom) + 1).min(files.len());
    let keep = s
        .review
        .selected
        .filter(|_| !s.review.grid.edit_rows.is_empty());
    let mut y = 0.;
    for k in with_edits(start, end, keep.as_slice()) {
        let at = k as f32 * FILE_STEP + if open < k { extra } else { 0. };
        if at > y {
            ui.row().w_fill().h(at - y).children(|_| {});
        }
        let card_h = 38. + if k == open { extra } else { 0. };
        file_card(ui, s, i, k, (open == k, card_h), look, pick);
        ui.row().w_fill().h(8).children(|_| {});
        y = at + card_h + 8.;
    }
    let after = (files.len() as f32 * FILE_STEP + extra - y).max(0.);
    if after > 0. {
        ui.row().w_fill().h(after).children(|_| {});
    }
}

fn file_card(
    ui: &mut Ui<'_>,
    s: &State,
    i: usize,
    k: usize,
    (open, card_h): (bool, f32),
    look: &Look,
    pick: &mut DiffPick,
) {
    let change = &s.review.report.changes[k];
    let included = s.included(&change.path);
    let seen = s.review.seen.contains(&change.path);
    let unsaved = s.unsaved_edits().any(|(_, e)| e.path == change.path);
    ui.key(change.path.as_str(), |ui| {
        ui.column()
            .w_fill()
            .h(card_h)
            .rounded(look.radius(8.))
            .border(1, look.color(LINE))
            .overflow_hidden()
            .children(|ui| {
                ui.row().w_fill().h(38).px(4).items_center().children(|ui| {
                    if s.review.scope == Scope::Working {
                        let label = t!("Include {path}", path = change.path);
                        if check_box(ui, look, &label, included).changed() {
                            s.send(Msg::Git(GitMsg::Include(change.path.clone())))
                        }
                    }
                    let head = ui
                        .row()
                        .w_fill()
                        .min_w(0)
                        .h(38)
                        .px(8)
                        .gap(8)
                        .items_center()
                        .opacity(if seen && !open { 0.5 } else { 1. })
                        .hover(|st| st.bg(look.color(MIST)))
                        .active(|st| st.bg(look.color(HOVER)))
                        .children(|ui| {
                            let label = if open {
                                t!("Fold {path}", path = change.path)
                            } else {
                                t!("Expand {name}", name = change.path)
                            };
                            let head = action(ui, &label, open, 38.);
                            let fold = if open {
                                "chevron.down"
                            } else {
                                "chevron.right"
                            };
                            symbol(ui, look, fold, 9., FAINT);
                            path_text(ui, look, &change.path, 13.);
                            if unsaved {
                                symbol(ui, look, "pencil", 12., WAIT);
                            }
                            if !change.large
                                && !s.review.loading
                                && !s.review.wanted
                                && (!change.loaded() || !change.hunks.is_empty())
                            {
                                let copy = t!("Copy patch for {path}", path = change.path);
                                let save = t!("Save patch for {path}", path = change.path);
                                let buttons = [
                                    ("doc.on.doc", copy.as_str()),
                                    ("square.and.arrow.down", save.as_str()),
                                ];
                                let hit = ui.row().size(60, 34).children(|ui| {
                                    corner(ui, look, head.hovered() || head.focused(), &buttons)
                                });
                                if let Some(action) = hit {
                                    pick.export_file = Some((k, action == 1));
                                }
                            }
                            if change.added > 0 {
                                caption(
                                    ui,
                                    look,
                                    &format!("+{}", change.added),
                                    12.,
                                    Face::Mono,
                                    DONE,
                                );
                            }
                            if change.removed > 0 {
                                caption(
                                    ui,
                                    look,
                                    &format!("-{}", change.removed),
                                    12.,
                                    Face::Mono,
                                    FAULT,
                                );
                            }
                            if look.page >= 720. && (change.added > 0 || change.removed > 0) {
                                change_bar(ui, look, change);
                            }
                            head
                        });
                    let hint = unsaved.then(|| t!("Unsaved edit in {path}", path = change.path));
                    hint_label(ui, look, &head, hint.as_deref().unwrap_or(&change.path), "");
                    on(s, head, || Msg::OpenFile(change.path.clone()));
                    if let Some(name) = change.path.strip_prefix(&s.review.report.comparison.prefix)
                    {
                        let name = s.listed_path(name);
                        let r =
                            text_button(ui, look, "square.and.arrow.up", t!("Open in default app"));
                        on(s, r, || {
                            Msg::Read(Read::Open(Destination::DefaultApp(name.clone())))
                        });
                        let r =
                            text_button(ui, look, "doc", &t!("Open {name}", name = change.path));
                        on(s, r, || Msg::Read(Read::Open(Destination::Link(name))));
                    }
                    if change.large {
                        return;
                    }
                    let label = if seen {
                        t!("Review {path} again", path = change.path)
                    } else {
                        t!("Mark {path} reviewed", path = change.path)
                    };
                    let tone = if seen { DONE } else { FAINT };
                    let r = square(ui, look, &label, seen, |ui| {
                        symbol(ui, look, "checkmark", 12., tone)
                    });
                    on(s, r, || Msg::MarkFile(change.path.clone()))
                });
                if open {
                    file_lines(ui, s, i, k, look, pick);
                }
            });
    });
}

fn file_lines(ui: &mut Ui<'_>, s: &State, i: usize, file: usize, look: &Look, pick: &mut DiffPick) {
    let change = &s.review.report.changes[file];
    let grid = &s.review.grid;
    if grid.rows.is_empty() {
        ui.row()
            .w_fill()
            .h(30)
            .px(12)
            .items_center()
            .children(|ui| {
                let label = if change.large {
                    t!("Patch over 1 MB")
                } else if !change.mark().is_empty() && change.hunks.is_empty() {
                    if change.extra {
                        t!("Empty file")
                    } else {
                        t!("File metadata changed")
                    }
                } else if s.review.scanning {
                    t!("Loading changes")
                } else {
                    t!("Changes unavailable")
                };
                caption(ui, look, label, 12., Face::Regular, FAINT).w_fill();
                if change.large
                    && let Some(path) = change.path.strip_prefix(&s.review.report.comparison.prefix)
                {
                    let r = icon_button(ui, look, "square.and.pencil", t!("Open in editor"));
                    on(s, r, || {
                        Msg::Read(Read::Open(Destination::Link(s.listed_path(path))))
                    });
                }
            });
        return;
    }
    let top = s.review.offset - 50. - file as f32 * FILE_STEP;
    let view_h = if s.review.height > 0. {
        s.review.height
    } else {
        ui.window_size().1
    };
    let bottom = top + view_h;
    let path = &*s.listed_path(&change.path);
    let start = grid.rows.partition_point(|r| r.top + r.height <= top);
    let end = grid.rows.partition_point(|r| r.top < bottom);
    let mut rows = with_edits(start, end, &grid.edit_rows).peekable();
    let mut y = 0.;
    while let Some(first) = rows.next() {
        let row = grid.rows[first];
        if row.top > y {
            ui.row().w_fill().h(row.top - y).children(|_| {});
        }
        let run_of = |k: usize| {
            let line = &grid.lines[grid.rows[k].line];
            (line.run, line.kind == LineKind::Place)
        };
        let run = run_of(first);
        let mut last = first;
        while let Some(k) = rows.next_if(|&k| run_of(k) == run) {
            last = k;
        }
        y = grid.rows[last].top + grid.rows[last].height;
        ui.key(("run", run), |ui| {
            ui.column().w_fill().children(|ui| {
                for (offset, &row) in grid.rows[first..=last].iter().enumerate() {
                    let at_row = first + offset;
                    let line = &grid.lines[row.line];
                    let inline = row.part == 0 && grid.inline_actions(row.line, s.review.scope);
                    let actions = |ui: &mut Ui<'_>| {
                        let hunk = grid.lines[row.line - 1].index;
                        ui.row().absolute().top(0).right(10).children(|ui| {
                            hunk_actions(ui, s, i, file, hunk, look);
                        });
                    };
                    if line.kind == LineKind::Place {
                        if !grid.joined(line) {
                            hunk_bar(ui, s, i, file, line, look);
                        }
                        if let Some(edit) = s.edit_below(line.index) {
                            hunk_field(ui, s, edit, look)
                        }
                        for &k in grid.lost.iter().filter(|_| line.index == 0) {
                            let number = s.history.comments.get(k).map_or(0, |c| c.line.number);
                            let place = t!("Line {number} is not in these changes", number);
                            note_row(ui, s, k, Some(&place), look)
                        }
                    } else if grid.split {
                        ui.key(("pair", at_row), |ui| {
                            ui.row().w_fill().h(row.height).children(|ui| {
                                let band = if line.kind == LineKind::Same {
                                    None
                                } else {
                                    grid.bands.get(
                                        grid.bands
                                            .partition_point(|b| b.left.max(b.right) <= row.top),
                                    )
                                };
                                for right in [false, true] {
                                    let at = if right && line.kind == LineKind::Removed {
                                        line.mate
                                    } else if !right && line.kind == LineKind::Added {
                                        None
                                    } else {
                                        Some(row.line)
                                    };
                                    ui.column().w_fill().min_w(0).h_fill().children(|ui| {
                                        if let Some(ix) = at {
                                            diff_cell(ui, s, path, row, (ix, right), look, pick);
                                        } else if let Some(b) = band
                                            && row.top == b.top
                                        {
                                            let edge = look.foreground(b.tone());
                                            ui.row()
                                                .w_fill()
                                                .h(1)
                                                .bg(edge.alpha(edge.a * 0.6))
                                                .children(|_| {});
                                        }
                                    });
                                    if right && inline {
                                        actions(ui);
                                    }
                                    if !right {
                                        ribbon(ui, look, row, band)
                                    }
                                }
                            });
                        });
                    } else if inline {
                        ui.column().w_fill().h(row.height).children(|ui| {
                            diff_cell(ui, s, path, row, (row.line, true), look, pick);
                            actions(ui);
                        });
                    } else {
                        diff_cell(ui, s, path, row, (row.line, true), look, pick);
                    }
                }
            });
        });
    }
    let after = (grid.height - y).max(0.);
    if after > 0. {
        ui.row().w_fill().h(after).children(|_| {});
    }
}

fn hunk_bar(ui: &mut Ui<'_>, s: &State, i: usize, file: usize, line: &DiffText, look: &Look) {
    let hunk = line.index;
    let tail = line.raw.is_empty();
    ui.row()
        .w_fill()
        .h(28)
        .px(10)
        .items_center()
        .bg(look.color(MIST))
        .children(|ui| {
            if let Some(&Some(n)) = s.review.grid.hidden.get(hunk)
                && n > 0
            {
                let label = if n == 1 {
                    t!("1 unchanged line").to_owned()
                } else {
                    t!("{n} unchanged lines", n)
                };
                let r = menu_item(ui, look, false, 6.).gap(5).h(26).children(|ui| {
                    symbol(
                        ui,
                        look,
                        if tail { "arrow.down" } else { "arrow.up" },
                        12.,
                        ACCENT,
                    );
                    caption(ui, look, &label, 12., Face::Regular, ACCENT);
                    action(ui, &label, false, 26.)
                });
                on(s, r, || Msg::Inspect(Inspect::Expand(hunk, false)));
                if n > EXPAND_LINES {
                    let label = t!("Show all");
                    let r = menu_item(ui, look, false, 6.).h(26).children(|ui| {
                        caption(ui, look, label, 12., Face::Medium, ACCENT);
                        action(ui, label, false, 26.)
                    });
                    on(s, r, || Msg::Inspect(Inspect::Expand(hunk, true)));
                }
                ui.row().w(8).children(|_| {});
            }
            if !tail {
                caption(ui, look, tr(&line.raw), 12., Face::Mono, SOFT)
                    .tabular_nums(true)
                    .w_fill();
                hunk_actions(ui, s, i, file, hunk, look);
            }
        });
}

fn hunk_actions(ui: &mut Ui<'_>, s: &State, i: usize, file: usize, hunk: usize, look: &Look) {
    let change = &s.review.report.changes[file];
    let accepted = &s.stage.threads[i].accepted;
    let can_apply = s.can_apply();
    if s.review.scope == Scope::Working
        && let Some(h) = change.hunks.get(hunk)
        && !h.id.is_empty()
    {
        if can_apply {
            if change.has_file() && s.edit_at(&h.id).is_none() {
                let r = icon_button(ui, look, "pencil", t!("Edit"));
                claim(ui, s, &r, Focus::Change(h.id.clone()));
                on(s, r, || {
                    Msg::Review(ReviewMsg::Change {
                        file,
                        id: h.id.clone(),
                    })
                })
            }
            let r = icon_button(ui, look, "xmark", t!("Reject"));
            on(s, r, || Msg::Hunk {
                file,
                hunk,
                id: h.id.clone(),
                reject: true,
            });
        }
        let seen = accepted.contains(&s.review.mark_of(&h.id));
        let label = if seen {
            t!("Review again")
        } else {
            t!("Mark reviewed")
        };
        let tone = if seen { DONE } else { SOFT };
        let r = toggle(ui, look, "checkmark", label, seen, tone);
        on(s, r, || Msg::Hunk {
            file,
            hunk,
            id: h.id.clone(),
            reject: false,
        });
    }
}

/// The lines of a change as a field, with the buttons that save them or give them up.
fn hunk_field(ui: &mut Ui<'_>, s: &State, e: &HunkField, look: &Look) {
    ui.key(("edit", &e.id), |ui| {
        let frame = ui.column().w_fill().h(s.edit_height(e));
        let frame = frame.px(10).pt(6).gap(6);
        frame.children(|ui| {
            let high = e.rows() as f32 * s.code_step() + 12.;
            // The text field gives up the focus on Escape, so the key is read before it.
            let focused = ui.local("focused", || false);
            let escape = focused && ui.take_key(cpui::Key::Escape);
            let mut text = e.field.clone();
            let theme = multiline_theme(ui, look.font(12., Face::Mono, false).size);
            let r = ui.with_theme(theme, |ui| {
                ui.textarea(&mut text)
                    .multiline(3)
                    .mono()
                    .no_wrap()
                    .aria_label(t!("Edit"))
                    .w_fill()
                    .h(high)
                    .response()
            });
            if text != e.field {
                s.send(Msg::Review(ReviewMsg::Typed(e.id.clone(), text)))
            }
            let target = Focus::Change(e.id.clone());
            if s.focus.as_ref() == Some(&target) {
                ui.select_text(&r, 0..0)
            }
            claim(ui, s, &r, target);
            ui.local_mut("focused", || false, |f| *f = r.focused());
            let save = || Msg::Review(ReviewMsg::Save(e.id.clone()));
            let discard = || Msg::Review(ReviewMsg::Discard(e.id.clone()));
            if r.focused() && pressed(ui, s, "save") {
                s.send(save())
            }
            if escape && !e.is_changed() {
                s.send(discard())
            }
            let buttons = ui.row().w_fill().h(26).gap(6).items_center().justify_end();
            buttons.children(|ui| {
                let r = chip(ui, look, t!("Cancel"), |_| {});
                on(s, r, discard);
                let ready = s.can_save_edit() || !e.is_changed();
                let r = main_button(ui, look, t!("Save"), if ready { INK } else { FAINT });
                on(s, r, save)
            });
        })
    });
}

struct PatchJob {
    context: (u64, Scope, bool),
    save: Option<String>,
    worker: Worker<Result<String, String>>,
}

fn export_patch(
    ui: &mut Ui<'_>,
    s: &mut State,
    i: usize,
    file: Option<(usize, bool)>,
    copy_all: bool,
) {
    let thread = &s.stage.threads[i];
    let context = (thread.id, s.review.scope, s.review.ignore);
    let report = &s.review.report;
    let pending = ui.local_mut("patch_job", || None::<PatchJob>, Option::take);
    let (result, save) = if file.is_some() || copy_all {
        let (files, save) = if let Some((index, save)) = file {
            let file = &report.changes[index];
            let name = save.then(|| format!("{}.patch", folder_name(&file.path)));
            (std::slice::from_ref(file), name)
        } else {
            (report.changes.as_slice(), None)
        };
        if files.iter().any(needs_patch) {
            let folder = s.review_folder(i);
            let comparison = report.comparison.clone();
            let files = files.to_vec();
            let waker = ui.waker();
            let notify: Notify = std::sync::Arc::new(move || waker.wake());
            let worker = Worker::start(&notify, move || patch_text(&folder, &comparison, &files));
            match worker {
                Ok(worker) => ui.local_mut(
                    "patch_job",
                    || None,
                    |job| {
                        *job = Some(PatchJob {
                            context,
                            save,
                            worker,
                        })
                    },
                ),
                Err(e) => s.notice = e.to_string(),
            }
            return;
        }
        (
            patch_text(&s.review_folder(i), &report.comparison, files),
            save,
        )
    } else {
        let Some(job) = pending.filter(|job| job.context == context) else {
            return;
        };
        match job.worker.result() {
            Ok(result) => (result, job.save),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ui.local_mut("patch_job", || None, |slot| *slot = Some(job));
                return;
            }
            Err(_) => (Err(t!("Could not prepare the patch.").into()), None),
        }
    };
    match result {
        Ok(text) => {
            if let Some(name) = save {
                s.send(Msg::Export(Export {
                    name,
                    bytes: text.into_bytes(),
                }));
            } else {
                ui.copy_text(text);
            }
        }
        Err(message) => s.notice = message,
    }
}

fn needs_patch(file: &Change) -> bool {
    file.runs.is_empty() && !file.large
}

fn patch_text(folder: &str, comparison: &Comparison, files: &[Change]) -> Result<String, String> {
    let mut text = String::new();
    for file in files {
        if needs_patch(file) {
            let change =
                load_change(folder, comparison, &file.summary()).map_err(|e| e.to_string())?;
            append_patch(&mut text, &change)?;
        } else {
            append_patch(&mut text, file)?;
        }
    }
    Ok(text)
}

fn append_patch(out: &mut String, change: &Change) -> Result<(), String> {
    if change.large || change.hunks.is_empty() || change.hunks.iter().any(|h| h.id.is_empty()) {
        return Err(t!("No complete text patch for {path}.", path = change.path));
    }
    for (i, hunk) in change.hunks.iter().enumerate() {
        let patch = change.raw_patch(hunk);
        let Some(start) = patch.find("\n@@ ") else {
            return Err(t!(
                "Could not read the patch for {path}.",
                path = change.path
            ));
        };
        out.push_str(if i == 0 { &patch } else { &patch[start + 1..] });
    }
    Ok(())
}

fn change_bar(ui: &mut Ui<'_>, look: &Look, change: &Change) {
    let added = change.added as f32;
    let removed = change.removed as f32;
    let total = added + removed;
    let width = (total.sqrt() * 4.).round().clamp(8., 32.);
    let left = (width * added / total)
        .round()
        .clamp(added.min(1.), width - removed.min(1.));
    ui.canvas(32, 4).pointer_events_none().paint(|p| {
        for (x, w, tone) in [
            (0., left, DONE),
            (left, width - left, FAULT),
            (width, 32. - width, LINE),
        ] {
            if w > 0. {
                p.rect(cpui::Rect::new(x, 0., w, 4.), look.color(tone));
            }
        }
    });
}
