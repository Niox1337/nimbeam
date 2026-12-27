use super::{
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Color, Key, Place, Sizing, Ui};
use nimbeam_core::News;
use std::time::Duration;

const SEARCH_HEADING: f32 = 22.;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum SearchRow {
    Heading(&'static str, usize),
    Hit(&'static str, u64, usize),
}

fn store<T: Default + 'static>(ui: &mut Ui<'_>, key: &str, value: T) {
    ui.local_mut(key, T::default, |slot| *slot = value);
}

fn hit_group(hit: &Hit) -> &'static str {
    if hit.prompt.is_some() {
        "Prompts"
    } else if !hit.mark.is_empty() {
        "Actions"
    } else if hit.excerpt.is_empty() {
        "Threads"
    } else {
        "In conversations"
    }
}

fn hit_height(hit: &Hit) -> f32 {
    if hit.excerpt.is_empty() { 34. } else { 54. }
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
    let (win_w, win_h) = ui.window_size();
    let width = 600.0_f32.min(win_w - 48.).max(200.);
    let top = (win_h / 5.).round();
    let room = (420.0_f32.min(win_h - top - 24.) - 61.).max(46.);
    let left = ((win_w - width) / 2.).round().max(12.);
    let veil = if look.dark {
        look.color(PAPER).alpha(0.24)
    } else {
        look.color(INK).alpha(0.045)
    };
    let scrim = ui.overlay(Place::Fill).bg(veil).children(|ui| {
        ui.canvas(Sizing::FILL, Sizing::FILL)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label("Close search")
            .paint(|_| {})
    });
    if scrim.clicked() {
        s.send(Msg::Dismiss);
    }

    let alpha = arriving(ui);
    ui.overlay(Place::At(left, top)).w(width).children(|ui| {
        ui.column()
            .w_fill()
            .rounded(look.radius(14.))
            .border(1, look.color(LINE))
            .bg(look.color(PAPER))
            .shadow(32, 8, Color::hex(0).alpha(0.16))
            .opacity(alpha)
            .children(|ui| {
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
    });
    if ui.take_key(Key::Escape) {
        s.send(Msg::Dismiss);
    }
}

fn search_keys(ui: &mut Ui<'_>, s: &State, q: &Search, room: f32) -> bool {
    if ui.take_key(Key::Escape) {
        s.send(Msg::Dismiss);
    }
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
        "Jump to prompt"
    } else {
        "Search threads and actions"
    };
    ui.row()
        .w_fill()
        .h(48)
        .px(16)
        .gap(10)
        .items_center()
        .children(|ui| {
            ui.row()
                .w(20)
                .center()
                .children(|ui| symbol(ui, look, "magnifyingglass", 15., SOFT));
            let mut own = q.field.clone();
            let f = look.font(16., Face::Regular, false);
            let theme = cpui::Theme {
                font_size: f.size,
                control_height: 32.,
                ..ui.theme()
            };
            let r = ui.with_theme(theme, |ui| {
                ui.text_input(&mut own)
                    .unframed()
                    .placeholder(hint)
                    .aria_label(hint)
                    .w_fill()
                    .response()
            });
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
                spinner(ui, look, 12., SOFT, "Searching");
            } else {
                ui.row().size(12, 12).children(|_| {});
            }
            if q.prompts.is_none() {
                ui.row().w(84).items_center().children(|ui| {
                    for (f, mark, label) in [
                        (Filter::Running, "play.fill", "Running"),
                        (Filter::Waiting, "pause.circle", "Waiting"),
                        (Filter::Failed, "exclamationmark.circle.fill", "Failed"),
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

fn pending_spinner(ui: &mut Ui<'_>, pending: bool) -> bool {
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
        .max(34.);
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
                        .px(10)
                        .items_center()
                        .children(|ui| {
                            caption(ui, look, name, 11., Face::Medium, SOFT)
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
                let heading = pos > 0 && matches!(entries[pos - 1].0, SearchRow::Heading(..));
                ui.scroll_to_row(&list, if heading { pos - 1 } else { pos });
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
    let time_w = measure(&ago);
    let used = if folder_w > 0. { folder_w + 10. } else { 0. }
        + if time_w > 0. { time_w + 10. } else { 0. }
        + if hit.news.is_some() { 17. } else { 0. };
    let room = (width - 62. - used).max(24.);
    let hover = look.color(HOVER);
    let bg = hover.alpha(if selected { hover.a } else { 0. });

    let (_, row_r) = ui
        .column()
        .w_fill()
        .h(h)
        .px(10)
        .justify_center()
        .gap(2)
        .rounded(look.radius(8.))
        .bg(bg)
        .children_with_response(|ui| {
            let r = action(ui, &label, selected, h);
            on(s, r, || visit(hit));
            ui.row()
                .w_fill()
                .h(20)
                .items_center()
                .gap(10)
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
                    search_text(ui, look, &hit.title, found, room, 14., INK);
                    if let Some(news) = hit.news {
                        let (tone, _) = search_news(Some(news));
                        if news == News::Asks {
                            pulse(ui, look, tone, 7.)
                        } else {
                            dot(ui, look, tone, 7.)
                        }
                    }
                    if folder_w > 0. {
                        caption(ui, look, &hit.folder, 12., Face::Regular, SOFT).w(folder_w);
                    }
                    if time_w > 0. {
                        caption(ui, look, &ago, 12., Face::Regular, SOFT).w(time_w);
                    }
                });
            if !hit.excerpt.is_empty() {
                ui.row()
                    .w_fill()
                    .h(18)
                    .pl(30)
                    .items_center()
                    .children(|ui| {
                        search_text(
                            ui,
                            look,
                            &hit.excerpt,
                            hit.found,
                            (width - 62.).max(40.),
                            12.,
                            SOFT,
                        );
                    });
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

fn thread_age(now: u64, id: u64) -> String {
    match now.saturating_sub(id) / 60_000 {
        0 => "now".into(),
        m if m < 60 => format!("{m}m"),
        m if m < 1440 => format!("{}h", m / 60),
        m => format!("{}d", m / 1440),
    }
}

fn search_news(news: Option<News>) -> (Tone, &'static str) {
    match news {
        Some(News::Asks) => (WAIT, "Waiting for an answer"),
        Some(News::Failed) => (FAULT, "Failed"),
        Some(News::Finished) => (DONE, "Finished"),
        Some(News::Ready) => (DONE, "Score ready"),
        Some(News::Unread) => (ACCENT, "Unread"),
        None => (SOFT, ""),
    }
}

fn search_label(q: &Search, i: usize) -> String {
    if q.hits.is_empty() {
        return if q.prompts.is_some() && q.query.is_empty() {
            "No prompts".into()
        } else {
            format!("No results for “{}”", q.field.trim())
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
    parts.push(hit_group(hit).into());
    parts.push(if q.hits.len() == 1 {
        "1 result".into()
    } else {
        format!("{} of {} results", i + 1, q.hits.len())
    });
    parts.join(", ")
}
