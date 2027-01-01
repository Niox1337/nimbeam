use super::{
    theme::caption,
    thread_menu::{mark_name, tab_menu, thread_mark, thread_name},
    widgets::*,
};
use crate::*;
use cpui::{Key, Response, Shortcut, Ui, Widget, accesskit::Role};
use nimbeam_core::Thread;
use nimbeam_locale::t;

const GAP: f32 = 3.;
const MIN_WIDTH: f32 = 120.;
const HEIGHT: f32 = 28.;
const EXTRA: f32 = 8. + 16. + 6. + 4. + 24. + 2.;

struct Dragged(u64);

fn fit(widths: &mut [f32], room: f32) {
    let room = room - GAP * widths.len().saturating_sub(1) as f32;
    if widths.iter().sum::<f32>() <= room {
        return;
    }
    let mut cap = room / widths.len() as f32;
    loop {
        let (sum, count) = widths
            .iter()
            .filter(|&&w| w < cap)
            .fold((0., 0), |(sum, count), w| (sum + w, count + 1));
        let next = (room - sum) / (widths.len() - count).max(1) as f32;
        if next <= cap || count == widths.len() {
            break;
        }
        cap = next
    }
    for w in widths {
        *w = w.min(cap.floor().max(MIN_WIDTH))
    }
}

pub(super) fn height(look: &Look) -> f32 {
    HEIGHT + 2. * look.spacing(5.)
}

pub(super) fn strip(ui: &mut Ui<'_>, s: &mut State, look: &Look) -> f32 {
    if !s.settings.prefs.thread_tabs {
        return 0.;
    }
    let visible = s.tabs.visible();
    let shown = slide(ui, "thread tabs", visible);
    let h = pixel(ui, height(look) * shown);
    if h == 0. {
        return 0.;
    }
    let mut hit = None;
    let (plus, strip) = ui
        .row()
        .w_fill()
        .h(h)
        .px(8)
        .gap(GAP)
        .items_center()
        .bg(look.color(MIST))
        .opacity(shown)
        .overflow_hidden()
        .disabled(!visible)
        .children_with_response(|ui| {
            let room = (look.page - 16. - GAP - 28.).max(1.);
            let theme = ui
                .theme()
                .with_motion_effect(cpui::MotionEffect::Feedback, false);
            ui.with_theme(theme, |ui| {
                ui.add(Strip {
                    s,
                    look,
                    room,
                    hit: &mut hit,
                })
                .aria_role(Role::TabList)
                .aria_label(t!("Threads"));
            });
            let plus = icon_button(ui, look, "plus", t!("New thread"));
            on(s, plus, || Msg::New);
            plus
        });
    s.tabs.reveal = false;
    if strip.secondary_clicked()
        && !plus.secondary_clicked()
        && let Some(at) = ui.pointer()
    {
        s.send(Msg::Tab(TabMsg::Menu(TabMenu { thread: hit, at })))
    }
    if let Some(target) = s.tabs.menu {
        tab_menu(ui, s, look, target)
    }
    h
}

struct Strip<'a> {
    s: &'a State,
    look: &'a Look,
    room: f32,
    hit: &'a mut Option<u64>,
}

