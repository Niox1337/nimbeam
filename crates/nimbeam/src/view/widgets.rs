pub use super::icons::{baton, common_symbol, symbol, symbol_box, symbol_in};
pub use super::logos::{LOGO, agent_mark};
use super::palettes::*;
use super::theme::{CLOSE, Face, Look, PANEL, QUICK, caption, ease_out};
use cpui::{Align, Color, Container, Edges, Key, Place, Rect, Response, Side, Sizing, Ui};
use nimbeam_locale::t;
use std::time::Duration;

pub(super) const SQUARE_W: f32 = 28.;
pub(super) const SQUARE_H: f32 = 26.;
pub(super) const BUTTON_ICON: f32 = 15.;
pub const MENU_H: f32 = 30.;
pub const MENU_TOP: f32 = if cfg!(target_os = "macos") { 44. } else { 56. };
pub const MENU_PAD: f32 = 4.;
pub const RULE_H: f32 = 2. * MENU_PAD + 1.;
pub const HINT_NS: u64 = 450000000;

pub fn column_pad(look: &Look, top: f32, bottom: f32, width: f32) -> Edges {
    let width = if width > 0. { width } else { look.column };
    let margin = ((look.page - width) / 2.).max(24.);
    Edges {
        left: margin.ceil(),
        right: margin.floor(),
        top,
        bottom,
    }
}
/// Marks the edge of the widget of `at` where a dragged value would land, in a row or a column of
/// widgets. Returns the value once it is dropped, and whether it goes after the widget.
pub fn landing<T: 'static>(
    ui: &mut Ui<'_>,
    look: &Look,
    at: &Response,
    held: bool,
    row: bool,
) -> Option<(T, bool)> {
    let mut target = ui.drop_target::<T>(at);
    let (x, y) = target.pointer_relative()?;
    let after = if row { x >= 0.5 } else { y >= 0.5 };
    if let Some(value) = target.drop() {
        return Some((value, after));
    }
    if !held {
        let line = ui.row().absolute().bg(look.color(ACCENT));
        let line = match (row, after) {
            (true, false) => line.left(0).top(0).bottom(0).w(1),
            (true, true) => line.right(0).top(0).bottom(0).w(1),
            (false, false) => line.top(0).left(0).right(0).h(1),
            (false, true) => line.bottom(0).left(0).right(0).h(1),
        };
        line.children(|_| {})
    }
    None
}
pub(super) fn disc(ui: &mut Ui<'_>, color: Color, size: f32) {
    ui.canvas(size, size)
        .pointer_events_none()
        .paint(|p| p.rounded(Rect::new(0., 0., size, size), size / 2., color));
}
pub fn dot(ui: &mut Ui<'_>, look: &Look, c: Tone, size: f32) {
    disc(ui, look.foreground(c), size)
}
/// A dot with a pale ring that comes and goes.
pub fn halo(ui: &mut Ui<'_>, look: &Look, c: Tone) {
    let mut ring = look.foreground(c);
    ring.a *= 0.25 * swell(ui, look, true);
    ui.stack().size(14, 14).children(|ui| {
        disc(ui, ring, 14.);
        ui.row()
            .absolute()
            .inset(0)
            .center()
            .children(|ui| dot(ui, look, c, 6.));
    });
}
/// The strength of a mark that comes and goes. One that waits for the user rests after a minute.
fn swell(ui: &mut Ui<'_>, look: &Look, waits: bool) -> f32 {
    if look.reduced || ui.theme().motion == 0. {
        return 1.;
    }
    let now = ui.elapsed();
    let since = ui.local("swell", || now);
    if waits && now.saturating_sub(since) > Duration::from_secs(60) {
        return 1.;
    }
    let phase = (beat(ui) % 12) as f32 / 12. * std::f32::consts::TAU;
    0.625 + 0.375 * phase.cos()
}
/// Counts eighths of a second and asks for a frame at the next one.
/// Everything that moves while agents work shares it, so that one frame serves all.
pub fn beat(ui: &mut Ui<'_>) -> u64 {
    const BEAT: u128 = 125_000_000;
    let passed = ui.elapsed().as_nanos();
    ui.request_repaint_after(Duration::from_nanos((BEAT - passed % BEAT) as u64));
    (passed / BEAT) as u64
}
pub fn pulse(ui: &mut Ui<'_>, look: &Look, c: Tone, size: f32) {
    let mut color = look.foreground(c);
    color.a *= swell(ui, look, c == WAIT);
    disc(ui, color, size);
}
pub(super) fn pixel(ui: &Ui<'_>, points: f32) -> f32 {
    let scale = ui.scale_factor();
    (points * scale).round() / scale
}

