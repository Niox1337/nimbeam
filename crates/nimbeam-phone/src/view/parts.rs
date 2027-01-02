//! Colours, buttons and other pieces that the pages share.

use crate::session::Session;
use cpui::{Bitmap, Color, Element, IconName, Response, Sizing, Text, Theme, Ui, accesskit::Role};
use nimbeam_link::Colors;
use nimbeam_locale::t;
use nimbeam_style::{
    logos::{Logos, PROFILE_LOGOS},
    palettes::*,
};

pub const WIDTH: f32 = 680.;
pub const EDGE: f32 = 20.;
pub const PAD: f32 = 16.;
pub const GAP: f32 = 12.;
pub const SMALL: f32 = 8.;
pub const UNIT: f32 = 4.;
pub const GROUP: f32 = 24.;
pub const BREAK: f32 = 28.;
pub const TOUCH: f32 = 44.;
pub const ACTION: f32 = 48.;
pub const ROW: f32 = 52.;
pub const SETTING: f32 = 54.;
pub const BAR: f32 = 56.;
pub const THREAD: f32 = 64.;
pub const LOGO: f32 = 24.;
pub const ICON: f32 = 22.;
pub const CHIP: f32 = 36.;
pub const ROUND: f32 = 18.;
pub const TEXT: f32 = 16.;
pub const LARGE: f32 = 22.;
pub const LARGE_LINE: f32 = 30.;
pub const NAME: f32 = 28.;
pub const SUB: f32 = 13.;
pub const CODE: f32 = 14.;
pub const READING: f32 = 25.;
pub const TITLE: f32 = 22.;
pub const SECOND: f32 = 18.;
pub const PROMPT_LINE: f32 = 23.;
pub const MONO: f32 = 20.;
pub const MOTION: f32 = 0.2;

pub struct Look {
    pub dark: bool,
    pub keyboard: f32,
    pub height: f32,
    pub shorter: bool,
    scale: f32,
    palette: Palette,
    /// Those of the computer.
    pub colors: Colors,
    logos: Logos,
    pub icon: Option<Bitmap>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            dark: false,
            keyboard: 0.,
            height: 0.,
            shorter: false,
            scale: 0.,
            palette: palette("", false, &[]),
            colors: Colors::default(),
            logos: Logos::default(),
            icon: Bitmap::from_png(include_bytes!("../../../nimbeam/assets/phone.png")).ok(),
        }
    }
}

impl Look {
    /// Takes over the appearance of the system.
    pub fn follow(&mut self, ui: &mut Ui<'_>) {
        let (dark, scale) = (ui.theme().is_dark(), ui.scale_factor());
        self.palette = shades(dark, &self.colors);
        if (dark, scale) != (self.dark, self.scale) {
            let logos = PROFILE_LOGOS.iter().map(|(_, svg)| *svg);
            self.dark = dark;
            self.scale = scale;
            self.logos = Logos::paint_logos(logos, dark, scale * 1.2);
        }
    }

    pub fn color(&self, tone: Tone) -> Color {
        let color = colour(self.palette.rgba[tone.slot as usize]);
        if tone == BYPASS && !self.dark {
            color.mix(colour(self.palette.rgba[INK.slot as usize]), 0.22)
        } else {
            color
        }
    }

    pub fn named(&self, name: &str) -> Option<Color> {
        let slot = COLOR_NAMES.iter().position(|n| *n == name)?;
        Some(colour(self.palette.rgba[slot]))
    }
}

fn shades(dark: bool, colors: &Colors) -> Palette {
    let mut palette = palette("", dark, &[]);
    palette.override_colors(if dark { &colors.dark } else { &colors.light });
    palette
}