impl Widget for Strip<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Self { s, look, room, hit } = self;
        let font = look.font(12., Face::Medium, false);
        let fonts = ui.font_system().clone();
        let ids = &s.tabs.ids;
        let n = ids.len();
        let thread = |ui: &mut Ui<'_>, id| {
            ui.local_mut(
                ("thread", id),
                || 0usize,
                |index| {
                    let threads = &s.stage.threads;
                    if threads.get(*index).is_none_or(|t| t.id != id) {
                        *index = s.stage.find(id)?;
                    }
                    Some(&threads[*index])
                },
            )
        };
        let natural = |ui: &mut Ui<'_>, t: &Thread| {
            ui.local((look.revision, &t.title), || {
                fonts.measure(font, &t.title).ceil() + EXTRA
            })
        };
        let over = ui.pointer().is_some_and(|(x, y)| {
            let (w, h) = ui.window_size();
            let sheet = s.shown_sheet(w, h);
            sheet.contains(x, y) && y < sheet.y + height(look)
        });
        let mut widths = ui.local_mut("widths", Vec::<f32>::new, std::mem::take);
        // Keep each cross in its old slot until the pointer leaves the strip.
        if !over || widths.len() <= n {
            widths.clear();
            widths.resize(n, MIN_WIDTH);
            if (MIN_WIDTH + GAP) * n as f32 <= room + GAP {
                for (&id, w) in ids.iter().zip(&mut widths) {
                    if let Some(t) = thread(ui, id) {
                        *w = natural(ui, t).clamp(MIN_WIDTH, 236.);
                    }
                }
                fit(&mut widths, room);
            }
        }
        let total = widths.iter().map(|w| w + GAP).sum::<f32>() - GAP;
        let used = widths[..n].iter().sum::<f32>() + GAP * n.saturating_sub(1) as f32;
        let width = ui
            .spring(("width", room.to_bits()), used.min(room))
            .min(room);
        let previous = ui.local("area", || None::<Response>);
        let offset = previous.map_or(0., |area| ui.scroll_offset(&area));
        let selected = s
            .current
            .and_then(|id| ids.iter().position(|&tab| tab == id));
        let position = (s.current, selected, room);
        let changed = ui.local_mut(
            "position",
            || None,
            |last| last.replace(position) != Some(position),
        );
        let target = match s.focus {
            Some(Focus::Tab(id)) => ids.iter().position(|&tab| tab == id),
            _ if changed || s.tabs.reveal => selected,
            _ => None,
        };
        let mut start = offset.min((total - width).max(0.));
        if let Some(i) = target {
            let left = widths[..i].iter().sum::<f32>() + GAP * i as f32;
            start = start.max(left + widths[i] - width).min(left);
        }
        let (_, area) = ui
            .scroll()
            .scrollbar(cpui::Scrollbar::Never)
            .flex_row()
            .w(width)
            .min_w(0)
            .h_fill()
            .gap(GAP)
            .items_center()
            .children_with_response(|ui| {
                let mut left = 0.;
                let mut drawn = 0.;
                for (i, &id) in ids.iter().enumerate() {
                    let w = widths[i];
                    let right = left + w;
                    if right > start
                        && left < start + width
                        && let Some(t) = thread(ui, id)
                    {
                        if left > drawn {
                            ui.row().size(left - drawn - GAP, 1).children(|_| {});
                        }
                        let x = ui.spring(("left", id, room.to_bits()), left) - left;
                        let x = pixel(ui, x);
                        let cut = natural(ui, t) > w;
                        ui.key(id, |ui| {
                            if s.timeline.in_tab && s.timeline.renaming == Some(id) {
                                ui.row()
                                    .w(w)
                                    .h(HEIGHT)
                                    .items_center()
                                    .children(|ui| thread_name(ui, s, look, id));
                            } else if tab(ui, s, look, t, i, (w, x), cut).secondary_clicked() {
                                *hit = Some(id)
                            }
                        });
                        drawn = right + GAP;
                    }
                    left = right + GAP;
                }
                if total > drawn {
                    ui.row().size(total - drawn, 1).children(|_| {});
                }
            });
        if start != offset {
            ui.set_scroll_offset(&area, start)
        }
        ui.local_mut("area", || None, |last| *last = Some(area));
        ui.local_mut("widths", Vec::new, |old| *old = widths);
        if let Some(id) = ui.drag_payload().map(|tab: &Dragged| tab.0)
            && let Some(i) = s.stage.find(id)
        {
            ui.drag_preview(|ui| {
                caption(ui, look, &s.stage.threads[i].title, 12., Face::Medium, INK).w(236.);
            });
        }
        area
    }
}

