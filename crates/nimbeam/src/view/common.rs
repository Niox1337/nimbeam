use super::{logos::agent_mark, theme::Face, widgets::*};
use crate::*;
use cpui::{Bitmap, Color, Rect, Response, Ui};
use nimbeam_core::{Agent, Member};
use std::time::Duration;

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
/// Closes the open menu on Escape or a click beside it.
pub fn beside(ui: &mut Ui<'_>, s: &State) {
    let renamed = s.naming.is_some() && ui.take_key(cpui::Key::Escape);
    if outside(ui) {
        s.send(Msg::Dismiss)
    } else if renamed {
        s.send(Msg::Rename(None))
    }
}
/// A menu at a control, above it in the lower half of the window and below it otherwise.
pub fn menu_at<R>(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    at: Rect,
    width: f32,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    let up = at.y > ui.window_size().1 / 2.;
    let edge = if up { at.y - 4. } else { at.y + at.h + 4. };
    beside(ui, s);
    popup(ui, look, at.x, edge, width, up, body).0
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
/// A turning mark that asks for a frame only when its next spoke lights up.
pub fn spinner(ui: &mut Ui<'_>, look: &Look, size: f32, tone: Tone, label: &str) {
    const SPOKES: u32 = 8;
    let step = Duration::from_secs(1) / SPOKES;
    let passed = ui.elapsed().as_nanos();
    let head = (passed / step.as_nanos()) as u32 % SPOKES;
    let rest = (step.as_nanos() - passed % step.as_nanos()) as u64;
    ui.request_repaint_after(Duration::from_nanos(rest));
    let color = look.color(tone);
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
    if s.in_settings && p.background_area != "window" || s.background(s.is_dark()).is_none() {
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
    mist.alpha(mist.a * (1. - picture_opacity(s).min(text_opacity(look))))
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
pub fn backdrop(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let opacity = picture_opacity(s);
    let Some(image) = s.background(s.is_dark()).filter(|_| opacity > 0.) else {
        return;
    };
    let image: Bitmap = image.clone();
    let paper = look.color(PAPER);
    let paper = paper.alpha(paper.a * (1. - opacity));
    let (w, h) = ui.window_size();
    let side = s.picture_side();
    ui.row()
        .absolute()
        .inset(0)
        .pl(side)
        .overflow_hidden()
        .children(|ui| {
            ui.image(&image).size((w - side).max(1.), h);
        });
    ui.row()
        .absolute()
        .inset(0)
        .pl(if s.timeline.hidden { 0. } else { look.side })
        .children(|ui| {
            ui.row().fill().bg(paper).children(|_| {});
        });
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
    let mut own = text.to_owned();
    let f = look.font(13., Face::Regular, false);
    let theme = cpui::Theme {
        font_size: f.size,
        control_height: 26.,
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
    if own != text {
        change(own)
    }
    r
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
    let keys: Vec<cpui::Shortcut> = ui.input().shortcuts.clone();
    keys.into_iter()
        .any(|key| scoped_key(s, id, key, false) && ui.shortcut_pressed(key))
}
