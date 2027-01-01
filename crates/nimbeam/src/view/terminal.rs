//! Bottom terminal panel view with draggable height, quiet tab bar, search bar, and grid painter.

mod box_drawing;
pub mod colors;
mod grid;
mod input;
mod powerline;

use crate::terminal::Conversation;
use std::path::PathBuf;
use std::time::Instant;

use cpui::{Color, CursorIcon, Font, Frame, Key, Metrics, Place, Rect, Sizing, Ui};
use nimbeam_locale::t;
use winc_pty::protocol::{Modes, Size};

use self::colors::TerminalPalette;
use self::grid::{Colors, GridFont, draw_cursor, draw_line, draw_preedit, width_at};
use self::input::{TERMINAL_KEYS, handle_grid_input};
use super::palettes::{ACCENT, FAULT, INK, LINE, MIST, PAPER, SOFT};
use super::theme::{Face, Look, caption, ink};
use super::widgets::{
    action as overlay_action, corner, hint_label, icon_button, landing, menu_item, pixel, slide,
};
use crate::terminal::tab::{Point, TabEnd, TermTab};
use crate::terminal::{MIN_HEIGHT, Terminals};

// CustomArea tag passed to App::paint for the terminal grid.
pub const GRID_TAG: u32 = 0x5445_524D;

const HEADER_H: f32 = 34.0;
const PAD_X: f32 = 12.0;
const PAD_BOTTOM: f32 = 6.0;

// File target activated by a command-click on a path inside terminal output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileLink {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub col: Option<usize>,
}

// Actions requested by explicit user clicks inside the terminal panel.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TerminalAction {
    pub open_url: Option<String>,
    pub open_file: Option<FileLink>,
}

#[derive(Clone, Copy)]
pub(super) struct GridGeometry {
    pub area: Rect,
    pub cell: f32,
    pub line_height: f32,
}

impl GridGeometry {
    pub(super) fn grid_rect(&self, tab: &TermTab) -> Rect {
        let usable_w = (self.area.w - PAD_X * 2.0).max(self.cell);
        let usable_h = (self.area.h - PAD_BOTTOM).max(self.line_height);
        let rows = (usable_h / self.line_height).floor().max(1.0);
        let height = rows * self.line_height;
        let below = tab.view_top() > 0 && !tab.modes.has(Modes::ALT_SCREEN);
        let y = if below {
            self.area.y + (usable_h - height).max(0.0)
        } else {
            self.area.y
        };
        Rect::new(self.area.x + PAD_X, y, usable_w, height)
    }

    pub(super) fn view_rect(&self, tab: &TermTab) -> Rect {
        let grid = self.grid_rect(tab);
        Rect::new(
            grid.x,
            self.area.y,
            grid.w,
            (grid.bottom() - self.area.y).max(0.0),
        )
    }

    pub(super) fn origin(&self, tab: &TermTab, scale: f32) -> (u64, f32) {
        let (first, cut) = tab.viewport();
        let y = self.area.y - cut * self.line_height;
        let scale = scale.max(1.0);
        (first, (y * scale).round() / scale)
    }

    pub(super) fn point_at(&self, tab: &TermTab, x: f32, y: f32, between: bool) -> Option<Point> {
        let grid = self.grid_rect(tab);
        let view = self.view_rect(tab);
        let (first, origin) = self.origin(tab, 1.0);
        let clamped_y = y.clamp(view.y, (view.bottom() - 0.5).max(view.y));
        let display_row = first + ((clamped_y - origin) / self.line_height).floor().max(0.0) as u64;
        let last = tab.display_len().checked_sub(1)?;
        let line = tab.row_at(display_row.min(last))?;
        let cells = (x - grid.x) / self.cell;
        let col = if between {
            tab.char_boundary(line, cells)
        } else {
            cells.floor().max(0.0) as usize
        }
        .min(usize::from(tab.size.cols));
        Some(Point { line, col })
    }

