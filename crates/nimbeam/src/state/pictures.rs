use crate::*;
use cpui::Bitmap;
use nimbeam_core::Agent;
pub enum PictureAction {
    Open,
    Edit(bool),
    Choose,
    Remove,
    Fit(String),
    Area(String),
    Opacity(f64),
    Blur(f64),
}
#[derive(Default)]
pub struct PictureState {
    pub edit: Option<bool>,
    pub choose: bool,
    pub busy: bool,
    pub adjusting: bool,
    pub due_ns: u64,
    pub size: (f32, f32),
    pub loaded: Vec<LoadedPicture>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PictureUse {
    Background(bool),
    Welcome,
    Agent(Agent),
}
pub struct LoadedPicture {
    pub spec: PictureSpec,
    pub image: Option<Bitmap>,
}
impl PictureState {
    pub fn image(&self, use_for: PictureUse) -> Option<&Bitmap> {
        self.loaded
            .iter()
            .find(|i| i.spec.use_for == use_for)?
            .image
            .as_ref()
    }
}
impl State {
    pub fn background(&self, dark: bool) -> Option<&Bitmap> {
        self.pictures.image(PictureUse::Background(
            dark && !self.settings.pictures.background_dark.is_empty(),
        ))
    }
    pub fn picture_side(&self) -> f32 {
        if self.settings.pictures.background_area == "window" || self.timeline.hidden {
            0.
        } else {
            self.sidebar_width() + 1.
        }
    }
}
pub fn picture_update(s: &mut State, action: PictureAction) {
    let p = &mut s.settings.pictures;
    match action {
        PictureAction::Open => {
            s.dismiss_settings();
            s.pictures.edit = Some(s.is_dark() && !s.settings.pictures.background_dark.is_empty());
            return;
        }
        PictureAction::Edit(dark) => {
            s.pictures.edit = Some(dark);
            return;
        }
        PictureAction::Choose => {
            s.pictures.choose = true;
            return;
        }
        PictureAction::Remove => {
            if s.pictures.edit == Some(true) {
                p.background_dark.clear()
            } else {
                p.background.clear()
            }
        }
        PictureAction::Fit(fit) => p.background_fit = fit,
        PictureAction::Area(area) => p.background_area = area,
        PictureAction::Opacity(n) => p.background_opacity = n.clamp(0., 1.),
        PictureAction::Blur(n) => {
            s.pictures.adjusting = true;
            p.background_blur = n.clamp(0., 100.)
        }
    }
    s.save_settings = true
}
