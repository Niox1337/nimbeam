pub use super::icons::{baton, common_symbol, symbol, symbol_box};
pub use super::logos::{LOGO, agent_mark};
use super::palettes::*;
use super::theme::{Face, Look, caption};
use cpui::{Align, Color, Container, Edges, Key, Place, Rect, Response, Side, Sizing, Ui};
use std::time::Duration;

pub const MENU_H: f32 = 30.;
pub const MENU_TOP: f32 = 44.;
pub const MENU_PAD: f32 = 4.;
pub const RULE_H: f32 = 2. * MENU_PAD + 1.;
pub const HINT_NS: u64 = 450000000;

pub fn column_pad(ui: &Ui<'_>, look: &Look, top: f32, bottom: f32, width: f32) -> Edges {
    let margin = ((ui.window_size().0 - look.side - if width > 0. { width } else { look.column })
        / 2.)
        .max(24.);
    Edges {
        left: margin.ceil(),
        right: margin.floor(),
        top,
        bottom,
    }
}
fn disc(ui: &mut Ui<'_>, color: Color, size: f32) {
    ui.canvas(size, size)
        .pointer_events_none()
        .paint(|p| p.rounded(Rect::new(0., 0., size, size), size / 2., color));
}
pub fn dot(ui: &mut Ui<'_>, look: &Look, c: Tone, size: f32) {
    disc(ui, look.color(c), size)
}
pub fn pulse(ui: &mut Ui<'_>, look: &Look, c: Tone, size: f32) {
    let mut color = look.color(c);
    if !look.reduced && ui.theme().motion > 0. {
        let phase = (ui.elapsed().as_secs_f64() % 1.6) as f32 * std::f32::consts::TAU / 1.6;
        color.a *= 0.625 + 0.375 * phase.cos();
        ui.request_repaint_after(Duration::from_millis(33));
    }
    disc(ui, color, size);
}
pub fn arriving(ui: &mut Ui<'_>) -> f32 {
    if ui.theme().motion == 0. {
        return 1.;
    }
    let now = ui.elapsed();
    let start = ui.local("arriving", || now);
    let opacity = (now.saturating_sub(start).as_secs_f32() / 0.15).min(1.);
    if opacity < 1. {
        ui.request_repaint()
    }
    opacity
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
    ui.tooltip_with(r, label)
        .side(side)
        .align(align)
        .delay(Duration::from_nanos(HINT_NS))
        .children(|ui| {
            let f = look.font(11.5, Face::Medium, false);
            ui.text(format_args!("{label}{gap}{keys}"))
                .font(f.kind)
                .text_size(f.size)
                .font_weight(f.weight)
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
    let line = look.color(LINE);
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
                .when(on, |b| b.aria_value("selected"))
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
    let r = menu_item(ui, look, on, 0.)
        .size(28, 26)
        .justify_center()
        .children(|ui| {
            face(ui);
            action(ui, label, on, 26.)
        });
    hint_label(ui, look, &r, label, "");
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
    square(ui, look, label, on, |ui| symbol(ui, look, name, 15., tone))
}
pub fn icon_button(ui: &mut Ui<'_>, look: &Look, name: &str, label: &str) -> Response {
    toggle(ui, look, name, label, false, SOFT)
}
pub fn text_button(ui: &mut Ui<'_>, look: &Look, name: &str, label: &str) -> Response {
    square(ui, look, label, false, |ui| {
        symbol(ui, look, name, 12., FAINT)
    })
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
                .opacity(0.)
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

pub fn outside(ui: &mut Ui<'_>) -> bool {
    let r = ui.overlay(Place::Fill).children(|ui| {
        ui.canvas(Sizing::FILL, Sizing::FILL)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label("Close menu")
            .paint(|_| {})
    });
    r.clicked() || ui.take_key(Key::Escape)
}
pub fn panel<'u, 'a>(ui: &'u mut Ui<'a>, look: &Look) -> Container<'u, 'a> {
    ui.column()
        .rounded(look.radius(11.))
        .border(1, look.color(LINE))
        .bg(look.color(PAPER))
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
        let alpha = arriving(ui);
        panel(ui, look).w_fill().opacity(alpha).children(|ui| {
            ui.scroll()
                .w_fill()
                .h(Sizing::Fit)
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