    pub(super) fn cell_at(&self, tab: &TermTab, x: f32, y: f32) -> Option<(u16, u16)> {
        let grid = self.grid_rect(tab);
        let view = self.view_rect(tab);
        let (first, origin) = self.origin(tab, 1.0);
        let clamped_y = y.clamp(view.y, (view.bottom() - 0.5).max(view.y));
        let display_row = first + ((clamped_y - origin) / self.line_height).floor().max(0.0) as u64;
        let line = tab.row_at(display_row)?;
        let row = line.checked_sub(tab.history.1)?;
        let col = ((x - grid.x) / self.cell).floor().max(0.0) as usize;
        let cols = usize::from(tab.size.cols).max(1);
        Some((row as u16, col.min(cols - 1) as u16))
    }

    pub(super) fn cursor_rect(&self, tab: &TermTab) -> Rect {
        let grid = self.grid_rect(tab);
        let (first, origin) = self.origin(tab, 1.0);
        let line = tab.history.1 + u64::from(tab.cursor.row);
        let display = tab.display_of(line);
        let x = (grid.x - self.area.x) + f32::from(tab.cursor.col) * self.cell;
        let y = (origin - self.area.y) + (display.saturating_sub(first) as f32) * self.line_height;
        Rect::new(x.max(0.0), y.max(0.0), self.cell, self.line_height)
    }
}

fn code_font(look: &Look) -> Font {
    look.font(13.0, Face::Mono, false)
}

fn grid_size(area: Rect, cell: f32, line_height: f32, scale: f32) -> (Size, f32) {
    let w = (area.w - PAD_X * 2.0).max(cell);
    let h = (area.h - PAD_BOTTOM).max(line_height);
    let cols = (w / cell).floor().clamp(1.0, f32::from(u16::MAX)) as u16;
    let rows_f = (h / line_height).floor().max(1.0);
    let rows = rows_f.min(f32::from(u16::MAX)) as u16;
    let slack = ((h - rows_f * line_height) / line_height).clamp(0.0, 0.999);
    let width = ((f32::from(cols) * cell) * scale)
        .round()
        .min(f32::from(u16::MAX)) as u16;
    let height = ((f32::from(rows) * line_height) * scale)
        .round()
        .min(f32::from(u16::MAX)) as u16;
    (
        Size {
            cols,
            rows,
            width,
            height,
        },
        slack,
    )
}

/// The id of the tab that is being dragged.
struct DraggedTab(u16);

#[derive(Clone, Copy, Default)]
struct ResizeDrag {
    dragging: bool,
    start_y: f32,
    start_h: f32,
}