pub fn theme(dark: bool, colors: &Colors) -> Theme {
    let palette = shades(dark, colors);
    let c = |tone: Tone| colour(palette.rgba[tone.slot as usize]);
    let base = if dark { Theme::dark() } else { Theme::light() };
    let (accent, danger) = (c(ACCENT), c(FAULT));
    Theme {
        background: c(PAPER),
        surface: c(MIST),
        foreground: c(INK),
        muted: c(HOVER),
        muted_foreground: c(SOFT),
        border: c(LINE),
        border_strong: c(OFF),
        accent,
        accent_hover: accent,
        accent_active: accent.mix(c(INK), 0.16),
        accent_foreground: c(PAPER),
        secondary: c(MIST),
        secondary_foreground: c(INK),
        danger,
        danger_hover: danger,
        danger_active: danger.mix(c(INK), 0.16),
        danger_foreground: c(PAPER),
        success: c(DONE),
        warning: c(WAIT),
        ring: accent,
        selection: accent.alpha(0.22),
        font_size: TEXT,
        font_size_sm: SUB,
        font_size_heading: TEXT,
        font_size_title: NAME,
        radius_sm: 6.,
        radius: 10.,
        radius_lg: 16.,
        control_height_sm: 36.,
        control_height: TOUCH,
        control_height_lg: 48.,
        row_height: TOUCH,
        spacing: SMALL,
        shadow: c(PAPER).alpha(0.),
        ..base
    }
}

pub fn words<'u, 'a>(
    ui: &'u mut Ui<'a>,
    look: &Look,
    text: &str,
    size: f32,
    tone: Tone,
) -> Element<'u, 'a, Text> {
    let line = if size == SUB {
        SECOND
    } else if size == CODE {
        MONO
    } else if size == NAME {
        34.
    } else if size == LARGE {
        LARGE_LINE
    } else {
        TITLE
    };
    ui.text(text)
        .text_size(size)
        .line_height(line)
        .text_color(look.color(tone))
}

/// Makes the container around it a button.
pub fn press(ui: &mut Ui<'_>, label: &str) -> Response {
    described(ui, label, "")
}

pub fn described(ui: &mut Ui<'_>, label: &str, detail: &str) -> Response {
    ui.row().absolute().inset(0).items_stretch().children(|ui| {
        let area = ui.canvas(Sizing::FILL, Sizing::FILL).focusable();
        area.aria_role(Role::Button)
            .aria_label(label)
            .aria_description(detail)
            .paint(|_| {})
    })
}

pub fn icon_button(
    ui: &mut Ui<'_>,
    look: &Look,
    icon: IconName,
    label: &str,
    tone: Tone,
) -> Response {
    let hover = look.color(HOVER);
    let area = ui.row().size(TOUCH, TOUCH).center().rounded(TOUCH / 2.);
    area.active(|s| s.bg(hover)).children(|ui| {
        if icon == IconName::More {
            ui.row().gap(UNIT).children(|ui| {
                for _ in 0..3 {
                    dot(ui, look, tone, UNIT)
                }
            })
        } else {
            ui.icon(icon).size(ICON).text_color(look.color(tone));
        }
        press(ui, label)
    })
}

pub fn dot(ui: &mut Ui<'_>, look: &Look, tone: Tone, size: f32) {
    ui.row()
        .size(size, size)
        .rounded(size / 2.)
        .bg(look.color(tone))
        .children(|_| {})
}

pub fn logo(ui: &mut Ui<'_>, look: &Look, name: &str, agent: &str, size: f32) {
    let at = PROFILE_LOGOS.iter().position(|(n, _)| *n == name);
    if let Some(image) = look.logos.logo(at.unwrap_or(usize::MAX), None) {
        ui.image(image).size(size, size).alt(agent);
    }
}

pub fn button(ui: &mut Ui<'_>, label: &str, primary: bool, on: bool) -> Response {
    let (ground, ink) = button_colours(ui.theme(), primary, on);
    ui.row()
        .w_fill()
        .min_h(TOUCH)
        .px(SMALL)
        .py(UNIT)
        .center()
        .rounded(GAP)
        .bg(ground)
        .disabled(!on)
        .children(|ui| {
            ui.text(label)
                .text_color(ink)
                .text_size(TEXT)
                .line_height(TITLE)
                .w_fill()
                .text_align(cpui::Align::Center)
                .font_semibold();
            press(ui, label)
        })
}

