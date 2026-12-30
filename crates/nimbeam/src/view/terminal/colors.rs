//! Terminal color palette derived from the active Look theme with WCAG contrast adjustment.

use cpui::Color;
use winc_pty::protocol::Theme as PtyTheme;

use crate::view::palettes::{
    ACCENT, BYPASS, CALL, DONE, FAINT, FAULT, HOVER, INK, KEYWORD, LITERAL, OFF, PAPER, TYPE_NAME,
    WAIT,
};
use crate::view::theme::Look;

pub const MINIMUM_CONTRAST: f32 = 4.5;

// Resolved terminal UI colors derived from the active theme.
#[derive(Debug, Clone, Copy)]
pub struct TerminalPalette {
    pub bg: Color,
    pub fg: Color,
    pub cursor: Color,
    pub cursor_text: Color,
    pub selection: Color,
    pub selection_inactive: Color,
    pub accent: Color,
    pub preedit: Color,
    pub search_match: Color,
    pub search_current: Color,
    pub muted: Color,
    pub error: Color,
    pub ansi: [Color; 16],
}

impl TerminalPalette {
    pub fn from_look(look: &Look) -> Self {
        let paper = look.color(PAPER);
        let ink = look.color(INK);
        let accent = look.color(ACCENT);
        let fault = look.color(FAULT);
        let done = look.color(DONE);
        let wait = look.color(WAIT);
        let keyword = look.color(KEYWORD);
        let cyan = look.color(TYPE_NAME);
        let call = look.color(CALL);
        let literal = look.color(LITERAL);
        let bypass = look.color(BYPASS);
        let faint = look.color(FAINT);
        let hover = look.color(HOVER);
        let off = look.color(OFF);

        let ansi = if look.dark {
            let lift = |c: Color| c.mix(ink, 0.25);
            [
                hover,
                fault,
                done,
                wait,
                accent,
                keyword,
                cyan,
                ink,
                faint,
                lift(fault),
                lift(done),
                lift(wait),
                lift(accent),
                lift(call),
                lift(literal),
                ink.mix(Color::hex(0xffffff), 0.5),
            ]
        } else {
            let vivid = |c: Color| c.mix(ink, 0.12);
            [
                ink,
                fault,
                done,
                wait,
                accent,
                keyword,
                cyan,
                off,
                faint,
                vivid(fault),
                vivid(done),
                bypass,
                vivid(accent),
                call,
                literal,
                paper,
            ]
        };

        Self {
            bg: paper,
            fg: ink,
            cursor: accent,
            cursor_text: paper,
            selection: accent.alpha(accent.a * 0.24),
            selection_inactive: accent.alpha(accent.a * 0.16),
            accent,
            preedit: ink,
            search_match: wait.alpha(0.28),
            search_current: accent.alpha(0.42),
            muted: faint,
            error: fault,
            ansi,
        }
    }

    pub fn to_pty_theme(&self) -> PtyTheme {
        let mut palette = [[0u8; 3]; 16];
        for (dst, src) in palette.iter_mut().zip(self.ansi) {
            *dst = to_rgb(src);
        }
        PtyTheme {
            fg: to_rgb(self.fg),
            bg: to_rgb(self.bg),
            cursor: to_rgb(self.cursor),
            palette,
        }
    }
}

fn to_rgb(c: Color) -> [u8; 3] {
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [ch(c.r), ch(c.g), ch(c.b)]
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: Color) -> f32 {
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

/// 两个颜色的对比度（1–21，按 WCAG 2.1 的定义）。
pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// 返回调整后的 `fg`：在 `bg` 上的对比度至少为 [`MINIMUM_CONTRAST`]。
pub fn readable(fg: Color, bg: Color) -> Color {
    const WHITE: Color = Color::hex(0xFFFFFF);
    const BLACK: Color = Color::hex(0x000000);
    if fg == bg || contrast(fg, bg) >= MINIMUM_CONTRAST {
        return fg;
    }
    let lighter = luminance(fg) > luminance(bg);
    let (near, far) = if lighter {
        (WHITE, BLACK)
    } else {
        (BLACK, WHITE)
    };
    let toward =
        if contrast(near, bg) >= MINIMUM_CONTRAST || contrast(near, bg) >= contrast(far, bg) {
            near
        } else {
            far
        };
    if toward == far {
        return far;
    }
    let past = |c: Color| (luminance(c) > luminance(bg)) == (toward == WHITE);
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.0;
        let c = fg.mix(toward, mid);
        if past(c) && contrast(c, bg) >= MINIMUM_CONTRAST {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    fg.mix(toward, hi)
}