// Declares the bottom terminal panel for the active conversation and returns user link actions.
// The panel leaves the height `above` free.
pub fn panel(
    ui: &mut Ui<'_>,
    look: &Look,
    terminals: &mut Terminals,
    conversation: Conversation,
    above: f32,
    review: Option<f32>,
) -> TerminalAction {
    let mut action = TerminalAction::default();
    let open = terminals.is_open(conversation);
    let shown = slide(ui, ("terminal_height", conversation), open);
    if !open && shown == 0. {
        return action;
    }

    let palette = TerminalPalette::from_look(look);
    terminals.set_theme(palette.to_pty_theme());
    terminals.poll();
    let now = Instant::now();
    terminals.tick(now);
    if let Some(due) = terminals.next_due() {
        let wait = due.saturating_duration_since(now);
        if wait.is_zero() {
            ui.request_repaint();
        } else {
            ui.request_repaint_after(wait);
        }
    }

    let (_, win_h) = ui.window_size();
    let max_h = match review {
        Some(height) => (win_h - above - height).max(0.),
        None => (win_h - above - look.spacing(72.)).max(MIN_HEIGHT),
    };
    let min_h = MIN_HEIGHT.min(max_h);
    let panel_h = pixel(ui, terminals.height().clamp(min_h, max_h));
    // Only the visible height takes space above the bottom edge of the sheet.
    let hidden = pixel(ui, panel_h * (1. - shown));

    let mut resize = ui.local(("term_resize", conversation), ResizeDrag::default);
    let font = code_font(look);
    let cell = ui.font_system().measure(font, "M").max(1.0);
    let line_height = grid_line(font, ui.font_system().metrics(font));
    let scale = ui.scale_factor().max(1.0);

    ui.column()
        .w_fill()
        .h(panel_h)
        .mb(-hidden)
        .disabled(!open)
        .bg(palette.bg)
        .children(|ui| {
            // Draggable top resize handle over the 1px panel divider.
            let handle = ui
                .canvas(Sizing::FILL, 5)
                .aria_role(cpui::accesskit::Role::Splitter)
                .aria_label(t!("Resize terminal"))
                .paint(|p| {
                    let (w, _) = p.size();
                    p.rect(Rect::new(0.0, 0.0, w, 1.0), look.color(LINE));
                });
            if handle.hovered() || resize.dragging {
                ui.set_cursor(CursorIcon::ResizeVertical);
            }
            if handle.pressed()
                && !resize.dragging
                && let Some((_, py)) = ui.pointer()
            {
                resize = ResizeDrag {
                    dragging: true,
                    start_y: py,
                    start_h: panel_h,
                };
            }
            if resize.dragging {
                if ui.input().down {
                    if let Some((_, py)) = ui.pointer() {
                        let next_h = (resize.start_h + (resize.start_y - py)).clamp(min_h, max_h);
                        terminals.set_height(next_h);
                    }
                } else {
                    resize.dragging = false;
                }
            }

            draw_header(ui, look, terminals, conversation);
            ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
            ui.row().w_fill().h(look.spacing(6.)).children(|_| {});

            let area = ui
                .custom_area(GRID_TAG, Sizing::FILL, Sizing::FILL)
                .opaque()
                .ime()
                .keys(TERMINAL_KEYS)
                .track_pointer()
                .revision(terminals.revision())
                .aria_role(cpui::accesskit::Role::Terminal)
                .aria_label(t!("Terminal"))
                .response();

            if terminals.active_tab(conversation).is_none() {
                let line = ui.row().absolute().top(HEADER_H + 20.).left(PAD_X);
                line.right(PAD_X).gap(6).children(|ui| {
                    let message = if let Some(error) = &terminals.error {
                        super::widgets::symbol(ui, look, "exclamationmark.circle.fill", 14., FAULT);
                        error.as_str()
                    } else {
                        t!("Starting terminal…")
                    };
                    ink(ui, look, message, 13., Face::Regular, SOFT, false).w_fill();
                });
            }
            if !open {
                return;
            }
            if std::mem::take(&mut terminals.take_focus) {
                ui.focus(&area)
            }
            let rect = area.rect();
            if rect.w > 0.0 && rect.h > 0.0 {
                let (size, slack) = grid_size(rect, cell, line_height, scale);
                terminals.sync_size(conversation, size, slack, resize.dragging);
                let geom = GridGeometry {
                    area: rect,
                    cell,
                    line_height,
                };
                handle_grid_input(ui, terminals, conversation, &area, &geom, &mut action);
            }

            if let Some(tab) = terminals.active_tab(conversation)
                && (tab.ended.is_some() || terminals.crashed)
            {
                let msg = match (tab.ended, terminals.can_restart(tab)) {
                    (Some(TabEnd::Exited(code)), true) => {
                        t!(
                            "Process exited with code {code}. Press Enter to restart.",
                            code
                        )
                    }
                    (Some(TabEnd::Exited(code)), _) => t!("Process exited with code {code}.", code),
                    (_, true) => t!("Terminal disconnected. Press Enter to restart.").into(),
                    _ => t!("Terminal disconnected.").into(),
                };
                ui.row()
                    .w_fill()
                    .h(24)
                    .px(PAD_X)
                    .items_center()
                    .bg(look.color(MIST))
                    .children(|ui| {
                        caption(ui, look, &msg, 12., Face::Regular, SOFT).w_fill();
                    });
            }
            if terminals
                .find
                .as_ref()
                .zip(terminals.active_tab(conversation))
                .is_some_and(|(f, t)| f.tab == t.id)
            {
                draw_find_bar(ui, look, terminals, conversation, rect);
            }
            if terminals
                .pending_paste
                .as_ref()
                .is_some_and(|p| p.conversation == conversation)
            {
                draw_paste_confirm(ui, look, terminals, rect);
            }
        });

    ui.local_mut(
        ("term_resize", conversation),
        ResizeDrag::default,
        |state| {
            *state = resize;
        },
    );

    action
}

