use super::{
    search::search_box,
    theme::{Face, caption},
    thread_menu::{away_group, thread_buttons, thread_mark, thread_menu, thread_name, undo_pill},
    widgets::*,
};
use crate::*;
use cpui::{Key, Rect, Response, Ui};

const SIDEBAR_GAP: f32 = 2.;

#[derive(Clone, Copy)]
enum SidebarItem {
    Thread(usize),
    Folder(usize),
    Away(bool, usize),
    Pins,
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum SidebarKey {
    Pins,
    Folder(u64),
    Thread(u64),
    Away(bool),
}

#[derive(Clone, Copy)]
struct SidebarRow {
    item: SidebarItem,
    key: SidebarKey,
    separated: bool,
}

impl SidebarRow {
    fn focusable(self) -> bool {
        !matches!(self.item, SidebarItem::Pins)
    }
}

fn sidebar_items(s: &State) -> Vec<SidebarRow> {
    let (rows, waiting, pins, grouped) = thread_order(s);
    let mut list = Vec::with_capacity(s.stage.threads.len() + 8);
    let mut folded = false;
    for (k, &i) in rows.iter().enumerate() {
        let mut separated = false;
        if k == waiting {
            separated = k > 0;
            if pins > 0 {
                let item = SidebarItem::Pins;
                list.push(SidebarRow {
                    item,
                    key: SidebarKey::Pins,
                    separated,
                });
                separated = false;
            }
        }
        if k >= waiting + pins {
            if grouped {
                let path = s.stage.threads[i].home();
                if k == waiting + pins || path != s.stage.threads[rows[k - 1]].home() {
                    let key = SidebarKey::Folder(s.stage.threads[i].id);
                    list.push(SidebarRow {
                        item: SidebarItem::Folder(i),
                        key,
                        separated,
                    });
                    separated = false;
                    folded = s.settings.prefs.folded.iter().any(|p| p == path);
                }
                if folded {
                    continue;
                }
            } else if pins > 0 && k == waiting + pins {
                separated = true;
            }
        }
        let key = SidebarKey::Thread(s.stage.threads[i].id);
        list.push(SidebarRow {
            item: SidebarItem::Thread(i),
            key,
            separated,
        });
    }
    for snoozed in [true, false] {
        let away = away_rows(s, snoozed);
        if away.is_empty() {
            continue;
        }
        let item = SidebarItem::Away(snoozed, away.len());
        list.push(SidebarRow {
            item,
            key: SidebarKey::Away(snoozed),
            separated: false,
        });
        if snoozed && s.inbox.snoozed || !snoozed && s.inbox.settled {
            for i in away {
                let key = SidebarKey::Thread(s.stage.threads[i].id);
                list.push(SidebarRow {
                    item: SidebarItem::Thread(i),
                    key,
                    separated: false,
                });
            }
        }
    }
    list
}

/// Draws the thread sidebar with virtualized fixed-height rows and the footer.
pub fn sidebar(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let items = sidebar_items(s);
    let item_h = look.spacing(32.).max(30.);
    let row_h = item_h + SIDEBAR_GAP;
    let reveal_id = match s.focus {
        Some(Focus::Thread(id, _)) => Some(id),
        _ => s.timeline.reveal,
    };
    let mut pending_focus = ui.local("sidebar_pending_focus", || None::<SidebarKey>);
    let mut focused_row = None;
    let mut revealed_in_view = false;
    let mut menu_rect = None;

    ui.column()
        .w(s.sidebar_width())
        .h_fill()
        .bg(sidebar_paper(s, look))
        .p(10)
        .pt(13)
        .gap(8)
        .children(|ui| {
            sidebar_header(ui, s, look);
            let list = ui
                .list(items.len())
                .fill()
                .row_height(row_h)
                .row_key(|k| items[k].key)
                .show(|ui, k| {
                    let row = items[k];
                    ui.column()
                        .w_fill()
                        .h_fill()
                        .pb(SIDEBAR_GAP)
                        .children(|ui| {
                            if row.separated {
                                ui.row().w_fill().h(1).px(8).children(|ui| {
                                    ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
                                });
                            }
                            let inner_h = if row.separated { item_h - 1. } else { item_h };
                            let out = match row.item {
                                SidebarItem::Pins => {
                                    pins_heading(ui, look, inner_h);
                                    RowOutcome::default()
                                }
                                SidebarItem::Folder(i) => folder_row(
                                    ui,
                                    s,
                                    look,
                                    s.stage.threads[i].home(),
                                    row.key,
                                    inner_h,
                                ),
                                SidebarItem::Thread(i) => {
                                    let id = s.stage.threads[i].id;
                                    revealed_in_view |= reveal_id == Some(id);
                                    let out = thread_row(ui, s, look, i, row.key, inner_h);
                                    if s.timeline.menu == Some(id) {
                                        menu_rect = Some(out.rect);
                                    }
                                    out
                                }
                                SidebarItem::Away(snoozed, count) => {
                                    let (main, rect) =
                                        away_group(ui, s, look, snoozed, count, inner_h);
                                    RowOutcome {
                                        focused: main.is_some_and(|r| r.focused()),
                                        main,
                                        rect,
                                    }
                                }
                            };
                            if let Some(main) = out.main
                                && pending_focus == Some(row.key)
                            {
                                ui.focus(&main);
                                pending_focus = None;
                            }
                            if out.focused && s.timeline.renaming.is_none() {
                                focused_row = Some(k);
                            }
                        });
                });

            if list.hovered() && s.held.is_none() {
                s.send(Msg::HoldTimeline(true));
            } else if !list.hovered() && s.held.is_some() && s.timeline.menu.is_none() {
                s.send(Msg::HoldTimeline(false));
            }

            move_sidebar_focus(ui, s, &items, &list, focused_row, &mut pending_focus);
            ui.local_mut(
                "sidebar_pending_focus",
                || None::<SidebarKey>,
                |slot| {
                    *slot = pending_focus;
                },
            );

            if let Some(id) = reveal_id
                && !revealed_in_view
                && let Some(target) = thread_position(&items, s, id)
            {
                ui.scroll_to_row(&list, target);
            }
            if let Some(id) = s.timeline.menu {
                if menu_rect.is_none()
                    && let Some(target) = thread_position(&items, s, id)
                {
                    ui.scroll_to_row(&list, target);
                }
                thread_menu(ui, s, look, id, menu_rect);
            }
            sidebar_footer(ui, s, look);
        });
}

fn sidebar_header(ui: &mut Ui<'_>, s: &State, look: &Look) {
    ui.row()
        .w_fill()
        .items_center()
        .justify_end()
        .pr(2)
        .pb(6)
        .children(|ui| {
            let r = icon_button(ui, look, "magnifyingglass", "Search threads");
            on(s, r, || Msg::Timeline(TimelineMsg::Search));
            let r = icon_button(ui, look, "square.and.pencil", "New thread");
            on(s, r, || Msg::New);
        });
}

fn sidebar_footer(ui: &mut Ui<'_>, s: &State, look: &Look) {
    ui.row().w_fill().h(26).items_center().children(|ui| {
        let r = icon_button(ui, look, "gearshape", "Settings");
        on(s, r, || Msg::Preference(Preference::Show(s.page.section)));
        ui.spacer();
        if let Some(item) = s.inbox.undo {
            undo_pill(ui, s, look, item);
        }
    });
}

fn pins_heading(ui: &mut Ui<'_>, look: &Look, height: f32) {
    ui.row()
        .w_fill()
        .h(height)
        .px(8)
        .items_center()
        .children(|ui| {
            caption(ui, look, "Pinned", 12., Face::Medium, SOFT)
                .aria_role(cpui::accesskit::Role::Heading);
        });
}

fn move_sidebar_focus(
    ui: &mut Ui<'_>,
    s: &State,
    items: &[SidebarRow],
    list: &Response,
    focused_row: Option<usize>,
    pending_focus: &mut Option<SidebarKey>,
) {
    if let Some(k) = focused_row
        && s.timeline.renaming.is_none()
        && s.timeline.menu.is_none()
        && !s.timeline.search.open
    {
        let step = if ui.take_key(Key::Down) {
            1
        } else if ui.take_key(Key::Up) {
            -1
        } else {
            0
        };
        if step != 0
            && let Some(target) = adjacent_focusable(items, k, step)
        {
            *pending_focus = Some(items[target].key);
            ui.scroll_to_row(list, target);
            ui.request_repaint();
        }
    }
    if let Some(key) = *pending_focus {
        if let Some(target) = items.iter().position(|r| r.key == key) {
            ui.scroll_to_row(list, target);
        } else {
            *pending_focus = None;
        }
    }
}

/// Draws the search palette and fallback thread menu when the sidebar is hidden.
pub fn timeline_popup(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if s.timeline.search.open {
        search_box(ui, s, look);
        return;
    }
    if (s.timeline.hidden || s.in_settings)
        && let Some(id) = s.timeline.menu
    {
        thread_menu(ui, s, look, id, None);
    }
}

#[derive(Default)]
struct RowOutcome {
    main: Option<Response>,
    focused: bool,
    rect: Rect,
}

fn thread_position(items: &[SidebarRow], s: &State, id: u64) -> Option<usize> {
    items
        .iter()
        .position(|r| matches!(r.item, SidebarItem::Thread(i) if s.stage.threads[i].id == id))
}

fn adjacent_focusable(items: &[SidebarRow], from: usize, step: isize) -> Option<usize> {
    let mut i = from as isize + step;
    while i >= 0 && (i as usize) < items.len() {
        if items[i as usize].focusable() {
            return Some(i as usize);
        }
        i += step;
    }
    None
}

fn folder_row(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    path: &str,
    key: SidebarKey,
    height: f32,
) -> RowOutcome {
    let folded = s.settings.prefs.folded.iter().any(|p| p == path);
    let draft = s.has_draft(path);
    let name = folder_name(path);
    let click_label = if folded {
        format!("Expand {path}")
    } else {
        format!("Collapse {path}")
    };
    let prev_show = ui.local(("folder_show", key), || false);
    let mut main_r = None;
    let mut btn_focused = false;
    let (_, row_r) = menu_item(ui, look, false, 4.)
        .w_fill()
        .h(height)
        .gap(5)
        .children_with_response(|ui| {
            let r = action(ui, &click_label, false, height);
            on(s, r, || Msg::Timeline(TimelineMsg::Fold(path.to_owned())));
            let show = prev_show || r.focused();
            main_r = Some(r);
            let arrow = if folded {
                "chevron.right"
            } else {
                "chevron.down"
            };
            ui.row()
                .w(16)
                .center()
                .children(|ui| symbol(ui, look, arrow, 9., FAINT));
            caption(ui, look, name, 12., Face::Medium, SOFT).w_fill();
            ui.row().w(14).center().children(|ui| {
                if draft {
                    symbol(ui, look, "pencil", 11., FAINT);
                }
            });
            if show {
                let b = icon_button(ui, look, "plus", &format!("New thread in {name}"));
                btn_focused = b.focused();
                on(s, b, || Msg::Timeline(TimelineMsg::Start(path.to_owned())));
            } else {
                ui.row().size(28, 1).children(|_| {});
            }
        });
    let focused = main_r.is_some_and(|r| r.focused()) || btn_focused;
    let now_show = row_r.hovered() || focused;
    if now_show != prev_show {
        ui.local_mut(("folder_show", key), || false, |slot| *slot = now_show);
        ui.request_repaint();
    }
    RowOutcome {
        main: main_r,
        focused,
        rect: row_r.rect(),
    }
}

fn thread_row(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    i: usize,
    key: SidebarKey,
    height: f32,
) -> RowOutcome {
    let t = &s.stage.threads[i];
    let id = t.id;
    let on_row = s.current == Some(id);
    let busy = s.stage.busy(id);
    let when = s.inbox.labels.get(&id).map(String::as_str).unwrap_or("");
    let room = s.sidebar_width() - 20. - 12. - 72. - 24.;
    let two = ui
        .font_system()
        .measure(look.font(13., Face::Regular, false), &t.title)
        <= room
        && (when.is_empty()
            || ui
                .font_system()
                .measure(look.font(11., Face::Regular, false), when)
                <= room);
    let prev_show = ui.local(("thread_show", key), || false);
    let mut main_r = None;
    let mut btn_focused = false;

    let (_, row_r) = menu_item(ui, look, on_row, 0.)
        .w_fill()
        .h(height)
        .pl(8)
        .pr(4)
        .gap(8)
        .children_with_response(|ui| {
            if s.timeline.renaming == Some(id) {
                thread_name(ui, s, look, id);
                return;
            }
            let click_label = if when.is_empty() {
                t.title.clone()
            } else {
                format!("{}, wakes {when}", t.title)
            };
            let r = action(ui, &click_label, on_row, height);
            on(s, r, || Msg::Open(id));
            claim(ui, s, &r, Focus::Thread(id, false));
            if r.focused() && pressed(ui, s, "menu_expand") {
                s.send(Msg::Timeline(TimelineMsg::More(id)));
            }
            let show = prev_show || r.focused() || s.timeline.menu == Some(id);
            main_r = Some(r);

            if when.is_empty() {
                caption(ui, look, &t.title, 13., Face::Regular, INK).w_fill();
            } else {
                ui.column().w_fill().children(|ui| {
                    caption(ui, look, &t.title, 13., Face::Regular, INK)
                        .w_fill()
                        .line_height(16);
                    caption(ui, look, when, 11., Face::Regular, SOFT)
                        .w_fill()
                        .line_height(14);
                });
            }
            thread_mark(ui, s, look, id, busy, !t.cues.is_empty());
            btn_focused = thread_buttons(ui, s, look, i, show, two);
        });

    if row_r.secondary_clicked() || main_r.is_some_and(|r| r.secondary_clicked()) {
        s.send(Msg::Timeline(TimelineMsg::More(id)));
    }
    let focused = main_r.is_some_and(|r| r.focused()) || btn_focused;
    let now_show = row_r.hovered() || focused || s.timeline.menu == Some(id);
    if now_show != prev_show {
        ui.local_mut(("thread_show", key), || false, |slot| *slot = now_show);
        ui.request_repaint();
    }
    RowOutcome {
        main: main_r,
        focused,
        rect: row_r.rect(),
    }
}
