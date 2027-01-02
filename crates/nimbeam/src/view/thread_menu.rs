use super::{
    search::search_news,
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Key, Rect, Response, Ui};
use nimbeam_core::{DAY_MS, HOUR_MS, News, Place};
use nimbeam_locale::t;

const DELETE_WIDTH: f32 = 360.;
const EVENING_MS: u64 = 18 * HOUR_MS;

/// Inline rename field for a thread in the sidebar or tab strip.
pub fn thread_name(ui: &mut Ui<'_>, s: &State, look: &Look, id: u64) {
    ui.row()
        .w_fill()
        .h(26)
        .px(6)
        .items_center()
        .rounded(look.radius(6.))
        .bg(look.color(PAPER))
        .border(1, look.color(LINE))
        .focus_within(|s| s.ring(1, look.color(ACCENT)))
        .children(|ui| {
            let r = field(ui, look, t!("Thread title"), &s.timeline.field, |text| {
                s.send(Msg::Timeline(TimelineMsg::Edit(text)));
            });
            if s.timeline.reveal == Some(id)
                || s.focus == Some(Focus::Thread(id, true))
                || s.timeline.in_tab && s.focus == Some(Focus::Tab(id))
            {
                ui.focus(&r)
            }
            if r.focused() {
                if r.submitted() || pressed(ui, s, "field_confirm") {
                    s.send(Msg::Timeline(TimelineMsg::Save));
                } else if ui.take_key(Key::Escape) {
                    s.send(Msg::Dismiss);
                }
            }
        });
}

/// Context menu for a thread, including snooze times and deletion confirmation.
pub fn thread_menu(ui: &mut Ui<'_>, s: &State, look: &Look, id: u64, anchor: Option<Rect>) {
    let Some(i) = s.stage.find(id) else { return };
    let (win_w, win_h) = ui.window_size();
    let width = if s.timeline.confirm {
        DELETE_WIDTH
    } else {
        super::menus::CHOICE_W
    };
    let (left, edge, up) = match anchor {
        Some(r) => {
            let up = r.y > win_h / 2.;
            let height = 10. * MENU_H + 2. * MENU_PAD;
            let edge = if up {
                (r.y + r.h).max(MENU_TOP + height)
            } else {
                r.y.min(win_h - height - 12.)
            };
            (r.x + r.w + 8., edge, up)
        }
        None => ((win_w - width) / 2., MENU_TOP, false),
    };
    menu(ui, s, |ui| {
        popup(ui, look, left, edge, width, up, |ui| {
            let busy = thread_busy(s, id);
            if s.timeline.times {
                snooze_choices(ui, s, look);
                return;
            }
            if s.timeline.confirm {
                confirm_delete(ui, s, look, &s.stage.threads[i], busy);
                return;
            }
            pin_action(ui, s, look, &s.stage.threads[i]);
            let place = s.stage.threads[i].inbox.place;
            if matches!(place, Place::Snoozed(_)) {
                thread_action(ui, s, look, ActionRow::new("clock", t!("Wake")), || {
                    Msg::Inbox(InboxMsg::Wake(id))
                });
            } else {
                if matches!(place, Place::Settled(_)) {
                    thread_action(
                        ui,
                        s,
                        look,
                        ActionRow::new("arrow.uturn.backward", t!("Reopen")),
                        || Msg::Inbox(InboxMsg::Reopen(id)),
                    );
                } else {
                    let keys = shortcut(s, "Settle");
                    let row = ActionRow::new("checkmark", t!("Settle"))
                        .disabled(!can_settle(s, id))
                        .hint(&keys);
                    thread_action(ui, s, look, row, || Msg::Inbox(InboxMsg::Settle(id)));
                }
                let keys = shortcut(s, "Snooze");
                let row = ActionRow::new("clock", t!("Snooze"))
                    .disabled(s.stage.question(id).is_some())
                    .hint(&keys);
                let snooze_r = thread_action(ui, s, look, row, || Msg::Inbox(InboxMsg::Times));
                if snooze_r.is_some_and(|r| r.focused()) && pressed(ui, s, "menu_expand") {
                    s.send(Msg::Inbox(InboxMsg::Times));
                }
            }
            thread_actions(ui, s, look, &s.stage.threads[i]);
            let apart = ActionRow::new("square.on.square", t!("Fork into own copy"))
                .disabled(s.stage.threads[i].entry_count() == 0 || s.git.busy());
            thread_action(ui, s, look, apart, || Msg::ForkApart(id));
            thread_action(
                ui,
                s,
                look,
                ActionRow::new("square.and.arrow.down", t!("Export")),
                || Msg::Timeline(TimelineMsg::Export),
            );
            archive_action(ui, s, look, id, busy);
            thread_action(
                ui,
                s,
                look,
                ActionRow::new("trash", t!("Delete")).disabled(busy),
                || Msg::Timeline(TimelineMsg::Delete),
            );
        });
    })
}

