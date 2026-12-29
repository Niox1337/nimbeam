use super::*;
use nimbeam_core::{ReduceMotion, Theme};

/// The height of the bar above the content.
pub const BAR_H: f32 = 52.;
/// The room between the content and the edge of the window.
pub const SHEET_GAP: f32 = 8.;
impl State {
    pub fn is_dark(&self) -> bool {
        match self.settings.prefs.theme {
            Theme::System => self.dark,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }
    pub fn reduced(&self) -> bool {
        match self.settings.appearance.reduce_motion {
            ReduceMotion::System => self.still,
            ReduceMotion::On => true,
            ReduceMotion::Off => false,
        }
    }
    pub fn palette(&self, dark: bool) -> Palette {
        self.settings.appearance.palette(dark, &self.design.themes)
    }
    pub fn sidebar_width(&self) -> f32 {
        self.timeline
            .width
            .unwrap_or_else(|| self.settings.appearance.sidebar_width())
    }
    /// The section that opens with the settings.
    pub fn settings_section(&self) -> Section {
        let section = self.page.section;
        if section.is_page() {
            Section::General
        } else {
            section
        }
    }
    /// Whether the sidebar shows the threads instead of the settings.
    pub fn lists_threads(&self) -> bool {
        if self.in_settings {
            self.page.section.is_page()
        } else {
            !self.timeline.hidden
        }
    }
    pub fn has_side(&self) -> bool {
        self.in_settings || !self.timeline.hidden
    }
    /// The place of the content in a window of this size, once the sidebar is at rest.
    pub fn sheet(&self, w: f32, h: f32) -> cpui::Rect {
        self.sheet_beside(f32::from(self.has_side()), w, h)
    }
    /// The place of the content in this frame, which follows a moving sidebar.
    pub fn shown_sheet(&self, w: f32, h: f32) -> cpui::Rect {
        self.sheet_beside(self.shown_side(), w, h)
    }
    /// The visible share of the sidebar.
    pub fn shown_side(&self) -> f32 {
        self.side_moves.unwrap_or(f32::from(self.has_side()))
    }
    fn sheet_beside(&self, shown: f32, w: f32, h: f32) -> cpui::Rect {
        let left = SHEET_GAP + (self.sidebar_width() - SHEET_GAP) * shown;
        let (w, h) = (w - left - SHEET_GAP, h - BAR_H - SHEET_GAP);
        cpui::Rect::new(left, BAR_H, w.max(1.), h.max(1.))
    }
    pub fn line_factor(&self) -> f32 {
        self.settings.appearance.line_factor()
    }
    pub fn code_points(&self) -> u64 {
        self.settings.appearance.code_points() as u64
    }
    pub fn points(&self) -> u64 {
        self.settings.prefs.text_size.clamp(12, 18)
    }
}
