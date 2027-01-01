use super::import::{ROW, query_field, sheet};
use super::{
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Key, Ui};
use nimbeam_core::News;
use nimbeam_locale::{mark, t, tr};
use std::time::Duration;

const SEARCH_HEADING: f32 = 26.;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum SearchRow {
    Heading(&'static str, usize),
    Hit(&'static str, u64, usize),
}

pub(super) fn store<T: Default + 'static>(ui: &mut Ui<'_>, key: &str, value: T) {
    ui.local_mut(key, T::default, |slot| *slot = value);
}

fn hit_group(hit: &Hit) -> &'static str {
    if hit.prompt.is_some() {
        mark!("Prompts")
    } else if !hit.mark.is_empty() {
        mark!("Actions")
    } else if hit.excerpt.is_empty() {
        mark!("Threads")
    } else {
        mark!("In conversations")
    }
}

fn hit_height(hit: &Hit) -> f32 {
    if hit.excerpt.is_empty() {
        ROW
    } else {
        ROW + 20.
    }
}

fn has_heading(q: &Search, i: usize) -> bool {
    let prev = if i == 0 {
        q.hits.len().saturating_sub(1)
    } else {
        i - 1
    };
    !q.hits.is_empty() && hit_group(&q.hits[prev]) != hit_group(&q.hits[i])
}

/// Draws the search and prompt-jump palette over the window.
pub fn search_box(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let q = &s.timeline.search;
    sheet(ui, s, look, t!("Close search"), |ui, width, room| {
        search_field(ui, s, look, room);
        if q.hits.is_empty() && q.pending {
            return;
        }
        ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
        if q.hits.is_empty() {
            let msg = search_label(q, 0);
            ui.row()
                .w_fill()
                .h(46)
                .px(16)
                .items_center()
                .children(|ui| {
                    caption(ui, look, &msg, 13., Face::Regular, SOFT).w_fill();
                });
            return;
        }
        search_results(ui, s, look, width, room);
    });
}

fn search_keys(ui: &mut Ui<'_>, s: &State, q: &Search, room: f32) -> bool {
    let n = q.hits.len();
    if n == 0 {
        return false;
    }
    let i = q.selected.min(n - 1);
    let (at_start, at_end) = ui.local("search_caret", || (true, true));
    let mut hit = |id, key| pressed(ui, s, id) || ui.take_key(key);
    let next = if hit("menu_up", Key::Up) {
        Some(if i == 0 { n - 1 } else { i - 1 })
    } else if hit("menu_down", Key::Down) {
        Some((i + 1) % n)
    } else if hit("menu_page_up", Key::PageUp) {
        Some(search_page(q, room, false))
    } else if hit("menu_page_down", Key::PageDown) {
        Some(search_page(q, room, true))
    } else if at_start && hit("menu_first", Key::Home) {
        Some(0)
    } else if at_end && hit("menu_last", Key::End) {
        Some(n - 1)
    } else {
        None
    };
    if let Some(target) = next {
        s.send(Msg::Search(SearchMsg::Select(target, true)));
        return false;
    }
    let open = pressed(ui, s, "menu_open");
    if open {
        s.send(Msg::Search(SearchMsg::Visit));
    }
    open
}

fn search_field(ui: &mut Ui<'_>, s: &State, look: &Look, room: f32) {
    let q = &s.timeline.search;
    let visited = search_keys(ui, s, q, room);
    let hint = if q.prompts.is_some() {
        t!("Jump to prompt")
    } else {
        t!("Search threads and actions")
    };
    ui.row()
        .w_fill()
        .h(48)
        .px(14)
        .gap(8)
        .items_center()
        .children(|ui| {
            ui.row()
                .w(20)
                .center()
                .children(|ui| symbol(ui, look, "magnifyingglass", 15., SOFT));
            let mut own = q.field.clone();
            let r = query_field(ui, look, hint, &mut own);
            claim(ui, s, &r, Focus::Menu("query"));
            if own != q.field {
                s.send(Msg::Search(SearchMsg::Query(own)));
            }
            if !visited && !q.hits.is_empty() && r.submitted() {
                s.send(Msg::Search(SearchMsg::Visit));
            }
            let caret = match ui.text_selection(&r).map(|sel| sel.range()) {
                Some(range) if range.is_empty() => (range.start == 0, range.end == q.field.len()),
                Some(_) => (false, false),
                None => (q.field.is_empty(), true),
            };
            store(ui, "search_caret", caret);

            if pending_spinner(ui, q.pending) {
                spinner(ui, look, 12., SOFT, t!("Searching"));
            } else {
                ui.row().size(12, 12).children(|_| {});
            }
            if q.prompts.is_none() {
                ui.row().w(84).items_center().children(|ui| {
                    for (f, mark, label) in [
                        (Filter::Running, "play.fill", t!("Running")),
                        (Filter::Waiting, "pause.circle", t!("Waiting")),
                        (Filter::Failed, "exclamationmark.circle.fill", t!("Failed")),
                    ] {
                        if q.shown.contains(&f) {
                            let active = q.filters.contains(&f);
                            let r = toggle(
                                ui,
                                look,
                                mark,
                                label,
                                active,
                                if active { ACCENT } else { SOFT },
                            );
                            on(s, r, || Msg::Search(SearchMsg::Toggle(f)));
                        } else {
                            ui.row().size(28, 28).children(|_| {});
                        }
                    }
                });
            }
        });
}

