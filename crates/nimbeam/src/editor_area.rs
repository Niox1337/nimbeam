use crate::*;
use cpui::{
    Color, Font, Frame, Key, KeyCode, Rect, Response, Shortcut, Sizing, Ui, accesskit::Role,
};
use nimbeam_locale::{t, tr};
use std::{fmt, time::Duration};

const GUTTER: f32 = 70.;
struct Visible<'a>(&'a [FileRow]);
impl fmt::Display for Visible<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, row) in self.0.iter().enumerate() {
            if i != 0 {
                f.write_str("\n")?
            }
            f.write_str(&row.text)?
        }
        Ok(())
    }
}

pub fn file_body(s: &mut State, ui: &mut Ui<'_>, tag: u32, now: u64) -> Response {
    let name = std::path::Path::new(&s.file.path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&s.file.path);
    let area = ui
        .custom_area(tag, Sizing::FILL, Sizing::FILL)
        .ime()
        .keys(&[Key::PageUp, Key::PageDown, Key::Tab])
        .track_pointer()
        .aria_role(Role::MultilineTextInput)
        .aria_label(name)
        .aria_value(Visible(&s.file.page.rows))
        .response();
    editor_input(s, ui, &area, now);
    let mut caret = s.file.cursor_rect();
    caret.x += GUTTER;
    ui.set_ime_caret(&area, caret);
    area
}
pub fn file_rect(mut body: Rect) -> Rect {
    body.x += GUTTER;
    body.w = (body.w - GUTTER).max(1.);
    body
}
fn editor_input(s: &mut State, ui: &mut Ui<'_>, area: &Response, now: u64) {
    let msg = |action| Msg::File(FileMsg::Input(action));
    let p = &s.file.page;
    let (focused, drag, due) = (p.focused, p.drag.map(|d| (d.x, d.y)), p.scroll_ns);
    let active = area.focused() && s.front && s.git.untrusted.is_empty();
    if active != focused {
        s.send(msg(EditorMsg::Focus(active)))
    }
    if area.hovered() {
        ui.set_cursor(cpui::CursorIcon::Text)
    }
    let input = ui.input();
    if area.hovered() && (input.scroll != 0. || input.scroll_x != 0.) {
        let (x, y) = (input.scroll_x, input.scroll);
        s.send(Msg::File(FileMsg::Wheel(x, y)));
    }
    if let Some((x, y)) = ui.pointer() {
        let rect = area.rect();
        let x = x - rect.x - GUTTER;
        let y = y - rect.y;
        if input.pressed && area.pressed() {
            s.send(msg(EditorMsg::Down(x, y, area.clicks(), input.shift)))
        } else if drag.is_some_and(|old| old != (x, y)) && !input.cancel {
            s.send(msg(EditorMsg::Drag(x, y)))
        }
    }
    if area.released() || drag.is_some() && (input.cancel || input.released || !input.down) {
        s.send(msg(EditorMsg::Release))
    } else if drag.is_some() && due != 0 && active {
        ui.request_repaint_after(Duration::from_nanos(due.saturating_sub(now)));
    }
    if !active {
        return;
    }
    let Some(ime) = ui.ime_on(area) else { return };
    let text = ime.text();
    if !text.is_empty() {
        s.send(msg(EditorMsg::Type(text.into(), now)))
    }
    let marked = ime.preedit();
    let caret = ime.preedit_cursor().map_or(marked.len(), |r| r.end);
    let (old, cursor) = (&s.file.page.marked, s.file.page.cursor);
    if old != marked || !marked.is_empty() && cursor != caret {
        s.send(msg(EditorMsg::Mark(marked.into(), caret, now)))
    }
    let mut composing = false;
    for &key in &ui.input().shortcuts {
        if !text.is_empty()
            && (key.key == KeyCode::Named(Key::Space)
                || ime.pasted() && key == Shortcut::command('v'))
        {
            continue;
        }
        match file_key(s, key.key, key.mods, now) {
            Reply::Send(m) => s.send(m),
            // The window has already read the keys that this area does not claim.
            Reply::Pass if ui.shortcut_pressed(key) => {}
            Reply::Pass => {
                if let Some(m) = window_keys(s, key) {
                    s.send(m)
                }
            }
            Reply::Take => composing = true,
        }
    }
    if composing {
        ui.take_key(Key::Escape);
    }
}

