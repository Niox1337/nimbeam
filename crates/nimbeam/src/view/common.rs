use super::{logos::agent_mark, theme::Face, widgets::*};
use crate::*;
use cpui::{Color, Container, Gradient, Rect, Response, Ui};
use nimbeam_core::{Agent, Member};

/// Moves the focus to a control that the state has asked for.
pub fn claim(ui: &mut Ui<'_>, s: &State, r: &Response, target: Focus) {
    if s.focus.as_ref() == Some(&target) {
        ui.focus(r)
    }
}
/// The logo of an agent, or the picture chosen for it.
pub fn face(ui: &mut Ui<'_>, s: &State, look: &Look, agent: Agent, size: f32) -> Response {
    let own = s.pictures.image(PictureUse::Agent(agent));
    let image = look.logos.logo(agent.index(), own);
    agent_mark(ui, image, agent.label(), size)
}
/// Sends a message when the control was clicked.
pub fn on(s: &State, r: Response, msg: impl FnOnce() -> Msg) {
    if r.clicked() {
        s.send(msg())
    }
}
pub fn on_single(s: &State, r: Response, msg: impl FnOnce() -> Msg) {
    if r.clicks() == 1 {
        s.send(msg())
    }
}
pub const MENU: &str = "menu";
pub const INNER_MENU: &str = "inner menu";
/// Gives the focus back to where it was once a menu is gone, unless the state asks for another place.
pub fn leave_menus(ui: &mut Ui<'_>, s: &State) {
    let drawn = s.menus.take();
    let before = ui.local("menus", Vec::<&str>::new);
    for name in before {
        if !drawn.contains(&name) && s.focus.is_none() {
            ui.close_dialog(name)
        }
    }
    ui.local_mut("menus", Vec::new, |menus| *menus = drawn)
}
/// Draws a menu that closes on Escape or a click beside it.
pub fn menu<R: Default>(ui: &mut Ui<'_>, s: &State, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let renamed = s.naming.is_some() && ui.take_key(cpui::Key::Escape);
    s.menus.borrow_mut().push(MENU);
    menu_layer(ui, MENU, |ui, closed| {
        if closed {
            s.send(Msg::Dismiss)
        } else if renamed {
            s.send(Msg::Rename(None))
        }
        body(ui)
    })
}
/// Dims the window behind a dialog, which closes like a menu.
pub fn behind(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if outside_dialog(ui, look) {
        s.send(Msg::Dismiss)
    }
}
/// A menu at a control, above it in the lower half of the window and below it otherwise.
pub fn menu_at<R: Default>(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    at: Rect,
    width: f32,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    let up = at.y > ui.window_size().1 / 2.;
    let edge = if up { at.y - 4. } else { at.y + at.h + 4. };
    menu(ui, s, |ui| popup(ui, look, at.x, edge, width, up, body).0)
}
/// A row of a menu with a mark, a label and a faint hint at its end.
pub fn menu_line(ui: &mut Ui<'_>, look: &Look, mark: &str, label: &str, hint: &str) -> Response {
    menu_row(ui, look, false).children(|ui| {
        menu_mark(ui, look, mark, SOFT);
        menu_text(ui, look, label, INK, Face::Regular);
        if !hint.is_empty() {
            super::theme::caption(ui, look, hint, 12., Face::Regular, FAINT);
        }
        action(ui, label, false, MENU_H)
    })
}
/// A turning mark that lights up its next spoke with every beat.
pub fn spinner(ui: &mut Ui<'_>, look: &Look, size: f32, tone: Tone, label: &str) {
    const SPOKES: u32 = 8;
    let head = if look.reduced || ui.theme().motion == 0. {
        0
    } else {
        beat(ui) as u32 % SPOKES
    };
    let color = look.foreground(tone);
    ui.canvas(size, size)
        .aria_role(cpui::accesskit::Role::ProgressIndicator)
        .aria_label(label)
        .paint(move |p| {
            for i in 0..SPOKES {
                let (sin, cos) = (i as f32 / SPOKES as f32 * std::f32::consts::TAU).sin_cos();
                let at = |r: f32| (size / 2. + r * cos, size / 2. + r * sin);
                let age = (head + SPOKES - i) % SPOKES;
                let mut color = color;
                color.a *= 1. - age as f32 / SPOKES as f32 * 0.85;
                p.line(at(size * 0.22), at(size * 0.45), size * 0.1, color);
            }
        });
}
fn picture_opacity(s: &State) -> f32 {
    let p = &s.settings.pictures;
    if s.background(s.is_dark()).is_none() {
        return 0.;
    }
    p.opacity() as f32
}
fn text_opacity(look: &Look) -> f32 {
    if look.dark { 0.03 } else { 0.2 }
}
pub fn sidebar_paper(s: &State, look: &Look) -> Color {
    let mist = look.color(MIST);
    if s.settings.pictures.background_area != "window" {
        return mist;
    }
    let most = if look.dark { 0.08 } else { 0.2 };
    mist.alpha(mist.a * (1. - picture_opacity(s).min(most)))
}
/// A second sheet of paper behind text when the picture is strong.
pub fn picture_paper(s: &State, look: &Look) -> Option<Color> {
    let opacity = picture_opacity(s);
    let readable = text_opacity(look);
    let paper = look.color(PAPER);
    (opacity > readable).then(|| paper.alpha(paper.a * (1. - readable / opacity)))
}
/// The room between text and the edge of the paper behind it.
pub fn paper_edge(s: &State, look: &Look) -> f32 {
    if picture_paper(s, look).is_some() {
        12.
    } else {
        0.
    }
}
/// The distance of that paper from the left and right edge of the sheet. It fills a narrow sheet.
fn paper_sides(s: &State, look: &Look) -> (f32, f32) {
    let pad = column_pad(look, 0., 0., 0.);
    let edge = paper_edge(s, look);
    if edge == 0. || pad.right < 48. {
        (0., 0.)
    } else {
        (pad.left - edge, pad.right - edge)
    }
}
/// Lays that paper from `top` down to the lower edge of the sheet.
pub fn lay_paper(ui: &mut Ui<'_>, s: &State, look: &Look, top: f32, wide: bool) {
    let Some(paper) = picture_paper(s, look) else {
        return;
    };
    let (left, right) = if wide { (0., 0.) } else { paper_sides(s, look) };
    let area = ui
        .row()
        .absolute()
        .top(top)
        .bottom(0)
        .left(left)
        .right(right);
    area.bg(paper).children(|_| {})
}
/// Draws the ground again over what lies on it. `at` is the place of the strip in the window and
/// `cover` how much of the rest it hides.
fn ground(strip: Container<'_, '_>, s: &State, look: &Look, at: (f32, f32), cover: f32) {
    let seen = cover * picture_opacity(s).min(text_opacity(look));
    let paper = look.color(PAPER).alpha((cover - seen) / (1. - seen));
    strip.overflow_hidden().children(|ui| {
        let (w, h) = ui.window_size();
        let place = s.picture_place(w, h);
        ui.row().absolute().inset(0).bg(paper).children(|_| {});
        ui.row()
            .absolute()
            .inset(0)
            .opacity(seen)
            .children(|ui| picture(ui, s, (place.x - at.0, place.y - at.1)))
    })
}
/// The bar over the top of a transcript, `top` below the edge of its parent and `y` in the window.
pub fn cover_top(ui: &mut Ui<'_>, s: &State, look: &Look, top: f32, h: f32, y: f32) {
    let (left, right) = paper_sides(s, look);
    let (w, wh) = ui.window_size();
    let x = s.shown_sheet(w, wh).x + 1. + left;
    let strip = ui.row().absolute().top(top).left(left).right(right).h(h);
    ground(strip, s, look, (x, y), 1.);
    let line = ui
        .row()
        .absolute()
        .top(top + h)
        .left(left)
        .right(right)
        .h(1);
    line.bg(look.color(LINE)).children(|_| {})
}
/// Lets a transcript fade out at its lower edge, `below` above the edge of its parent, while there
/// is more of it.
pub fn fade_end(ui: &mut Ui<'_>, s: &State, look: &Look, list: &Response, below: f32) {
    const HEIGHT: f32 = 24.;
    const STRIP: f32 = 2.;
    let (Some(at), Some(view)) = (ui.scroll_metrics(list), ui.scroll_viewport(list)) else {
        return;
    };
    let more = ((at.max_offset() - at.offset) / HEIGHT).clamp(0., 1.);
    if more == 0. {
        return;
    }
    let pad = column_pad(look, 0., 0., 0.);
    let (left, right) = (pad.left - 12., pad.right - 12.);
    if picture_opacity(s) == 0. {
        let paper = look.color(PAPER);
        let shade = Gradient::linear(180., paper.alpha(0.), paper.alpha(more));
        let area = ui.row().absolute().bottom(below).left(left).right(right);
        area.h(HEIGHT).bg_gradient(shade).children(|_| {});
        return;
    }
    let (w, h) = ui.window_size();
    let x = s.shown_sheet(w, h).x + 1. + left;
    let count = (HEIGHT / STRIP) as u32;
    for k in 0..count {
        let up = HEIGHT - k as f32 * STRIP;
        let strip = ui.row().absolute().bottom(below + up - STRIP);
        let strip = strip.left(left).right(right).h(STRIP);
        let cover = more * (k as f32 + 0.5) / count as f32;
        ground(strip, s, look, (x, view.y + view.h - up), cover)
    }
}
/// The ground of the window around the content.
pub fn desk(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if s.settings.pictures.background_area == "window" {
        picture(ui, s, (0., 0.))
    }
    let paper = sidebar_paper(s, look);
    ui.row().absolute().inset(0).bg(paper).children(|_| {});
    let bar = ui.row().absolute().top(0).left(0).right(0).h(BAR_H);
    bar.drag_window().items_center().children(|ui| {
        if s.settings.pictures.background_area == "window" && picture_opacity(s) > 0. {
            ui.row()
                .absolute()
                .inset(0)
                .bg(look.color(MIST).alpha(0.9))
                .children(|_| {});
        }
        let rule = |ui: &mut Ui<'_>| {
            ui.row()
                .size(1, look.spacing(20.))
                .bg(look.color(OFF))
                .children(|_| {})
        };
        if s.in_settings || !s.timeline.hidden {
            ui.row().w(look.side).justify_end().children(rule);
        }
        if s.own_buttons {
            ui.spacer();
            rule(ui);
            ui.row()
                .w(super::window::BUTTONS + BAR_H / 2.)
                .children(|_| {});
        }
    });
}
/// The background picture, moved by `at`.
fn picture(ui: &mut Ui<'_>, s: &State, at: (f32, f32)) {
    if picture_opacity(s) == 0. {
        return;
    }
    let Some(image) = s.background(s.is_dark()).cloned() else {
        return;
    };
    let (w, h) = ui.window_size();
    let place = s.picture_place(w, h);
    let layer = ui.row().absolute().inset(0).overflow_hidden();
    layer.children(|ui| {
        let image = ui.image(&image).size(place.w, place.h);
        image.absolute().left(at.0).top(at.1);
    })
}
/// The ground of the content.
fn backdrop(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let (w, h) = ui.window_size();
    let (sheet, place) = (s.shown_sheet(w, h), s.picture_place(w, h));
    picture(ui, s, (place.x - sheet.x - 1., place.y - sheet.y - 1.));
    let paper = look.color(PAPER);
    let paper = paper.alpha(paper.a * (1. - picture_opacity(s)));
    ui.row().absolute().inset(0).bg(paper).children(|_| {})
}
fn thread_opacity(ui: &mut Ui<'_>, current: Option<u64>) -> f32 {
    let now = ui.elapsed();
    let start = ui.local_mut(
        "thread",
        || (current, None),
        |(last, start)| {
            if *last != current {
                *last = current;
                *start = Some(now);
            }
            *start
        },
    );
    start.map_or(1., |at| 0.75 + 0.25 * progress(ui, at, super::theme::QUICK))
}