fn draw_header(
    ui: &mut Ui<'_>,
    look: &Look,
    terminals: &mut Terminals,
    conversation: Conversation,
) {
    let Some(group) = terminals.group(conversation) else {
        return;
    };
    let active = group.active_tab().map(|t| t.id);
    let reveal = ui.local_mut(
        ("visible_tab", conversation),
        || None,
        |last| std::mem::replace(last, active) != active,
    );
    let mut copy = false;
    let mut select_idx = None;
    let mut close_idx = None;
    let mut moved = None;
    let mut create_tab = false;
    let mut hide_panel = false;

    ui.row()
        .w_fill()
        .h(HEADER_H)
        .bg(look.color(MIST))
        .px(8)
        .gap(4)
        .items_center()
        .children(|ui| {
            let (_, strip) = ui
                .scroll()
                .flex_row()
                .w_fill()
                .min_w(0)
                .h_fill()
                .gap(4)
                .items_center()
                .children_with_response(|ui| {
                    for (i, tab) in group.tabs.iter().enumerate() {
                        let selected = i == group.active;
                        let label = tab.label();
                        ui.key(("term_tab", tab.id), |ui| {
                            let r = menu_item(ui, look, selected, 8.)
                                .h(26)
                                .w(Sizing::Fit)
                                .max_w(168)
                                .focus_within(|st| st.ring(1, look.color(ACCENT)))
                                .children(|ui| {
                                    let face = if selected {
                                        Face::Semibold
                                    } else {
                                        Face::Regular
                                    };
                                    let tone = if selected { INK } else { SOFT };
                                    let font = look.font(12., face, false);
                                    if label.len() > 12
                                        && ui.font_system().measure(font, label) > 152.
                                        && let Some((at, _)) = label.char_indices().rev().nth(9)
                                    {
                                        let (start, end) = label.split_at(at);
                                        ui.row().w(152).children(|ui| {
                                            caption(ui, look, start, 12., face, tone).w_fill();
                                            caption(ui, look, end, 12., face, tone);
                                        });
                                    } else {
                                        caption(ui, look, label, 12., face, tone);
                                    }
                                    overlay_action(ui, label, selected, 26.)
                                });
                            hint_label(ui, look, &r, label, "");
                            if reveal && selected {
                                ui.scroll_into_view(&r);
                            }
                            if r.clicked() {
                                select_idx = Some(i);
                            } else if r.middle_clicked() {
                                close_idx = Some(i);
                            }
                            let held = ui.drag_source(&r, || DraggedTab(tab.id));
                            if let Some((DraggedTab(tab), after)) =
                                landing(ui, look, &r, held, true)
                            {
                                moved = Some((tab, i + usize::from(after)));
                            }
                        });
                    }
                });
            if active.is_some() {
                copy = ui.row().size(32, 34).children(|ui| {
                    corner(
                        ui,
                        look,
                        strip.hovered(),
                        &[("doc.on.doc", t!("Copy terminal output"))],
                    )
                    .is_some()
                });
            }
            if icon_button(ui, look, "plus", t!("New terminal")).clicked() {
                create_tab = true;
            }
            if icon_button(ui, look, "chevron.down", t!("Hide terminal")).clicked() {
                hide_panel = true;
            }
        });

    if let Some(id) = ui.drag_payload().map(|tab: &DraggedTab| tab.0)
        && let Some(tab) = group.tabs.iter().find(|tab| tab.id == id)
    {
        ui.drag_preview(|ui| {
            caption(ui, look, tab.label(), 12., Face::Regular, INK);
        });
    }
    if copy {
        copy_output(ui, terminals, conversation);
    }
    if let Some((id, before)) = moved {
        terminals.move_tab(conversation, id, before);
    }
    if let Some(i) = select_idx {
        terminals.select_tab(conversation, i);
        terminals.take_focus = true;
    }
    if let Some(i) = close_idx {
        terminals.close_tab(conversation, i);
        terminals.take_focus = true;
    }
    if create_tab {
        let folder = terminals
            .group(conversation)
            .map(|g| g.folder.clone())
            .unwrap_or_default();
        terminals.new_tab(conversation, folder);
    }
    if hide_panel {
        terminals.hide();
    }
}

