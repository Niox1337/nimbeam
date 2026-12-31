use super::palettes::*;
use super::terminal::colors::{MINIMUM_CONTRAST, contrast};
use cpui::{
    Color, Element, Font, FontKind, FontSet, FontSpec, FontStack, FontSystem, FontWeight,
    GenericFamily, Text, Theme, Ui,
};
use cpui_render::Renderer;
use nimbeam_core::{Appearance, ReduceMotion};
use std::{collections::HashMap, path::PathBuf, sync::OnceLock};

pub(super) const QUICK: f32 = 0.12;
pub(super) const PANEL: f32 = 0.20;
pub(super) const CLOSE: f32 = 0.15;

// Normalise the exponential curve to land exactly on both endpoints.
pub(super) fn ease_out(t: f32) -> f32 {
    (1. - (-7. * t.clamp(0., 1.)).exp2()) * (128. / 127.)
}

pub trait AppearanceExt {
    fn reduced(&self, still: bool) -> bool;
    fn palette(&self, dark: bool, own: &[Swatch]) -> Palette;
    fn sidebar_width(&self) -> f32;
    fn line_factor(&self) -> f32;
    fn interface_points(&self) -> f32;
    fn code_points(&self) -> f32;
}
impl AppearanceExt for Appearance {
    fn reduced(&self, still: bool) -> bool {
        match self.reduce_motion {
            ReduceMotion::System => still,
            ReduceMotion::On => true,
            ReduceMotion::Off => false,
        }
    }
    fn palette(&self, dark: bool, own: &[Swatch]) -> Palette {
        let (name, values) = if dark {
            (&self.dark_theme, &self.colors.dark)
        } else {
            (&self.light_theme, &self.colors.light)
        };
        let mut p = palette(name, dark, own);
        p.override_colors(values);
        p
    }
    fn sidebar_width(&self) -> f32 {
        self.sidebar_width.clamp(200, 360) as f32
    }
    fn line_factor(&self) -> f32 {
        self.line_height.clamp(0.95, 1.4) as f32
    }
    fn interface_points(&self) -> f32 {
        self.interface_size.clamp(11, 15) as f32
    }
    fn code_points(&self) -> f32 {
        self.code_size.clamp(11, 17) as f32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Regular,
    Medium,
    Semibold,
    Mono,
}

pub struct Look {
    pub dark: bool,
    pub revision: u64,
    pub reduced: bool,
    pub side: f32,
    /// The width of the content.
    pub page: f32,
    /// The radius of the corners the window draws, 0 where the system draws them.
    pub corner: f32,
    pub column: f32,
    pub size: f32,
    pub fonts: FontSet,
    pub shortcuts: HashMap<String, String>,
    pub logos: super::logos::Logos,
    palette: Palette,
    interface_points: f32,
    code_points: f32,
    line_factor: f32,
    corner_radius: f32,
    density: f32,
    text: FontKind,
    code_font: bool,
    interface_file: bool,
    text_file: bool,
}

fn font_path(name: &str) -> bool {
    name.contains('/') || cfg!(windows) && name.contains('\\')
}
/// An installed font with the icons that prompts and command line tools use.
fn icon_font() -> Option<FontSpec> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    let find = || {
        let folder =
            |base: &str, rest: &str| Some(PathBuf::from(std::env::var_os(base)?).join(rest));
        let folders = if cfg!(windows) {
            [
                folder("LOCALAPPDATA", "Microsoft/Windows/Fonts"),
                folder("WINDIR", "Fonts"),
            ]
        } else {
            [
                folder("HOME", "Library/Fonts"),
                Some("/Library/Fonts".into()),
            ]
        };
        let files = folders
            .into_iter()
            .flatten()
            .filter_map(|f| f.read_dir().ok());
        let rank = |path: &PathBuf| {
            let name = path.file_stem()?.to_str()?.strip_suffix("-Regular")?;
            Some(if name == "SymbolsNerdFontMono" {
                0
            } else if name.ends_with("NerdFontMono") {
                1
            } else if name.contains("NerdFont") {
                2
            } else {
                return None;
            })
        };
        let files = files.flatten().flatten().map(|entry| entry.path());
        let ranked = files.filter_map(|path| Some((rank(&path)?, path)));
        ranked.min().map(|(_, path)| path)
    };
    let face = FontSpec::Path(FOUND.get_or_init(find).clone()?);
    face.check().is_ok().then_some(face)
}
fn bind_face(spec: &str) -> Option<FontSpec> {
    if spec.is_empty() {
        return None;
    }
    let face = if font_path(spec) {
        FontSpec::Path(spec.into())
    } else {
        FontSpec::Name(spec.into())
    };
    (spec.len() <= 4096
        && !spec.contains('\0')
        && (!font_path(spec)
            || std::fs::metadata(spec)
                .is_ok_and(|m| m.is_file() && (12..=67108864).contains(&m.len())))
        && face.check().is_ok())
    .then_some(face)
}
/// Gives these fonts to everything that shares the font system of the window.
pub fn bind_fonts(ui: &Ui<'_>, fonts: &FontSet) -> bool {
    Renderer::offscreen(1., 1., 1., Color::hex(0xffffff)).is_ok_and(|mut renderer| {
        renderer.set_font_system(ui.font_system().clone());
        renderer.set_fonts(fonts).is_ok()
    })
}