/// The content as a sheet that lies on the ground of the window.
pub fn sheet(
    ui: &mut Ui<'_>,
    s: &mut State,
    scene: &mut Scene,
    content: impl FnOnce(&mut Ui<'_>, &mut State, &mut Scene),
) {
    let (w, h) = ui.window_size();
    let place = s.shown_sheet(w, h);
    let left = SHEET_GAP * (1. - s.shown_side());
    let settings = slide(ui, "settings", s.in_settings);
    let distance = f32::from(s.in_settings) - settings;
    let shift = pixel(ui, scene.look.spacing(5.) * distance);
    let alpha = if s.in_settings && s.page.section == Section::Workflows {
        ui.key("workflow", arriving)
    } else if s.in_settings {
        1.
    } else {
        thread_opacity(ui, s.current)
    };
    let around = ui.row().w_fill().h(place.h + SHEET_GAP).pl(left);
    around.pr(SHEET_GAP).pb(SHEET_GAP).children(|ui| {
        let look = &scene.look;
        let sheet = ui
            .stack()
            .fill()
            .rounded(look.radius(10.))
            .overflow_hidden();
        let sheet = sheet.border(1, look.color(LINE)).bg(look.color(PAPER));
        sheet.children(|ui| {
            backdrop(ui, s, &scene.look);
            ui.column()
                .fill()
                .opacity(alpha)
                .offset(0, shift)
                .children(|ui| content(ui, s, scene))
        })
    })
}
/// The key of a member for lists.
pub fn member_key(m: Member) -> u64 {
    m.key()
}
/// A text field without a frame. Reports the whole text after each change.
pub fn field(
    ui: &mut Ui<'_>,
    look: &Look,
    hint: &str,
    text: &str,
    change: impl FnOnce(String),
) -> Response {
    named_field(ui, look, hint, hint, text, None, change)
}
fn named_field(
    ui: &mut Ui<'_>,
    look: &Look,
    label: &str,
    hint: &str,
    text: &str,
    max: Option<usize>,
    change: impl FnOnce(String),
) -> Response {
    let mut own = text.to_owned();
    let f = look.font(13., Face::Regular, false);
    let theme = cpui::Theme {
        font_size: f.size,
        control_height: 26.,
        ..ui.theme()
    };
    let r = ui.with_theme(theme, |ui| {
        let input = ui.text_input(&mut own);
        let input = if let Some(n) = max {
            input.max_length(n)
        } else {
            input
        };
        input
            .unframed()
            .placeholder(hint)
            .aria_label(label)
            .w_fill()
            .response()
    });
    if own != text {
        change(own)
    }
    r
}
/// A framed field of one line, or of several lines when `rows` is more than one.
pub fn text_box(
    ui: &mut Ui<'_>,
    look: &Look,
    hint: &str,
    text: &str,
    rows: u32,
    change: impl FnOnce(String),
) -> Response {
    named_box(ui, look, hint, hint, text, rows, change)
}
/// Takes the hover from the scroll area of a text field in this row while all of its text shows.
/// The height of the text counts as a few pixels more than that of the field.
pub fn still(ui: &mut Ui<'_>, field: &Response) {
    let over = ui.scroll_metrics(field).map_or(0., |m| m.max_offset());
    if over < ui.theme().font_size {
        ui.scroll().absolute().inset(0).children(|_| {})
    }
}
/// A framed field whose label for assistive tools differs from its hint.
pub fn named_box(
    ui: &mut Ui<'_>,
    look: &Look,
    label: &str,
    hint: &str,
    text: &str,
    rows: u32,
    change: impl FnOnce(String),
) -> Response {
    framed_box(ui, look, (label, hint), text, rows, None, change)
}
pub(super) const BOX_PAD: f32 = 8.;
/// The side padding a multi-line field needs for its scrollbar.
const FIELD_PAD: f32 = 13.75;

pub(super) fn multiline_theme(ui: &Ui<'_>, font_size: f32) -> cpui::Theme {
    cpui::Theme {
        font_size,
        // The scrollbar sits inside the field's own padding.
        spacing: FIELD_PAD / 1.25,
        ring: ui.theme().ring.alpha(0.),
        ..ui.theme()
    }
}

pub fn framed_box(
    ui: &mut Ui<'_>,
    look: &Look,
    (label, hint): (&str, &str),
    text: &str,
    rows: u32,
    max: Option<usize>,
    change: impl FnOnce(String),
) -> Response {
    if rows >= 2 {
        return multiline_box(ui, look, (label, hint), text, rows, change);
    }
    ui.row()
        .w_fill()
        .px(BOX_PAD)
        .items_center()
        .min_h(30)
        .rounded(look.radius(7.))
        .border(1, look.color(LINE))
        .focus_within(|s| s.ring(1, look.color(ACCENT)))
        .children(|ui| named_field(ui, look, label, hint, text, max, change))
}

pub(super) fn multiline_box(
    ui: &mut Ui<'_>,
    look: &Look,
    (label, hint): (&str, &str),
    text: &str,
    rows: u32,
    change: impl FnOnce(String),
) -> Response {
    let frame = ui
        .row()
        .w_fill()
        .rounded(look.radius(7.))
        .border(1, look.color(LINE))
        .focus_within(|s| s.ring(1, look.color(ACCENT)));
    let inner = |ui: &mut Ui<'_>| {
        let mut own = text.to_owned();
        let f = look.font(13., Face::Regular, false);
        let clear = look.color(LINE).alpha(0.);
        let theme = cpui::Theme {
            border: clear,
            surface: clear,
            ..multiline_theme(ui, f.size)
        };
        let r = ui.with_theme(theme, |ui| {
            ui.textarea(&mut own)
                .multiline(rows)
                .max_rows(rows.max(8))
                .placeholder(hint)
                .aria_label(label)
                .w_fill()
                .response()
        });
        still(ui, &r);
        if own != text {
            change(own)
        }
        r
    };
    frame.children(|ui| ui.row().w_fill().ml(BOX_PAD - FIELD_PAD).children(inner))
}
/// Right-aligned tabular caption for numbers and times.
pub fn digits<'u, 'a>(
    ui: &'u mut Ui<'a>,
    look: &Look,
    text: &str,
    size: f32,
    face: Face,
    tone: Tone,
) -> cpui::Element<'u, 'a, cpui::Text> {
    super::theme::caption(ui, look, text, size, face, tone)
        .tabular_nums(true)
        .text_align(cpui::Align::End)
}
/// Takes a key bound in one of the smaller scopes.
pub fn pressed(ui: &mut Ui<'_>, s: &State, id: &str) -> bool {
    // A focused field claims Enter for itself, and an input method uses it to end a composition.
    let field = id.starts_with("field_");
    if field && !ui.input().preedit.is_empty() {
        return false;
    }
    let keys: Vec<cpui::Shortcut> = ui.input().shortcuts.clone();
    keys.into_iter()
        .any(|key| scoped_key(s, id, key, false) && (field || ui.shortcut_pressed(key)))
}