fn copy_output(ui: &mut Ui<'_>, terminals: &mut Terminals, conversation: Conversation) {
    let Some(tab) = terminals.active_tab_mut(conversation) else {
        return;
    };
    let selection = tab.selection;
    tab.select_all();
    if let Some(text) = terminals.request_copy(conversation) {
        ui.copy_text(text);
        if let Some(tab) = terminals.active_tab_mut(conversation) {
            tab.selection = selection;
        }
    } else if let Some(tab) = terminals.active_tab_mut(conversation) {
        tab.clear_after_copy = true;
    }
    terminals.bump();
}

fn draw_find_bar(
    ui: &mut Ui<'_>,
    look: &Look,
    terminals: &mut Terminals,
    conversation: Conversation,
    area: Rect,
) {
    if area.w <= 0.0 {
        return;
    }
    let width = 340.0_f32.min((area.w - 16.0).max(160.0));
    let left = (area.right() - width - 8.0).max(area.x + 8.0);
    let top = area.y + 4.0;
    let mut changed = false;
    let mut step = None;
    let mut close = false;

    ui.overlay(Place::At(left, top)).w(width).children(|ui| {
        ui.row()
            .w_fill()
            .h(38)
            .px(8)
            .gap(4)
            .items_center()
            .rounded(look.radius(8.0))
            .border(1, look.color(LINE))
            .bg(look.color(PAPER))
            .focus_within(|st| st.ring(1, look.color(ACCENT)))
            .shadow(12, 3, look.color(INK).alpha(0.12))
            .children(|ui| {
                if let Some(find) = &mut terminals.find {
                    let field = ui
                        .text_input(&mut find.query)
                        .small()
                        .unframed()
                        .placeholder(t!("Find"))
                        .aria_label(t!("Find in terminal"))
                        .w_fill()
                        .response();
                    if std::mem::take(&mut find.focus_input) {
                        ui.focus(&field);
                    }
                    if field.changed() {
                        changed = true;
                    }
                    if field.submitted() {
                        step = Some(!ui.input().shift);
                    }
                    if field.focused() && ui.take_key(Key::Escape) {
                        close = true;
                    }
                    let count = if find.query.is_empty() {
                        String::new()
                    } else if find.matches.is_empty() {
                        if find.needs_scan() || !find.loaded {
                            t!("Searching…")
                        } else {
                            t!("No match")
                        }
                        .into()
                    } else {
                        let cur = find.current.map_or(0, |i| i + 1);
                        format!("{cur}/{}", find.matches.len())
                    };
                    if !count.is_empty() {
                        crate::digits(ui, look, &count, 12., Face::Regular, SOFT);
                    }
                }
                if icon_button(ui, look, "chevron.up", t!("Previous match")).clicked() {
                    step = Some(true);
                }
                if icon_button(ui, look, "chevron.down", t!("Next match")).clicked() {
                    step = Some(false);
                }
                if icon_button(ui, look, "xmark", t!("Close find")).clicked() {
                    close = true;
                }
            });
    });

    if changed {
        if let Some(found) = terminals.find.as_ref().and_then(|f| f.current_match())
            && let Some(tab) = terminals.active_tab_mut(conversation)
            && tab.selection_range() == Some(found)
        {
            tab.selection = None;
        }
        terminals.find_changed(conversation);
    }
    if let Some(older) = step {
        terminals.find_step(conversation, older);
    }
    if close {
        terminals.close_find();
        terminals.take_focus = true;
    }
}