fn pin_action(ui: &mut Ui<'_>, s: &State, look: &Look, thread: &nimbeam_core::Thread) {
    let pin = thread.pinned;
    let r = thread_action(
        ui,
        s,
        look,
        ActionRow::new(
            if pin { "pin.slash" } else { "pin" },
            if pin { t!("Unpin") } else { t!("Pin") },
        ),
        || Msg::Timeline(TimelineMsg::Pin),
    );
    if let Some(r) = r {
        claim(ui, s, &r, Focus::Menu("pin"));
    }
}

fn thread_actions(ui: &mut Ui<'_>, s: &State, look: &Look, thread: &nimbeam_core::Thread) {
    let id = thread.id;
    thread_action(ui, s, look, ActionRow::new("pencil", t!("Rename")), || {
        Msg::Timeline(TimelineMsg::Rename)
    });
    thread_action(
        ui,
        s,
        look,
        ActionRow::new("circle", t!("Mark as unread")).disabled(s.unread.contains_key(&id)),
        || Msg::Inbox(InboxMsg::Unread(id)),
    );
    if s.asks_in_words(id) {
        let row = ActionRow::new(WAITING_ICON, t!("Needs no answer"));
        thread_action(ui, s, look, row, || Msg::Inbox(InboxMsg::Answered(id)));
    }
    let fork =
        ActionRow::new("arrow.triangle.branch", t!("Fork")).disabled(thread.entry_count() == 0);
    thread_action(ui, s, look, fork, || Msg::Fork(id, None));
}

fn thread_busy(s: &State, id: u64) -> bool {
    s.stage.busy(id) || s.git.thread == Some(id)
}

fn archive_action(ui: &mut Ui<'_>, s: &State, look: &Look, id: u64, busy: bool) {
    let keys = shortcut(s, "Archive thread");
    let archive = ActionRow::new("archivebox", t!("Archive"))
        .disabled(busy)
        .hint(&keys);
    thread_action(ui, s, look, archive, || Msg::Archive(id));
}

pub(super) fn tab_menu(ui: &mut Ui<'_>, s: &State, look: &Look, target: TabMenu) {
    let (x, y) = target.at;
    menu(ui, s, |ui| {
        popup(ui, look, x, y, super::menus::CHOICE_W, false, |ui| {
            let reopen = |ui: &mut Ui<'_>| {
                let msg = command(s, "reopen_tab");
                let keys = shortcut(s, "Reopen closed tab");
                let row = ActionRow::new("arrow.uturn.backward", t!("Reopen closed tab"))
                    .hint(&keys)
                    .disabled(msg.is_none());
                thread_action(ui, s, look, row, || msg.unwrap())
            };
            let Some(id) = target.thread else {
                let first = reopen(ui);
                let close = s.tabs.ids.first().and_then(|&id| {
                    let row = ActionRow::new("xmark", t!("Close all"));
                    thread_action(ui, s, look, row, || {
                        Msg::Tab(TabMsg::Close(id, CloseTabs::All))
                    })
                });
                let row = ActionRow::new("square.and.pencil", t!("New thread"));
                let new = thread_action(ui, s, look, row, || Msg::New);
                if let Some(r) = first.or(close).or(new) {
                    claim(ui, s, &r, Focus::Menu("tabs"));
                }
                menu_rule(ui, look);
                let row = ActionRow::new("eye.slash", t!("Hide tabs"));
                thread_action(ui, s, look, row, || Msg::Preference(Preference::ThreadTabs));
                return;
            };
            let Some(i) = s.stage.find(id) else { return };
            let thread = &s.stage.threads[i];
            let close = shortcut(s, "Close tab");
            for (label, which, hint) in [
                (t!("Close"), CloseTabs::One, close.as_str()),
                (t!("Close others"), CloseTabs::Others, ""),
                (t!("Close to the left"), CloseTabs::Left, ""),
                (t!("Close to the right"), CloseTabs::Right, ""),
                (t!("Close finished"), CloseTabs::Finished, ""),
                (t!("Close all"), CloseTabs::All, ""),
            ] {
                let row = ActionRow::new("xmark", label)
                    .hint(hint)
                    .disabled(s.tabs_to_close(id, which).next().is_none());
                let r = thread_action(ui, s, look, row, || Msg::Tab(TabMsg::Close(id, which)));
                if matches!(which, CloseTabs::One)
                    && let Some(r) = r
                {
                    claim(ui, s, &r, Focus::Menu("tabs"));
                }
            }
            menu_rule(ui, look);
            reopen(ui);
            menu_rule(ui, look);
            pin_action(ui, s, look, thread);
            thread_actions(ui, s, look, thread);
            menu_rule(ui, look);
            let path = thread.home();
            let label = t!(
                "New thread in {name}",
                name = project_name(&s.settings, path)
            );
            thread_action(
                ui,
                s,
                look,
                ActionRow::new("square.and.pencil", &label),
                || Msg::Timeline(TimelineMsg::Start(path.to_owned())),
            );
            thread_action(
                ui,
                s,
                look,
                ActionRow::new("sidebar.left", t!("Show in sidebar")),
                || Msg::Tab(TabMsg::Show(id)),
            );
            menu_rule(ui, look);
            archive_action(ui, s, look, id, thread_busy(s, id));
        });
    })
}