pub(super) fn pending_spinner(ui: &mut Ui<'_>, pending: bool) -> bool {
    if !pending {
        store(ui, "search_pending_at", None::<Duration>);
        return false;
    }
    let now = ui.elapsed();
    let start = ui.local_mut(
        "search_pending_at",
        || None::<Duration>,
        |t| *t.get_or_insert(now),
    );
    let left = Duration::from_millis(150).saturating_sub(now.saturating_sub(start));
    if !left.is_zero() {
        ui.request_repaint_after(left);
        return false;
    }
    true
}

fn search_results(ui: &mut Ui<'_>, s: &State, look: &Look, width: f32, room: f32) {
    let q = &s.timeline.search;
    let mut entries = Vec::with_capacity(q.hits.len() + 4);
    for (i, hit) in q.hits.iter().enumerate() {
        let group = hit_group(hit);
        if has_heading(q, i) {
            entries.push((SearchRow::Heading(group, i), SEARCH_HEADING));
        }
        entries.push((SearchRow::Hit(group, hit.id, i), hit_height(hit)));
    }
    let list_h = entries
        .iter()
        .map(|(_, h)| *h)
        .sum::<f32>()
        .min(room)
        .max(ROW);
    let uniform = entries
        .first()
        .map(|(_, h)| *h)
        .filter(|&first| entries.iter().all(|(_, h)| (*h - first).abs() < 0.5));
    let pointer = ui.pointer();
    let moved = pointer.is_some() && pointer != ui.local("search_pointer", || None::<(f32, f32)>);
    store(ui, "search_pointer", pointer);

    ui.column().w_fill().p(6).children(|ui| {
        let base = ui.list(entries.len()).h(list_h);
        let sized = match uniform {
            Some(h) => base.row_height(h),
            None => base.estimated_row_height(38),
        };
        let list = sized
            .row_key(|k| entries[k].0)
            .show(|ui, k| match entries[k].0 {
                SearchRow::Heading(name, _) => {
                    ui.row()
                        .w_fill()
                        .h(SEARCH_HEADING)
                        .px(8)
                        .items_center()
                        .children(|ui| {
                            caption(ui, look, tr(name), 12., Face::Semibold, SOFT)
                                .w_fill()
                                .aria_role(cpui::accesskit::Role::Heading);
                        });
                }
                SearchRow::Hit(_, _, i) => search_row(ui, s, look, q, i, width, moved),
            });
        if q.reveal || ui.local("search_selected", || None::<usize>) != Some(q.selected) {
            if let Some(pos) = entries
                .iter()
                .position(|(e, _)| matches!(*e, SearchRow::Hit(_, _, i) if i == q.selected))
            {
                ui.scroll_to_row(&list, if q.selected == 0 { 0 } else { pos });
            }
            store(ui, "search_selected", Some(q.selected));
        }
    });
}

fn search_row(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    q: &Search,
    i: usize,
    width: f32,
    pointer_moved: bool,
) {
    let hit = &q.hits[i];
    let selected = q.selected == i;
    let ago = if hit.mark.is_empty() && hit.prompt.is_none() {
        thread_age(q.now_ms, hit.id)
    } else {
        String::new()
    };
    let h = hit_height(hit);
    let label = search_label(q, i);
    let font = look.font(12., Face::Regular, false);
    let measure = |text: &str| {
        if text.is_empty() {
            0.
        } else {
            ui.font_system().measure(font, text).ceil()
        }
    };
    let folder_w = 160.0_f32.min(measure(&hit.folder));
    let time_w = ui.font_system().measure(font.tabular_nums(), &ago).ceil();
    let used = if folder_w > 0. { folder_w + 8. } else { 0. }
        + if time_w > 0. { time_w + 8. } else { 0. }
        + if hit.news.is_some() { 24. } else { 0. };
    let room = (width - 56. - used).max(24.);
    let hover = look.color(look.chosen());
    let bg = hover.alpha(if selected { hover.a } else { 0. });

    let (_, row_r) = ui
        .column()
        .w_fill()
        .h(h)
        .px(8)
        .justify_center()
        .gap(2)
        .rounded(look.radius(8.))
        .bg(bg)
        .children_with_response(|ui| {
            ui.row()
                .w_fill()
                .h(20)
                .items_center()
                .gap(8)
                .children(|ui| {
                    if let Some(a) = hit.agent {
                        ui.row().w(20).center().children(|ui| {
                            face(ui, s, look, a, 16.);
                        });
                    } else {
                        menu_mark(ui, look, hit.mark, SOFT);
                    }
                    let found = if hit.excerpt.is_empty() {
                        hit.found
                    } else {
                        Match::default()
                    };
                    search_text(ui, look, &hit.title, found, room, 13., INK);
                    if let Some(news) = hit.news {
                        lead_mark(ui, |ui| super::thread_menu::news_mark(ui, look, news));
                    }
                    if folder_w > 0. {
                        caption(ui, look, &hit.folder, 12., Face::Regular, SOFT).w(folder_w);
                    }
                    if time_w > 0. {
                        digits(ui, look, &ago, 12., Face::Regular, SOFT).w(time_w);
                    }
                });
            if !hit.excerpt.is_empty() {
                ui.row()
                    .w_fill()
                    .h(18)
                    .pl(if hit.file { 0 } else { 28 })
                    .items_center()
                    .children(|ui| {
                        if hit.file {
                            ui.row()
                                .w(28)
                                .pl(4)
                                .children(|ui| symbol(ui, look, "doc", 11., SOFT));
                        }
                        search_text(
                            ui,
                            look,
                            &hit.excerpt,
                            hit.found,
                            (width - 56.).max(40.),
                            12.,
                            SOFT,
                        );
                    });
            }
            // Rows of the words before stay in view and take no clicks.
            if !q.waiting {
                let r = action(ui, &label, selected, h);
                on(s, r, || visit(hit))
            }
        });
    if pointer_moved && row_r.hovered() && !selected {
        s.send(Msg::Search(SearchMsg::Select(i, false)));
    }
}