fn draw_paste_confirm(ui: &mut Ui<'_>, look: &Look, terminals: &mut Terminals, area: Rect) {
    let Some(lines) = terminals.pending_paste.as_ref().map(|p| p.lines) else {
        return;
    };
    let width = 260.0_f32.min((area.w - 16.0).max(180.0));
    let left = (area.x + (area.w - width) * 0.5).max(8.0);
    let top = (area.y + 8.0).max(8.0);
    let mut decision = None;

    ui.overlay(Place::At(left, top)).w(width).children(|ui| {
        ui.column()
            .w_fill()
            .p(10)
            .gap(8)
            .rounded(look.radius(10.0))
            .border(1, look.color(LINE))
            .bg(look.color(PAPER))
            .shadow(16, 4, Color::hex(0).alpha(0.16))
            .children(|ui| {
                let prompt = t!("Paste {lines} lines?", lines);
                caption(ui, look, &prompt, 13.0, Face::Medium, INK);
                caption(
                    ui,
                    look,
                    t!("Newlines may run commands immediately."),
                    11.5,
                    Face::Regular,
                    SOFT,
                );
                ui.row().w_fill().justify_end().gap(6).children(|ui| {
                    if ui.button(t!("Cancel")).ghost().small().clicked() || ui.take_key(Key::Escape)
                    {
                        decision = Some(false);
                    }
                    if ui.button(t!("Paste")).primary().small().clicked() {
                        decision = Some(true);
                    }
                });
            });
    });

    if let Some(accept) = decision {
        terminals.confirm_paste(accept);
        terminals.take_focus = true;
    }
}

fn grid_line(font: Font, metrics: Metrics) -> f32 {
    let natural = (metrics.ascent + metrics.descent).clamp(font.size, 1.55 * font.size);
    natural
        .ceil()
        .max((font.size * 1.22).ceil())
        .min(font.size * 2.1)
}