fn snooze_choices(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let r = thread_action(
        ui,
        s,
        look,
        ActionRow::new("clock", t!("In 1 hour")),
        || Msg::Inbox(InboxMsg::Snooze(Snooze::Hour)),
    );
    if let Some(r) = r {
        claim(ui, s, &r, Focus::Menu("hour"));
    }
    let evening =
        ActionRow::new("clock", t!("This evening")).disabled(s.cue.local % DAY_MS >= EVENING_MS);
    thread_action(ui, s, look, evening, || {
        Msg::Inbox(InboxMsg::Snooze(Snooze::Evening))
    });
    thread_action(ui, s, look, ActionRow::new("clock", t!("Tomorrow")), || {
        Msg::Inbox(InboxMsg::Snooze(Snooze::Tomorrow))
    });
    thread_action(
        ui,
        s,
        look,
        ActionRow::new("clock", t!("Next week")),
        || Msg::Inbox(InboxMsg::Snooze(Snooze::Week)),
    );
}

fn confirm_delete(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    thread: &nimbeam_core::Thread,
    busy: bool,
) {
    let mut title = t!("Delete “{name}”?", name = thread.title);
    if s.has_thread_edits(thread.id) {
        title.push(' ');
        title.push_str(t!("An edit in the review is not saved."))
    }
    ui.row().w_fill().p(8).children(|ui| {
        super::theme::ink(ui, look, &title, 14., Face::Semibold, INK, false)
            .w(DELETE_WIDTH - 16.)
            .aria_role(cpui::accesskit::Role::Heading);
    });
    let r = thread_action(ui, s, look, ActionRow::new("xmark", t!("Cancel")), || {
        Msg::Dismiss
    });
    if let Some(r) = r {
        claim(ui, s, &r, Focus::Menu("cancel"));
    }
    thread_action(
        ui,
        s,
        look,
        ActionRow::new("trash", t!("Delete permanently")).disabled(busy),
        || Msg::Timeline(TimelineMsg::Confirm),
    );
}

struct ActionRow<'a> {
    mark: &'a str,
    label: &'a str,
    disabled: bool,
    hint: &'a str,
}

impl<'a> ActionRow<'a> {
    fn new(mark: &'a str, label: &'a str) -> Self {
        Self {
            mark,
            label,
            disabled: false,
            hint: "",
        }
    }
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }
}

fn thread_action(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    row: ActionRow<'_>,
    msg: impl FnOnce() -> Msg,
) -> Option<Response> {
    let tone = if row.disabled {
        FAINT
    } else if row.mark == "trash" {
        FAULT
    } else {
        INK
    };
    let mark_tone = if row.mark == "trash" { tone } else { SOFT };
    if row.disabled {
        ui.row()
            .w_fill()
            .h(MENU_H)
            .px(8)
            .gap(8)
            .items_center()
            .children(|ui| {
                menu_mark(ui, look, row.mark, mark_tone);
                menu_text(ui, look, row.label, tone, Face::Regular);
                if !row.hint.is_empty() {
                    caption(ui, look, row.hint, 12., Face::Regular, FAINT);
                }
            });
        return None;
    }
    let r = menu_row(ui, look, false).children(|ui| {
        menu_mark(ui, look, row.mark, mark_tone);
        menu_text(ui, look, row.label, tone, Face::Regular);
        if !row.hint.is_empty() {
            caption(ui, look, row.hint, 12., Face::Regular, FAINT);
        }
        action(ui, row.label, false, MENU_H)
    });
    if s.timeline.confirm && row.mark == "trash" {
        on_single(s, r, msg);
    } else {
        on(s, r, msg);
    }
    Some(r)
}

/// The news of a thread, only an open question while it runs.
fn shown_news(s: &State, id: u64, busy: bool) -> Option<News> {
    news_for(s, id).filter(|&news| !busy || news == News::Asks)
}

/// Names the status mark of a thread row, empty when the row has none.
pub(super) fn mark_name(s: &State, id: u64, busy: bool, has_cues: bool) -> &'static str {
    match shown_news(s, id, busy) {
        None if busy => t!("Working"),
        None if has_cues => t!("Cue set"),
        news => search_news(news).1,
    }
}