struct Slide {
    start: Duration,
    from: f32,
    shown: f32,
    open: bool,
}

// Start each reversal at the last displayed position.
pub fn slide(ui: &mut Ui<'_>, key: impl std::hash::Hash, open: bool) -> f32 {
    let now = ui.elapsed();
    let target = f32::from(open);
    let still = ui.theme().motion == 0.;
    let shown = ui.local_mut(
        key,
        || Slide {
            start: now,
            from: target,
            shown: target,
            open,
        },
        |slide| {
            if slide.open != open {
                slide.open = open;
                slide.start = now;
                slide.from = slide.shown;
            }
            if slide.shown != target {
                let seconds = if open { PANEL } else { CLOSE };
                let t = now.saturating_sub(slide.start).as_secs_f32() / seconds;
                slide.shown = if still || t >= 1. {
                    target
                } else {
                    slide.from + (target - slide.from) * ease_out(t)
                };
            }
            slide.shown
        },
    );
    if shown != target {
        ui.request_repaint()
    }
    shown
}

fn entrance(ui: &mut Ui<'_>, seconds: f32) -> f32 {
    let now = ui.elapsed();
    let start = ui.local("arriving", || now);
    progress(ui, start, seconds)
}

pub(super) fn progress(ui: &mut Ui<'_>, start: Duration, seconds: f32) -> f32 {
    let t = ui.elapsed().saturating_sub(start).as_secs_f32() / seconds;
    if ui.theme().motion == 0. || t >= 1. {
        return 1.;
    }
    ui.request_repaint();
    ease_out(t)
}

pub fn arriving(ui: &mut Ui<'_>) -> f32 {
    0.65 + 0.35 * entrance(ui, QUICK)
}

pub fn menu_mark(ui: &mut Ui<'_>, look: &Look, name: &str, c: Tone) {
    ui.row()
        .size(20, 20)
        .center()
        .children(|ui| symbol(ui, look, name, 12., c))
}
pub fn lead_mark(ui: &mut Ui<'_>, face: impl FnOnce(&mut Ui<'_>)) {
    ui.row().size(16, 20).center().children(face)
}

pub fn hint_label(ui: &mut Ui<'_>, look: &Look, r: &Response, label: &str, keys: &str) -> bool {
    let side = if r.rect().y < 80. {
        Side::Bottom
    } else {
        Side::Top
    };
    let middle = r.rect().x + r.rect().w * 0.5;
    let align = if middle < 118. {
        Align::Start
    } else if middle > ui.window_size().0 - 118. {
        Align::End
    } else {
        Align::Center
    };
    let keys = if keys.is_empty() {
        look.shortcuts.get(label).map_or("", String::as_str)
    } else {
        keys
    };
    let gap = if keys.is_empty() { "" } else { "  " };
    hint_at(ui, look, r, &format!("{label}{gap}{keys}"), side, align)
}

pub fn hint_at(
    ui: &mut Ui<'_>,
    look: &Look,
    r: &Response,
    text: &str,
    side: Side,
    align: Align,
) -> bool {
    ui.tooltip_with(r, text)
        .side(side)
        .align(align)
        .delay(Duration::from_nanos(HINT_NS))
        .children(|ui| {
            let f = look.font(11.5, Face::Medium, false);
            let width = ui.font_system().measure(f, text).ceil().min(304.);
            ui.text(text)
                .font(f.kind)
                .text_size(f.size)
                .font_weight(f.weight)
                .w(width)
                .text_color(look.color(PAPER));
        })
        .is_some()
}

pub fn menu_item<'u, 'a>(
    ui: &'u mut Ui<'a>,
    look: &Look,
    active: bool,
    inset: f32,
) -> Container<'u, 'a> {
    let line = look.color(look.chosen());
    let hover = if active { line } else { look.color(HOVER) };
    ui.row()
        .items_center()
        .rounded(look.radius(7.))
        .px(inset)
        .bg(if active { line } else { hover.alpha(0.) })
        .hover(|s| s.bg(hover))
        .active(|s| s.bg(line))
}