fn colour(p: &Palette, slot: usize) -> Color {
    let rgba = p.rgba[slot];
    Color::hex(rgba >> 8).alpha((rgba & 255) as f32 / 255.)
}
fn baseline(frame: &Frame<'_>, font: Font, h: f32) -> f32 {
    let metrics = frame.metrics(font);
    ((h + metrics.ascent - metrics.descent) * 0.5).round()
}
fn highlight(
    frame: &mut Frame<'_>,
    clip: Rect,
    mut rect: Rect,
    accent: Color,
    composing: bool,
    opacity: f32,
) {
    let fill = if composing {
        rect.y += rect.h - 2.;
        rect.h = 1.;
        accent
    } else {
        accent.alpha(opacity)
    };
    frame.rect(rect.intersect(clip), fill)
}
fn cursor(frame: &mut Frame<'_>, clip: Rect, mut rect: Rect, accent: Color) {
    rect.x += clip.x;
    rect.y += clip.y;
    frame.rect(rect.intersect(clip), accent)
}

pub fn paint_file(s: &State, frame: &mut Frame<'_>, rect: Rect) {
    let palette = s.palette(s.is_dark());
    let accent = colour(&palette, 9);
    let f = &s.file;
    let p = &f.page;
    if !f.message.is_empty() {
        let message = tr(&f.message);
        let font = Font::ui(13.);
        let left = rect.x + ((rect.w - frame.measure(font, message)) * 0.5).max(0.);
        frame.text(
            font,
            (left, rect.y + baseline(frame, font, rect.h)),
            message,
            colour(&palette, 7),
            rect,
        );
        return;
    }
    let clip = file_rect(rect);
    let num = Font::mono(11.);
    let num_y = baseline(frame, num, p.row_h);
    let base = baseline(frame, p.font, p.row_h);
    let a = f.doc.sel.start();
    let composing = !p.marked.is_empty();
    let b = if composing {
        Position {
            row: a.row,
            col: a.col + p.marked.len(),
        }
    } else {
        f.doc.sel.end()
    };
    for (k, row) in p.rows.iter().enumerate() {
        let i = p.drawn + k;
        let y = clip.y + k as f32 * p.row_h;
        let mark = p.mark == Some(i);
        let number = (i + 1).to_string();
        let left = rect.x + 56. - frame.measure(num, &number);
        frame.text(
            num,
            (left, y + num_y),
            &number,
            if mark { accent } else { colour(&palette, 8) },
            rect,
        );
        if mark {
            frame.rect(
                Rect::new(clip.x, y, clip.w, p.row_h).intersect(clip),
                colour(&palette, 2),
            )
        }
        let x = clip.x + row.offset - p.left;
        let m = &row.metrics;
        if a.row <= i && i <= b.row && a != b {
            let l = if i == a.row { m.x(a.col) } else { 0. };
            let h = if i == b.row {
                m.x(b.col)
            } else {
                m.x(m.end()) + 5.
            };
            highlight(
                frame,
                clip,
                Rect::new(x + l.min(h), y, (h - l).abs(), p.row_h),
                accent,
                composing,
                0.14,
            );
        }
        for span in &row.spans {
            let Some(text) = row.text.get(span.from..span.to) else {
                continue;
            };
            let left = x + m.x(m.from + span.from);
            if text.is_empty() || left >= clip.x + clip.w || x + m.x(m.from + span.to) <= clip.x {
                continue;
            }
            let slot = match span.colour {
                Pigment::Plain => 5,
                Pigment::Keyword => 18,
                Pigment::Type => 16,
                Pigment::Call => 17,
                Pigment::Literal => 19,
                Pigment::Number => 20,
                Pigment::Comment => 7,
            };
            frame.text(p.font, (left, y + base), text, colour(&palette, slot), clip);
        }
    }
    if p.focused && (f.doc.sel.empty() || composing) {
        cursor(frame, clip, f.cursor_rect(), accent)
    }
}
pub fn prompt_hint(s: &State) -> String {
    if s.sending.revision.is_some() {
        t!("Edit queued prompt").into()
    } else if let Some(text) = s.suggestion() {
        text.into()
    } else if s.current.is_none() && s.setup.folder.is_empty() {
        t!("Choose a folder first").into()
    } else if s.halting() {
        t!(
            "Press {keys} again to stop",
            keys = shortcut(s, "Close or stop")
        )
    } else if s.current.is_some_and(|id| s.stage.question(id).is_some()) {
        t!("Waiting for your answer").into()
    } else if s.current.is_some_and(|id| s.stage.busy(id)) {
        t!("Queue a prompt").into()
    } else if !s.setup.workflow.is_empty() {
        t!("Run {name}", name = s.setup.workflow)
    } else if s.setup.orchestra {
        t!("Describe the piece").into()
    } else if s.lead_offered() {
        t!("Ask {name}", name = s.settings.label(s.setup.lead()))
    } else if s.pinned() {
        t!("The account of this project is not available").into()
    } else if s.agents_in(&s.setup.folder).next().is_some() {
        t!("Choose another agent").into()
    } else {
        t!("Add an agent first").into()
    }
}
