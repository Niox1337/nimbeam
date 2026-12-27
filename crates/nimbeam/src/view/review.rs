pub use super::file::file_panel;
pub use super::review_scope::{own_copy, remove_copy, restore_dialog};
use super::{
    common::*,
    feed::working,
    review_scope::{commit_bar, review_scope},
    review_words::diff_cell,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::Ui;
use nimbeam_core::{LineKind, Scope};

/// Draws the changed files view and diff viewer for the active thread.
pub fn review(ui: &mut Ui<'_>, s: &mut State, i: usize, look: &Look) {
    let mut surface = ui.column().fill();
    if let Some(paper) = picture_paper(s, look) {
        surface = surface.bg(paper);
    }
    surface.children(|ui| {
        review_scope(ui, s, i, look);
        let alpha = arriving(ui);
        let (_, area) = ui
            .scroll()
            .fill()
            .opacity(alpha)
            .children_with_response(|ui| {
                ui.column().w_fill().px(24).pt(12).pb(24).children(|ui| {
                    let report = &s.review.report;
                    if !report.tracked {
                        if s.review.loading || s.review.wanted {
                            working(ui, look, "Looking for changes");
                        } else {
                            ink(
                                ui,
                                look,
                                "Changes unavailable",
                                13.,
                                Face::Regular,
                                FAINT,
                                false,
                            );
                        }
                    } else if report.changes.is_empty() {
                        ink(ui, look, "No changes", 13., Face::Regular, FAINT, false);
                    } else {
                        visible_files(ui, s, i, look);
                    }
                });
            });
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
        let pad = column_pad(ui, look, 0., 0., 0.);
        ui.column()
            .w_fill()
            .h(44)
            .pl(pad.left)
            .pr(pad.right)
            .gap(6)
            .children(|ui| {
                if s.review.scope == Scope::Working && s.review.report.tracked {
                    ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
                    commit_bar(ui, s, i, look);
                }
            });
    });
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
        "Add 1 comment".to_owned()
    } else {
        format!("Add {n} comments")
    };
    let r = chip(ui, look, &label, |_| {});
    on(s, r, || Msg::Review(ReviewMsg::Collect));
}

fn visible_files(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look) {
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
    let mut start = open.min((top / FILE_STEP) as usize);
    if top >= (open + 1) as f32 * FILE_STEP + extra {
        start = ((top - extra) / FILE_STEP) as usize;
    }
    start = start.min(files.len());
    let mut y = start as f32 * FILE_STEP + if open < start { extra } else { 0. };
    if y > 0. {
        ui.row().w_fill().h(y).children(|_| {});
    }
    let mut k = start;
    while k < files.len() && y < bottom {
        let card_h = 38. + if k == open { extra } else { 0. };
        file_card(ui, s, i, k, open == k, card_h, look);
        ui.row().w_fill().h(8).children(|_| {});
        y += FILE_STEP + if k == open { extra } else { 0. };
        k += 1;
    }
    let after = (files.len() as f32 * FILE_STEP + extra - y).max(0.);
    if after > 0. {
        ui.row().w_fill().h(after).children(|_| {});
    }
}