// Paints the terminal grid inside App::paint when tag == GRID_TAG and grants one frame credit.
pub fn paint(
    terminals: &mut Terminals,
    look: &Look,
    conversation: Conversation,
    frame: &mut Frame<'_>,
    rect: Rect,
) {
    let palette = TerminalPalette::from_look(look);
    frame.rect(rect, palette.bg);
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }

    let font = code_font(look);
    let cell = frame.measure(font, "M").max(1.0);
    let metrics = frame.metrics(font);
    let line_height = grid_line(font, metrics);
    let gf = GridFont {
        size: font.size,
        cell,
        line_height,
        metrics,
    };
    let geom = GridGeometry {
        area: rect,
        cell,
        line_height,
    };

    // The area on screen can be newer than the one the last frame measured.
    let (size, slack) = grid_size(rect, cell, line_height, frame.scale());
    if let Some(tab) = terminals.active_tab_mut(conversation) {
        tab.set_view_size(usize::from(size.rows), slack)
    }
    let Some(tab) = terminals.active_tab(conversation) else {
        return;
    };

    if let Some(error) = &terminals.error {
        let row = Rect::new(
            rect.x + PAD_X,
            rect.y + 4.0,
            rect.w - PAD_X * 2.0,
            line_height,
        );
        frame.text(font, (row.x, gf.baseline(row)), error, palette.error, rect);
        return;
    }

    let colors = Colors {
        p: &palette,
        reverse: tab.modes.has(Modes::REVERSE),
    };
    if colors.reverse {
        frame.rect(rect, colors.default_bg());
    }

    let grid = geom.grid_rect(tab);
    let view = geom.view_rect(tab);
    let (first, origin) = geom.origin(tab, frame.scale());
    let find = terminals.find.as_ref().filter(|f| f.tab == tab.id);
    let focused = terminals.grid_focused;
    let count = tab.grid_rows() as u64 + 2;
    let mut cursor_y = None;

    for (r, number) in tab.rows_from(first, count).into_iter().enumerate() {
        let y = origin + r as f32 * line_height;
        if y >= view.bottom() {
            break;
        }
        if number == tab.history.1 + u64::from(tab.cursor.row) {
            cursor_y = Some(y);
        }
        let Some(line) = tab.line(number) else {
            continue;
        };
        let row = Rect::new(grid.x, y, grid.w, line_height);
        let mut marks = Vec::new();
        if let Some((start, end)) = tab.selected_cols(number) {
            let selection = if focused {
                palette.selection
            } else {
                palette.selection_inactive
            };
            marks.push((start, end.min(usize::from(tab.size.cols)), selection));
        }
        if let Some(find) = find {
            let first_hit = find.matches.partition_point(|(_, end)| end.line < number);
            let here = find.matches[first_hit..]
                .iter()
                .take_while(|(start, _)| start.line <= number);
            for (i, &(start, end)) in (first_hit..).zip(here) {
                let from = if start.line == number { start.col } else { 0 };
                let to = if end.line == number {
                    end.col
                } else {
                    usize::from(tab.size.cols)
                };
                let color = if find.current == Some(i) {
                    palette.search_current
                } else {
                    palette.search_match
                };
                marks.push((from, to, color));
            }
        }
        let baseline = gf.baseline(row);
        draw_line(frame, &gf, &colors, line, row, baseline, &marks, view);

        if let Some(link) = terminals
            .link
            .as_ref()
            .filter(|l| l.tab == tab.id && l.line == number)
        {
            let under = Rect::new(
                grid.x + link.start as f32 * cell,
                baseline + 2.0,
                (link.end - link.start) as f32 * cell,
                1.0,
            );
            frame.rect_clipped(under, 0.0, palette.accent, view);
        }
    }

    // Thin scroll indicator when viewing scrollback.
    let (pos, limit) = tab.scroll_position();
    if limit > 0.0 && pos > 0.0 {
        let total = limit as f32 + tab.grid_rows() as f32;
        let thumb_h = ((tab.grid_rows() as f32 / total) * view.h).clamp(20.0, view.h);
        let frac = 1.0 - (pos / limit) as f32;
        let thumb_y = view.y + frac * (view.h - thumb_h);
        let thumb = Rect::new(rect.right() - 5.0, thumb_y, 3.0, thumb_h);
        frame.rect_clipped(thumb, 1.5, palette.muted.alpha(0.45), rect);
    }

    if tab.ended.is_none()
        && !terminals.crashed
        && let Some(y) = cursor_y
        && let Some(line) = tab.rows.get(usize::from(tab.cursor.row))
    {
        let x = grid.x + f32::from(tab.cursor.col) * cell;
        let at = Rect::new(
            x,
            y,
            cell * width_at(line, usize::from(tab.cursor.col)) as f32,
            line_height,
        );
        if focused && !terminals.preedit.is_empty() {
            draw_preedit(
                frame,
                &gf,
                &palette,
                &terminals.preedit,
                terminals.preedit_cursor.clone(),
                (x, y),
                view,
            );
        } else if tab.cursor.visible && tab.settle.is_none() {
            draw_cursor(frame, &gf, &colors, tab, at, focused, view);
        }
    }

    terminals.grant_credit(conversation);
}