/// The sign of an access mode, with a mark inside when nothing is asked.
pub fn shield(ui: &mut Ui<'_>, l: &Look, bypass: bool, tone: Tone, size: f32) {
    ui.stack().size(size, size).center().children(|ui| {
        ui.icon(IconName::Shield)
            .size(size)
            .text_color(l.color(tone));
        if bypass {
            let scale = ui.theme().text_scale;
            words(ui, l, "!", size * 0.56 / scale, tone)
                .line_height(size * 0.6 / scale)
                .font_bold();
        }
    })
}
fn button_colours(t: Theme, primary: bool, on: bool) -> (Color, Color) {
    match (primary, on) {
        (true, true) => (t.accent, t.accent_foreground),
        (true, false) => (t.muted.mix(t.accent, 0.18), t.foreground),
        (false, true) => (t.muted, t.foreground),
        (false, false) => (t.muted, t.muted_foreground),
    }
}

pub fn action(ui: &mut Ui<'_>, label: &str, on: bool) -> bool {
    let (ground, ink) = button_colours(ui.theme(), true, on);
    wide(ui, label, on, ground, ink)
}
/// A button over the full width.
pub fn wide(ui: &mut Ui<'_>, label: &str, on: bool, ground: Color, ink: Color) -> bool {
    ui.row()
        .w_fill()
        .min_h(ACTION)
        .py(UNIT)
        .center()
        .rounded(14)
        .bg(ground)
        .disabled(!on)
        .children(|ui| {
            ui.text(label)
                .line_height(TITLE)
                .w_fill()
                .text_align(cpui::Align::Center)
                .font_semibold()
                .text_color(ink);
            press(ui, label).clicked() && on
        })
}