fn file_card(ui: &mut Ui<'_>, s: &State, i: usize, k: usize, open: bool, card_h: f32, look: &Look) {
    let change = &s.review.report.changes[k];
    let included = !s.review.excluded.contains(&change.path);
    let accepted = &s.stage.threads[i].accepted;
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
                        let mark = if included {
                            "checkmark.square.fill"
                        } else {
                            "square"
                        };
                        let tone = if included { ACCENT } else { FAINT };
                        let r = toggle(
                            ui,
                            look,
                            mark,
                            &format!("Include {}", change.path),
                            false,
                            tone,
                        );
                        on(s, r, || Msg::Git(GitMsg::Include(change.path.clone())));
                    }
                    let head = ui
                        .row()
                        .w_fill()
                        .min_w(0)
                        .h(38)
                        .px(8)
                        .gap(8)
                        .items_center()
                        .hover(|st| st.bg(look.color(MIST)))
                        .active(|st| st.bg(look.color(HOVER)))
                        .children(|ui| {
                            caption(ui, look, &change.path, 13., Face::Mono, INK).w_fill();
                            if s.review.scope == Scope::Working
                                && !change.hunks.is_empty()
                                && change
                                    .hunks
                                    .iter()
                                    .all(|h| accepted.iter().any(|x| x == &h.id))
                            {
                                symbol(ui, look, "checkmark", 11., DONE);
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
                            let fold = if open { "chevron.up" } else { "chevron.down" };
                            symbol(ui, look, fold, 9., FAINT);
                            let label = if open {
                                format!("Fold {}", change.path)
                            } else {
                                format!("Expand {}", change.path)
                            };
                            action(ui, &label, open, 38.)
                        });
                    on(s, head, || Msg::OpenFile(change.path.clone()));
                    if let Some(name) = change.path.strip_prefix(&s.review.report.comparison.prefix)
                    {
                        let r = text_button(ui, look, "square.and.arrow.up", "Open in default app");
                        on(s, r, || {
                            Msg::Read(Read::Open(Destination::DefaultApp(name.into())))
                        });
                        let r = text_button(ui, look, "doc", &format!("Open {}", change.path));
                        on(s, r, || {
                            Msg::Read(Read::Open(Destination::Link(name.into())))
                        });
                    }
                });
                if open {
                    file_lines(ui, s, i, k, look);
                }
            });
    });
}

fn file_lines(ui: &mut Ui<'_>, s: &State, i: usize, file: usize, look: &Look) {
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
                    "Patch over 1 MB"
                } else if change.loaded() && change.hunks.is_empty() {
                    "File metadata changed"
                } else if s.review.scanning {
                    "Loading changes"
                } else {
                    "Changes unavailable"
                };
                caption(ui, look, label, 12., Face::Regular, FAINT).w_fill();
                if change.large
                    && let Some(path) = change.path.strip_prefix(&s.review.report.comparison.prefix)
                {
                    let r = icon_button(ui, look, "square.and.pencil", "Open in editor");
                    on(s, r, || {
                        Msg::Read(Read::Open(Destination::Link(path.into())))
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
    let mut start = grid.rows.partition_point(|r| r.top + r.height <= top);
    let mut y = grid.rows.get(start).map_or(grid.height, |r| r.top);
    if y > 0. {
        ui.row().w_fill().h(y).children(|_| {});
    }
    while start < grid.rows.len() && y < bottom {
        let run = grid.lines[grid.rows[start].line].run;
        let first = start;
        while start < grid.rows.len() && y < bottom && grid.lines[grid.rows[start].line].run == run
        {
            y += grid.rows[start].height;
            start += 1;
        }
        ui.key(("run", run), |ui| {
            ui.column().w_fill().children(|ui| {
                for (offset, &row) in grid.rows[first..start].iter().enumerate() {
                    let at_row = first + offset;
                    let line = &grid.lines[row.line];
                    if line.kind == LineKind::Place {
                        hunk_bar(ui, s, i, file, line, look);
                    } else if grid.split {
                        ui.key(("pair", at_row), |ui| {
                            ui.row().w_fill().h(row.height).children(|ui| {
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
                                            diff_cell(ui, s, &change.path, row, ix, right, look);
                                        }
                                    });
                                    if !right {
                                        ui.row()
                                            .w(1)
                                            .h_fill()
                                            .bg(look.color(LINE))
                                            .children(|_| {});
                                    }
                                }
                            });
                        });
                    } else {
                        diff_cell(ui, s, &change.path, row, row.line, true, look);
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
    let change = &s.review.report.changes[file];
    let accepted = &s.stage.threads[i].accepted;
    let can_apply = s.can_apply();
    let hunk = line.index;
    ui.row()
        .w_fill()
        .h(28)
        .px(10)
        .items_center()
        .bg(look.color(MIST))
        .children(|ui| {
            caption(ui, look, &line.raw, 12., Face::Mono, SOFT).w_fill();
            if s.review.scope == Scope::Working
                && let Some(h) = change.hunks.get(hunk)
                && !h.id.is_empty()
            {
                if can_apply {
                    let r = icon_button(ui, look, "xmark", "Reject");
                    on(s, r, || Msg::Hunk {
                        file,
                        hunk,
                        id: h.id.clone(),
                        reject: true,
                    });
                }
                let seen = accepted.iter().any(|x| x == &h.id);
                let label = if seen {
                    "Review again"
                } else {
                    "Mark reviewed"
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
        });
}