/// Draws the status mark (unread, asking, failed, busy, or cued) on a thread row.
pub(super) fn thread_mark(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    id: u64,
    busy: bool,
    has_cues: bool,
) {
    if let Some(news) = shown_news(s, id, busy) {
        news_mark(ui, look, news);
    } else if busy {
        pulse(ui, look, ACCENT, 6.);
    } else if has_cues {
        symbol(ui, look, "clock", 10., FAINT);
    }
}

/// The icon of the threads that wait for an answer.
pub(super) const WAITING_ICON: &str = "text.bubble";

pub(super) fn news_mark(ui: &mut Ui<'_>, look: &Look, news: News) {
    let (tone, _) = search_news(Some(news));
    if news == News::Asks {
        halo(ui, look, tone)
    } else {
        dot(ui, look, tone, 6.)
    }
}

/// Draws the action buttons at the end of a thread row.
pub(super) fn thread_buttons(ui: &mut Ui<'_>, s: &State, look: &Look, i: usize, two: bool) -> bool {
    let t = &s.stage.threads[i];
    let id = t.id;
    let more = t.inbox.place == Place::Active && !can_settle(s, id);
    let mut focused = false;
    if two && !more {
        let r = icon_button(ui, look, "ellipsis", t!("More"));
        focused |= r.focused();
        on(s, r, || Msg::Timeline(TimelineMsg::More(id)));
    }
    let (icon, label, msg) = match t.inbox.place {
        Place::Settled(_) => (
            "arrow.uturn.backward",
            t!("Reopen"),
            Msg::Inbox(InboxMsg::Reopen(id)),
        ),
        Place::Snoozed(_) => ("clock", t!("Wake"), Msg::Inbox(InboxMsg::Wake(id))),
        Place::Active if more => ("ellipsis", t!("More"), Msg::Timeline(TimelineMsg::More(id))),
        Place::Active => ("checkmark", t!("Settle"), Msg::Inbox(InboxMsg::Settle(id))),
    };
    let r = icon_button(ui, look, icon, label);
    on(s, r, || msg);
    focused || r.focused()
}

/// Draws a collapsible Snoozed or Settled group row in the sidebar.
pub(super) fn away_group(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    snoozed: bool,
    count: usize,
    height: f32,
) -> (Option<Response>, Rect) {
    let expanded = if snoozed {
        s.inbox.snoozed
    } else {
        s.inbox.settled
    };
    let name = if snoozed {
        t!("Snoozed")
    } else {
        t!("Settled")
    };
    let click_label = match (snoozed, expanded) {
        (true, true) => t!("Collapse Snoozed, {count}", count),
        (true, false) => t!("Expand Snoozed, {count}", count),
        (false, true) => t!("Collapse Settled, {count}", count),
        (false, false) => t!("Expand Settled, {count}", count),
    };
    let mut main_r = None;
    let (_, row_r) = menu_item(ui, look, false, 8.)
        .w_fill()
        .h(height)
        .gap(8)
        .children_with_response(|ui| {
            let r = action(ui, &click_label, false, height);
            on(s, r, || {
                Msg::Inbox(if snoozed {
                    InboxMsg::Snoozed
                } else {
                    InboxMsg::Settled
                })
            });
            main_r = Some(r);
            let arrow = if expanded {
                "chevron.down"
            } else {
                "chevron.right"
            };
            ui.row()
                .w(16)
                .center()
                .children(|ui| symbol(ui, look, arrow, 9., FAINT));
            caption(ui, look, name, 13., Face::Medium, SOFT).w_fill();
            lead_mark(ui, |ui| {
                digits(ui, look, &count.to_string(), 12., Face::Regular, SOFT);
            });
        });
    (main_r, row_r.rect())
}

/// Draws the timed undo pill in the sidebar footer.
pub(super) fn undo_pill(ui: &mut Ui<'_>, s: &State, look: &Look, item: Undo) {
    let label = match item.action {
        PutAway::Settled => t!("Settled"),
        PutAway::Snoozed => t!("Snoozed"),
        PutAway::Archived => t!("Archived"),
        PutAway::Unpinned => t!("Unpinned"),
    };
    let alpha = arriving(ui);
    surface(ui.row(), look, 13., alpha)
        .h(26)
        .pl(10)
        .pr(4)
        .gap(6)
        .items_center()
        .children(|ui| {
            caption(ui, look, label, 12., Face::Regular, SOFT);
            let r = menu_item(ui, look, false, 6.).h(22).children(|ui| {
                caption(ui, look, t!("Undo"), 12., Face::Medium, ACCENT);
                action(ui, t!("Undo"), false, 22.)
            });
            on(s, r, || Msg::Inbox(InboxMsg::Undo));
        });
}