pub fn header(ui: &mut Ui<'_>, l: &Look, title: &str, project: Option<&str>) -> (bool, bool) {
    ui.row()
        .w_fill()
        .min_h(BAR)
        .px(SMALL)
        .items_center()
        .children(|ui| {
            let (icon, label) = if project.is_some() {
                (IconName::ChevronLeft, t!("Back"))
            } else {
                (IconName::Close, t!("Close"))
            };
            let back = icon_button(ui, l, icon, label, INK).clicked();
            ui.column().w_fill().items_center().children(|ui| {
                words(ui, l, title, TEXT, INK)
                    .font_semibold()
                    .w_fill()
                    .text_align(cpui::Align::Center)
                    .truncate()
                    .aria_role(Role::Heading)
                    .aria_label(title);
                if let Some(name) = project {
                    words(ui, l, name, SUB, SOFT)
                        .w_fill()
                        .text_align(cpui::Align::Center)
                        .truncate();
                }
            });
            let menu = if project.is_some() {
                icon_button(ui, l, IconName::More, t!("Menu"), INK).clicked()
            } else {
                ui.row().w(TOUCH).children(|_| {});
                false
            };
            (back, menu)
        })
}
pub fn centre(ui: &mut Ui<'_>, l: &Look, text: &str) {
    ui.column().fill().px(EDGE).center().children(|ui| {
        words(ui, l, text, TEXT, SOFT)
            .w_fill()
            .text_align(cpui::Align::Center)
            .aria_role(Role::Status)
            .aria_label(text);
    })
}
pub fn field_theme(ui: &Ui<'_>) -> Theme {
    let mut t = ui.theme();
    t.surface = t.muted;
    t.border = t.muted;
    t
}
pub fn group(ui: &mut Ui<'_>, l: &Look, text: &str) {
    ui.row().w_fill().pt(GROUP).pb(GAP).children(|ui| {
        words(ui, l, text, SUB, SOFT)
            .font_semibold()
            .aria_role(Role::Heading);
    })
}
pub fn note(ui: &mut Ui<'_>, l: &Look, s: &mut Session) {
    let Some(n) = &s.note else { return };
    if n.until <= ui.elapsed() {
        s.note = None;
        return;
    }
    ui.request_repaint_after(n.until - ui.elapsed());
    // The key keeps the focus of the widgets below when the note goes.
    ui.key("note", |ui| {
        let row = ui.row().w_fill().px(EDGE).py(SMALL).center();
        row.children(|ui| {
            words(ui, l, &n.text, CODE, if n.good { DONE } else { FAULT })
                .w_fill()
                .text_align(cpui::Align::Center)
                .aria_role(Role::Status);
        })
    })
}
pub fn ring(ui: &mut Ui<'_>, l: &Look, value: Option<u8>) {
    let spin = value.is_none();
    let size = if spin { PAD } else { LOGO };
    let start = if spin && ui.theme().motion > 0. {
        ui.request_repaint_after(std::time::Duration::from_millis(80));
        (ui.elapsed().as_millis() / 80 % 12) as f32 / 12.
    } else {
        0.
    };
    let label = value.map_or(t!("Working").into(), |v| t!("Usage {v}%", v));
    ui.canvas(size, size)
        .aria_role(Role::ProgressIndicator)
        .aria_label(label)
        .paint(|p| {
            let c = size / 2.;
            let radius = c * 0.75;
            let weight = size / 8.;
            let track = if value == Some(0) { SOFT } else { LINE };
            p.circle((c, c), radius, weight, l.color(track));
            let at = |i: usize| {
                let (sin, cos) = ((start + i as f32 / 100.) * std::f32::consts::TAU).sin_cos();
                (c + sin * radius, c - cos * radius)
            };
            for i in 0..usize::from(value.unwrap_or(25).min(100)) {
                p.line(at(i), at(i + 1), weight, l.color(ACCENT))
            }
        });
}
pub fn meter(ui: &mut Ui<'_>, l: &Look, pct: u8, pace: Option<u8>, tone: Tone, label: &str) {
    let room = ui.available_width();
    ui.row()
        .w_fill()
        .h(5)
        .rounded(3)
        .bg(l.color(LINE))
        .children(|ui| {
            ui.row()
                .w(Sizing::Percent(pct.min(100) as f32 / 100.))
                .h_fill()
                .rounded(3)
                .bg(l.color(tone))
                .children(|_| {});
            if let Some(pace) = pace {
                let x = (room - 2.) * pace.min(100) as f32 / 100.;
                let mark = ui.row().absolute().left(x).top(-3).size(2, 11);
                mark.rounded(1).bg(l.color(INK)).children(|_| {});
            }
            ui.row().absolute().inset(0).children(|ui| {
                ui.canvas(Sizing::FILL, Sizing::FILL)
                    .aria_role(Role::ProgressIndicator)
                    .aria_label(format!("{label} {pct}%"))
                    .paint(|_| {});
            })
        })
}

/// What to say about a connection that is away. Draws again when that changes.
pub fn away(ui: &mut Ui<'_>, s: &crate::session::Session) -> &'static str {
    let (text, wait) = s.away(ui.elapsed());
    if let Some(wait) = wait {
        ui.request_repaint_after(wait)
    }
    text
}

pub fn previews(ui: &mut Ui<'_>, l: &Look, d: &mut crate::session::Draft) {
    if d.photos.is_empty() {
        return;
    }
    ui.row()
        .w_fill()
        .gap(SMALL)
        .px(EDGE)
        .pb(SMALL)
        .children(|ui| {
            let mut remove = None;
            for (i, photo) in d.photos.iter().enumerate() {
                ui.stack()
                    .size(ROW, ROW)
                    .rounded(GAP)
                    .overflow_hidden()
                    .border(1, l.color(LINE))
                    .children(|ui| {
                        if let Some(preview) = &photo.preview {
                            ui.image(preview).size(ROW, ROW).alt(t!("Photo"));
                        }
                        ui.row()
                            .absolute()
                            .top(UNIT)
                            .right(UNIT)
                            .size(EDGE, EDGE)
                            .rounded(GAP)
                            .bg(l.color(PAPER))
                            .center()
                            .children(|ui| {
                                ui.icon(IconName::Close).size(PAD).text_color(l.color(INK));
                            });
                        if press(ui, &t!("Remove photo {n}", n = i + 1)).clicked() {
                            remove = Some(i)
                        }
                    })
            }
            if let Some(i) = remove {
                d.photos.remove(i);
            }
        })
}
