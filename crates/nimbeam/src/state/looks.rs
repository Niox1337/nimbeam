use super::*;
use nimbeam_core::{ReduceMotion, Theme};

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
        self.settings.appearance.sidebar_width()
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