impl Look {
    pub fn of(a: &Appearance, dark: bool, text_size: u64, own: &[Swatch]) -> Self {
        let mut fonts = FontSet::default();
        let interface = bind_face(&a.interface_font);
        let interface_file = interface.is_some() && font_path(&a.interface_font);
        let body = bind_face(&a.text_font);
        let text_file = body.is_some() && font_path(&a.text_font);
        let text = if interface.is_none() && body.is_none() {
            FontKind::Ui
        } else {
            let faces = body.unwrap_or(FontSpec::Generic(GenericFamily::SystemUi));
            fonts.add(FontStack::proportional(vec![faces]))
        };
        fonts.ui.extend(interface);
        fonts.mono.extend(bind_face(&a.code_font));
        let code_font = !fonts.mono.is_empty();
        if let Some(icons) = icon_font() {
            let usual = if cfg!(windows) {
                ["Cascadia Mono", "Consolas"]
            } else {
                ["SF Mono", "Menlo"]
            };
            fonts
                .mono
                .extend(usual.map(|name| FontSpec::Name(name.into())));
            fonts.mono.push(icons)
        }
        Self {
            dark,
            revision: 0,
            reduced: a.reduced(false),
            side: a.sidebar_width() + 1.,
            page: 0.,
            corner: 0.,
            column: a.column_width.clamp(440, 1440) as f32,
            size: text_size.clamp(12, 18) as f32,
            fonts,
            shortcuts: HashMap::new(),
            logos: Default::default(),
            palette: a.palette(dark, own),
            interface_points: a.interface_points(),
            code_points: a.code_points(),
            line_factor: a.line_factor(),
            corner_radius: a.corner_radius.clamp(0., 1.5) as f32,
            density: match a.density.as_str() {
                "compact" => 0.875,
                "roomy" => 1.125,
                _ => 1.,
            },
            text,
            code_font,
            interface_file,
            text_file,
        }
    }
    pub fn accent_hex(&self) -> String {
        let value = self.palette.rgba[ACCENT.slot as usize];
        if value & 255 == 255 {
            format!("#{:06x}", value >> 8)
        } else {
            format!("#{value:08x}")
        }
    }
    pub fn spacing(&self, points: f32) -> f32 {
        if self.density == 1. {
            points
        } else {
            (points * self.density).round()
        }
    }
    pub fn radius(&self, points: f32) -> f32 {
        points * self.corner_radius
    }
    pub fn color(&self, tone: Tone) -> Color {
        colour(self.palette.rgba[tone.slot as usize])
    }
    pub fn foreground(&self, tone: Tone) -> Color {
        let color = self.color(tone);
        if tone == ACCENT {
            let paper = self.color(PAPER);
            if contrast(paper, paper.mix(color, color.a)) < 3. {
                return self.color(INK);
            }
        }
        color
    }
    /// The ground of a chosen or pressed row, which is LINE unless text is unreadable on it.
    pub fn chosen(&self) -> Tone {
        let line = self.color(LINE);
        let ground = self.color(PAPER).mix(line, line.a);
        if contrast(self.color(INK), ground) < MINIMUM_CONTRAST {
            HOVER
        } else {
            LINE
        }
    }
    pub fn font(&self, points: f32, face: Face, conversation: bool) -> Font {
        let (kind, size, file) = if face == Face::Mono {
            (FontKind::Mono, points + self.code_points - 13., false)
        } else if conversation {
            (self.text, points, self.text_file)
        } else {
            (
                FontKind::Ui,
                points + self.interface_points - 13.,
                self.interface_file,
            )
        };
        let weight = match face {
            _ if file => FontWeight::NORMAL,
            Face::Medium => FontWeight::MEDIUM,
            Face::Semibold => FontWeight::SEMIBOLD,
            _ => FontWeight::NORMAL,
        };
        Font::new(kind, size).weight(weight)
    }
    fn custom(&self, font: Font) -> bool {
        match font.kind {
            FontKind::Ui => !self.fonts.ui.is_empty(),
            FontKind::Mono => self.code_font,
            _ => true,
        }
    }
    pub fn pitch(&self, fonts: &FontSystem, font: Font) -> f32 {
        let natural = if self.custom(font) {
            let m = fonts.metrics(font);
            (m.ascent + m.descent).clamp(font.size, 1.55 * font.size)
        } else {
            font.size * 1.17773
        };
        natural * self.line_factor
    }
    pub fn line_height(&self, fonts: &FontSystem, font: Font) -> f32 {
        self.pitch(fonts, font)
            .ceil()
            .max((font.size * 1.22).ceil())
            .min(font.size * 2.1)
    }
    pub fn theme(&self) -> Theme {
        let c = |tone| self.color(tone);
        let base = if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        let accent = c(ACCENT);
        let danger = c(FAULT);
        let size = self.interface_points;
        Theme {
            background: c(PAPER),
            surface: c(PAPER),
            foreground: c(INK),
            muted: c(HOVER),
            muted_foreground: c(SOFT),
            border: c(LINE),
            border_strong: c(OFF),
            accent,
            accent_hover: accent.mix(c(INK), 0.08),
            accent_active: accent.mix(c(INK), 0.16),
            accent_foreground: c(PAPER),
            switch_thumb_off: c(KNOB),
            secondary: c(MIST),
            secondary_foreground: c(INK),
            danger,
            danger_hover: danger.mix(c(INK), 0.08),
            danger_active: danger.mix(c(INK), 0.16),
            danger_foreground: c(PAPER),
            success: c(DONE),
            success_foreground: c(PAPER),
            warning: c(WAIT),
            warning_foreground: c(PAPER),
            ring: accent,
            shadow: Color::hex(0).alpha(0.16),
            tooltip: c(INK),
            tooltip_foreground: c(PAPER),
            selection: accent.alpha(accent.a * 0.22),
            font_size: size,
            font_size_sm: size - 1.,
            font_size_heading: size + 1.,
            font_size_title: size + 3.,
            radius_sm: self.radius(4.),
            radius: self.radius(7.),
            radius_lg: self.radius(11.),
            control_height_sm: 26.,
            control_height: 30.,
            control_height_lg: self.spacing(40.),
            row_height: 30.,
            spacing: self.spacing(6.),
            motion: if self.reduced { 0. } else { QUICK },
            ..base
        }
    }
}

pub fn caption<'u, 'a>(
    ui: &'u mut Ui<'a>,
    look: &Look,
    text: &str,
    size: f32,
    face: Face,
    tone: Tone,
) -> Element<'u, 'a, Text> {
    let f = look.font(size, face, false);
    ui.text(text)
        .font(f.kind)
        .font_weight(f.weight)
        .text_size(f.size)
        .text_color(look.foreground(tone))
        .truncate()
}
pub fn ink<'u, 'a>(
    ui: &'u mut Ui<'a>,
    look: &Look,
    text: &str,
    size: f32,
    face: Face,
    tone: Tone,
    conversation: bool,
) -> Element<'u, 'a, Text> {
    let f = look.font(size, face, conversation);
    let height = look.line_height(ui.font_system(), f);
    ui.text(text)
        .font(f.kind)
        .font_weight(f.weight)
        .text_size(f.size)
        .line_height(height)
        .text_color(look.foreground(tone))
}