pub fn action(ui: &mut Ui<'_>, label: &str, on: bool, height: f32) -> Response {
    let theme = cpui::Theme {
        control_height: height,
        ..ui.theme()
    };
    ui.row().absolute().inset(0).children(|ui| {
        ui.with_theme(theme, |ui| {
            ui.button("")
                .link()
                .w_fill()
                .aria_label(label)
                .when(on, |b| b.aria_value(t!("selected")))
                .response()
        })
    })
}

pub fn square(
    ui: &mut Ui<'_>,
    look: &Look,
    label: &str,
    on: bool,
    face: impl FnOnce(&mut Ui<'_>),
) -> Response {
    square_hint(ui, look, label, on, label, "", face)
}

pub fn square_hint(
    ui: &mut Ui<'_>,
    look: &Look,
    label: &str,
    on: bool,
    hint: &str,
    keys: &str,
    face: impl FnOnce(&mut Ui<'_>),
) -> Response {
    let r = menu_item(ui, look, on, 0.)
        .size(SQUARE_W, SQUARE_H)
        .justify_center()
        .children(|ui| {
            face(ui);
            action(ui, label, on, SQUARE_H)
        });
    hint_label(ui, look, &r, hint, keys);
    r
}
pub fn toggle(
    ui: &mut Ui<'_>,
    look: &Look,
    name: &str,
    label: &str,
    on: bool,
    tone: Tone,
) -> Response {
    square(ui, look, label, on, |ui| {
        symbol(ui, look, name, BUTTON_ICON, tone)
    })
}
pub fn icon_button(ui: &mut Ui<'_>, look: &Look, name: &str, label: &str) -> Response {
    toggle(ui, look, name, label, false, SOFT)
}
pub fn text_button(ui: &mut Ui<'_>, look: &Look, name: &str, label: &str) -> Response {
    square(ui, look, label, false, |ui| {
        symbol(ui, look, name, 12., FAINT)
    })
}

/// The buttons at the corner of a block, which show while the pointer is over it. Tells which
/// one was clicked.
pub fn corner(
    ui: &mut Ui<'_>,
    look: &Look,
    shown: bool,
    buttons: &[(&str, &str)],
) -> Option<usize> {
    ui.row()
        .absolute()
        .right(4)
        .top(4)
        .opacity(if shown { 1. } else { 0. })
        .hover(|s| s.opacity(1.))
        .focus_within(|s| s.opacity(1.))
        .children(|ui| {
            let mut clicked = None;
            for (i, (icon, name)) in buttons.iter().enumerate() {
                if text_button(ui, look, icon, name).clicked() {
                    clicked = Some(i)
                }
            }
            clicked
        })
}

// Keep hidden actions in the keyboard order until focus reveals them.
pub fn reveal_actions<'u, 'a>(ui: &'u mut Ui<'a>, shown: bool) -> Container<'u, 'a> {
    ui.row()
        .opacity(if shown { 1. } else { 0.001 })
        .hover(|s| s.opacity(1.))
        .focus_within(|s| s.opacity(1.))
}

pub fn block_corner(
    ui: &mut Ui<'_>,
    look: &Look,
    shown: bool,
    buttons: &[(&str, &str)],
) -> Option<usize> {
    reveal_actions(ui, shown)
        .absolute()
        .top(0)
        .right(0)
        .size(4. + buttons.len() as f32 * 28., 30)
        .children(|ui| corner(ui, look, true, buttons))
}

pub fn on_off(ui: &mut Ui<'_>, look: &Look, label: &str, mut on: bool) -> Response {
    let r = menu_item(ui, look, false, 0.)
        .size(38, 26)
        .rounded(look.radius(13.))
        .center()
        .focus_within(|s| s.ring(1, look.color(ACCENT)))
        .children(|ui| {
            ui.row()
                .size(30, 18)
                .rounded(look.radius(9.))
                .bg(look.color(if on { ACCENT } else { OFF }))
                .when(!on, |s| s.border(1, look.color(FAINT)))
                .p(2)
                .when(on, |s| s.justify_end())
                .children(|ui| {
                    ui.row()
                        .size(14, 14)
                        .rounded(look.radius(7.))
                        .bg(look.color(KNOB))
                        .children(|_| {});
                });
            ui.row()
                .absolute()
                .inset(0)
                // A control without any opacity is left out of the tab order.
                .opacity(0.01)
                .overflow_hidden()
                .children(|ui| {
                    ui.switch(&mut on, "")
                        .min_h(26)
                        .min_w(38)
                        .aria_label(label)
                        .response()
                })
        });
    hint_label(ui, look, &r, label, "");
    r
}

/// A check box drawn with symbols.
pub fn check_box(ui: &mut Ui<'_>, look: &Look, label: &str, mut on: bool) -> Response {
    let (mark, tone) = if on {
        ("checkmark.square.fill", ACCENT)
    } else {
        ("square", FAINT)
    };
    // The box of the control is two pixels larger than its text.
    let theme = cpui::Theme {
        font_size: 24.,
        ..ui.theme()
    };
    let r = menu_item(ui, look, false, 0.)
        .size(SQUARE_W, SQUARE_H)
        .center()
        .focus_within(|s| s.ring(1, look.color(ACCENT)))
        .children(|ui| {
            symbol(ui, look, mark, 15., tone);
            ui.row()
                .absolute()
                .inset(0)
                // A control without any opacity is left out of the tab order.
                .opacity(0.01)
                .overflow_hidden()
                .children(|ui| {
                    ui.with_theme(theme, |ui| {
                        ui.checkbox(&mut on, "").aria_label(label).response()
                    })
                })
        });
    hint_label(ui, look, &r, label, "");
    r
}

pub fn chip(ui: &mut Ui<'_>, look: &Look, label: &str, lead: impl FnOnce(&mut Ui<'_>)) -> Response {
    menu_item(ui, look, false, 8.)
        .w(Sizing::Fit)
        .h(26)
        .gap(6)
        .children(|ui| {
            lead(ui);
            caption(ui, look, label, 12., Face::Medium, SOFT);
            action(ui, label, false, 26.)
        })
}

/// The main button of a dialog. `tone` is the colour of its ground.
pub fn main_button(ui: &mut Ui<'_>, look: &Look, label: &str, tone: Tone) -> Response {
    let ground = look.color(tone);
    ui.row()
        .h(26)
        .px(11)
        .items_center()
        .rounded(look.radius(7.))
        .bg(ground)
        .hover(|s| s.bg(ground.alpha(0.88)))
        .active(|s| s.bg(ground.alpha(0.76)))
        .children(|ui| {
            caption(ui, look, label, 12., Face::Medium, PAPER);
            action(ui, label, false, 26.)
        })
}

fn cover(ui: &mut Ui<'_>, corner: f32, color: Color, label: &str) -> Response {
    let cover = ui.overlay(Place::Fill).rounded(corner).bg(color);
    cover.children(|ui| {
        ui.canvas(Sizing::FILL, Sizing::FILL)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(label)
            .paint(|_| {})
    })
}
/// Dims the window behind a dialog. A click on it closes the dialog.
pub fn veil(ui: &mut Ui<'_>, look: &Look, label: &str) -> Response {
    cover(ui, look.corner, veil_color(look), label)
}
pub(super) fn veil_color(look: &Look) -> Color {
    if look.dark {
        Color::hex(0).alpha(0.36)
    } else {
        look.color(INK).alpha(0.1)
    }
}
/// Declares a menu as the only thing that takes keys, clicks and assistive technology.
/// `body` learns whether Escape or a click beside the menu closes it.
pub fn menu_layer<R: Default>(
    ui: &mut Ui<'_>,
    name: &str,
    body: impl FnOnce(&mut Ui<'_>, bool) -> R,
) -> R {
    let escape = ui.take_key(Key::Escape);
    if !ui.is_dialog_open(name) {
        ui.open_dialog(name)
    }
    let theme = ui.theme();
    let bare = cpui::Theme {
        scrim: Color::hex(0).alpha(0.),
        motion: 0.,
        ..theme
    };
    let shown = ui.with_theme(bare, |ui| {
        let layer = ui.dialog(name).panel(|_| cpui::Style::default());
        layer.children(|ui| {
            ui.with_theme(theme, |ui| {
                let beside = cover(ui, 0., Color::hex(0).alpha(0.), t!("Close menu"));
                body(ui, escape || beside.clicked())
            })
        })
    });
    shown.unwrap_or_default()
}
/// Like `outside`, for a dialog.
pub fn outside_dialog(ui: &mut Ui<'_>, look: &Look) -> bool {
    veil(ui, look, t!("Close dialog")).clicked() || ui.take_key(Key::Escape)
}
/// Gives a box a ground with a border that fades in as one.
/// A border below a full ground would shine through it until the fade ends.
pub fn surface<'u, 'a>(
    area: Container<'u, 'a>,
    look: &Look,
    radius: f32,
    opacity: f32,
) -> Container<'u, 'a> {
    let ground = look.color(PAPER);
    let most = if opacity < 1. { 0.999 } else { 1. };
    area.rounded(look.radius(radius))
        .border(1, look.color(LINE))
        .bg(ground.alpha(ground.a.min(most)))
        .opacity(opacity)
}
pub fn panel<'u, 'a>(ui: &'u mut Ui<'a>, look: &Look, opacity: f32) -> Container<'u, 'a> {
    surface(ui.column(), look, 11., opacity)
        .p(MENU_PAD)
        .shadow(16, 4, Color::hex(0).alpha(0.16))
}
pub fn popup<R>(
    ui: &mut Ui<'_>,
    look: &Look,
    left: f32,
    edge: f32,
    width: f32,
    up: bool,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> (R, Response) {
    let (w, h) = ui.window_size();
    let centred = !up && left == (w - width) / 2.;
    let width = width.min((w - 24.).max(0.));
    let left = left.round().max(12.).min((w - width - 12.).max(12.));
    let top = if up {
        MENU_TOP
    } else {
        edge.round().max(MENU_TOP)
    };
    let bottom = if up { (h - edge.round()).max(12.) } else { 12. };
    let place = if up {
        Place::Anchored {
            anchor: Rect::new(left, h - bottom + 4., width, 0.),
            side: Side::Top,
            align: Align::Start,
        }
    } else {
        Place::At(left, top)
    };
    ui.overlay(place).w(width).children(|ui| {
        let shown = entrance(ui, if centred { PANEL } else { QUICK });
        let rise = if centred {
            pixel(ui, look.spacing(5.) * (1. - shown))
        } else {
            0.
        };
        let pad = if centred {
            MENU_PAD
        } else {
            pixel(ui, MENU_PAD * shown)
        };
        // Fade the contents over solid paper so the conversation cannot show through.
        panel(ui, look, 1.)
            .w_fill()
            .py(pad)
            .offset(0, rise)
            .children(|ui| {
                ui.scroll()
                    .w_fill()
                    .h(Sizing::Fit)
                    .opacity(0.7 + 0.3 * shown)
                    .max_h((h - top - bottom - 2. * MENU_PAD).max(0.))
                    .children_with_response(body)
            })
    })
}
pub fn menu_rule(ui: &mut Ui<'_>, look: &Look) {
    ui.row().px(8).py(MENU_PAD).w_fill().children(|ui| {
        ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
    })
}
pub fn menu_row<'u, 'a>(ui: &'u mut Ui<'a>, look: &Look, active: bool) -> Container<'u, 'a> {
    menu_item(ui, look, active, 8.).w_fill().h(MENU_H).gap(8)
}
pub fn menu_check(ui: &mut Ui<'_>, look: &Look, on: bool) {
    if on {
        symbol(ui, look, "checkmark", 11., SOFT)
    } else {
        ui.row()
            .size(symbol_box("checkmark", 11.), 1)
            .children(|_| {});
    }
}
/// A path in one line, whose folder is cut before its name.
pub fn path_text(ui: &mut Ui<'_>, look: &Look, path: &str, size: f32) {
    let parent = path.trim_end_matches(['/', '\\']).rfind(['/', '\\']);
    let (folder, name) = path.split_at(parent.unwrap_or(0));
    ui.row().w_fill().min_w(0).children(|ui| {
        caption(ui, look, folder, size, Face::Mono, INK);
        caption(ui, look, name, size, Face::Mono, INK).layout_priority(1.);
    })
}
pub fn menu_text(ui: &mut Ui<'_>, look: &Look, name: &str, tone: Tone, face: Face) {
    caption(ui, look, name, 13., face, tone).w_fill();
}
pub fn add_item(ui: &mut Ui<'_>, look: &Look, label: &str) -> Response {
    menu_row(ui, look, false).children(|ui| {
        menu_mark(ui, look, "plus", SOFT);
        menu_text(ui, look, label, INK, Face::Regular);
        action(ui, label, false, MENU_H)
    })
}