fn tab(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    t: &Thread,
    i: usize,
    (w, x): (f32, f32),
    cut: bool,
) -> Response {
    let id = t.id;
    let chosen = s.current == Some(id);
    let busy = s.stage.busy(id) || s.project.preparing(id);
    let cues = !t.cues.is_empty();
    let status = mark_name(s, id, busy, cues);
    let tone = if chosen { INK } else { SOFT };
    let alpha = arriving(ui);
    let (r, row) = menu_item(ui, look, chosen, 0.)
        .w(w)
        .h(HEIGHT)
        .pl(8)
        .pr(2)
        .offset(x, 0)
        .opacity(alpha)
        .focus_within(|st| st.ring(1, look.color(ACCENT)))
        .children_with_response(|ui| {
            face(ui, s, look, t.conductor, 16.);
            ui.row().w_fill().pl(6).pr(4).children(|ui| {
                caption(ui, look, &t.title, 12., Face::Medium, tone).w_fill();
            });
            let theme = cpui::Theme {
                control_height: HEIGHT,
                ..ui.theme()
            };
            let r = ui.row().absolute().inset(0).children(|ui| {
                ui.with_theme(theme, |ui| {
                    ui.button("")
                        .link()
                        .w_fill()
                        .aria_role(Role::Tab)
                        .aria_label(&t.title)
                        .aria_description(status)
                        .when(chosen, |b| b.aria_value(t!("selected")))
                        .response()
                })
            });
            let close = menu_item(ui, look, false, 0.)
                .size(24, 24)
                .center()
                .children(|ui| {
                    let close = action(ui, &t!("Close {thread}", thread = t.title), false, 24.);
                    if r.hovered()
                        || close.hovered()
                        || close.focused()
                        || chosen && status.is_empty()
                    {
                        symbol(ui, look, "xmark", 11., SOFT);
                    } else if !status.is_empty() {
                        thread_mark(ui, s, look, id, busy, cues)
                    }
                    close
                });
            hint_label(ui, look, &close, t!("Close tab"), "");
            if close.clicked() || close.middle_clicked() || r.middle_clicked() {
                s.send(Msg::Tab(TabMsg::Close(id, CloseTabs::One)))
            } else if r.clicked() && !chosen {
                s.send(Msg::Open(id))
            }
            let held = ui.drag_source(&r, || Dragged(id));
            if let Some((Dragged(tab), after)) = landing(ui, look, &r, held, true) {
                s.send(Msg::Tab(TabMsg::Move(tab, i + usize::from(after))))
            }
            r
        });
    if cut {
        hint_label(ui, look, &r, &t.title, "");
    }
    if r.focused()
        && (ui.take_key(Key::Down) || ui.shortcut_pressed(Shortcut::new(Key::F10).shift()))
    {
        let rect = row.rect();
        s.send(Msg::Tab(TabMsg::Menu(TabMenu {
            thread: Some(id),
            at: (rect.x, rect.y + rect.h),
        })))
    }
    if r.focused() {
        for (key, forward) in [(Key::Left, false), (Key::Right, true)] {
            if ui.shortcut_pressed(Shortcut::new(key).shift()) {
                s.send(Msg::Tab(TabMsg::Move(
                    id,
                    if forward { i + 2 } else { i.saturating_sub(1) },
                )))
            } else if ui.take_key(key)
                && let Some(next) = s.tabs.neighbour(Some(id), forward)
            {
                s.send(Msg::Open(next));
                s.send(Msg::MoveFocus(Focus::Tab(next)))
            }
        }
    }
    claim(ui, s, &r, Focus::Tab(id));
    row
}

#[test]
fn the_last_tab_can_be_reached_and_closed_after_the_thread_list_changes() {
    let mut s = shots::sample();
    s.tabs.ids.push(5);
    for id in 10..30 {
        s.stage
            .restore(Thread::new(id, format!("Thread {id}"), s.setup.clone()));
        s.tabs.ids.push(id);
    }
    s.current = Some(10);
    let mut h = shots::window_of(s, 900., 600.);
    assert!(h.find(Role::Tab, "Thread 29").is_none());
    h.app.s.update(Msg::Open(29));
    h.frame();
    h.scroll_at((600., 70.), -9000., 0.);
    h.frame();
    assert!(h.find(Role::Tab, "Thread 29").is_none());
    h.click(Role::Button, "Thread 29");
    h.frame();
    assert_eq!(h.get(Role::Tab, "Thread 29").rect().w, MIN_WIDTH);
    h.resize(3000, 600);
    h.settle();
    h.resize(760, 600);
    h.frame();
    assert_eq!(h.get(Role::Tab, "Thread 29").rect().w, MIN_WIDTH);
    h.app
        .s
        .stage
        .restore(Thread::new(30, "Other", h.app.s.setup.clone()));
    h.frame();
    h.click(Role::Button, "Close Thread 29");
    h.frame();
    assert_eq!(h.app.s.current, Some(28));
    assert!(!h.app.s.tabs.ids.contains(&29));
}