fn search_text(
    ui: &mut Ui<'_>,
    look: &Look,
    text: &str,
    found: Match,
    room: f32,
    size: f32,
    tone: Tone,
) {
    let valid = found.end > found.start
        && found.end <= text.len()
        && text.is_char_boundary(found.start)
        && text.is_char_boundary(found.end);
    if !valid {
        caption(ui, look, text, size, Face::Regular, tone).w_fill();
        return;
    }
    let (before, word, after) = (
        &text[..found.start],
        &text[found.start..found.end],
        &text[found.end..],
    );
    let fonts = ui.font_system();
    let w = room.min(
        fonts
            .measure(look.font(size, Face::Semibold, false), word)
            .ceil(),
    );
    let bw = fonts
        .measure(look.font(size, Face::Regular, false), before)
        .ceil();
    let prior = (room - w).max(0.).min(bw);
    let row = ui.row().w_fill().items_center().overflow_hidden();
    row.children(|ui| {
        if prior > 0. {
            caption(ui, look, before, size, Face::Regular, tone).w(prior);
        }
        caption(ui, look, word, size, Face::Semibold, INK).w(w);
        if !after.is_empty() {
            caption(ui, look, after, size, Face::Regular, tone).w_fill();
        }
    });
}

fn search_page(q: &Search, room: f32, down: bool) -> usize {
    if q.hits.is_empty() {
        return 0;
    }
    let (mut i, mut left) = (q.selected.min(q.hits.len() - 1), room);
    while if down { i + 1 < q.hits.len() } else { i > 0 } {
        let next = if down { i + 1 } else { i - 1 };
        left -= hit_height(&q.hits[next]);
        if has_heading(q, if down { next } else { i }) {
            left -= SEARCH_HEADING;
        }
        if left < 0. {
            break;
        }
        i = next;
    }
    i
}

pub(super) fn thread_age(now: u64, id: u64) -> String {
    match now.saturating_sub(id) / 60_000 {
        0 => t!("now").into(),
        m if m < 60 => t!("{minutes}m", minutes = m),
        m if m < 1440 => t!("{hours}h", hours = m / 60),
        m => t!("{days}d", days = m / 1440),
    }
}

pub(super) fn search_news(news: Option<News>) -> (Tone, &'static str) {
    match news {
        Some(News::Asks) => (WAIT, t!("Waiting for an answer")),
        Some(News::Failed) => (FAULT, t!("Failed")),
        Some(News::Finished) => (DONE, t!("Finished")),
        Some(News::Ready) => (DONE, t!("Score ready")),
        Some(News::Limit) => (WAIT, t!("Stopped at the time limit")),
        Some(News::Unread | News::Repeats) => (ACCENT, t!("Unread")),
        None => (SOFT, ""),
    }
}

fn search_label(q: &Search, i: usize) -> String {
    if q.hits.is_empty() {
        return if q.prompts.is_some() && q.query.is_empty() {
            t!("No prompts").into()
        } else {
            t!("No results for “{query}”", query = q.field.trim())
        };
    }
    let hit = &q.hits[i];
    let mut parts: Vec<String> = vec![hit.title.clone()];
    parts.extend(hit.agent.map(|a| a.label().into()));
    if !hit.folder.is_empty() {
        parts.push(hit.folder.clone());
    }
    if hit.agent.is_some() && hit.prompt.is_none() {
        parts.push(thread_age(q.now_ms, hit.id));
    }
    let status = search_news(hit.news).1;
    if !status.is_empty() {
        parts.push(status.into());
    }
    if !hit.excerpt.is_empty() {
        parts.push(hit.excerpt.clone());
    }
    parts.push(tr(hit_group(hit)).into());
    parts.push(if q.hits.len() == 1 {
        t!("1 result").into()
    } else {
        t!("{at} of {n} results", at = i + 1, n = q.hits.len())
    });
    parts.join(", ")
}
