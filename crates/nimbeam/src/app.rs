use crate::*;
use cpui::{App, AppControl, Options, Ui, Window};
use std::{sync::Arc, time::Duration};

pub const NAME: &str = "Nimbeam";
pub const TAGLINE: &str = "Less weight. More flow.";

/// What the views remember between two passes.
pub struct Scene {
    pub look: Look,
    pub feed: Feed,
    pub prompt: PromptField,
    pub terminals: Option<terminal::Terminals>,
    revision: u64,
    scale: f32,
}

pub struct Nimbeam {
    pub s: State,
    pub scene: Scene,
    services: ServiceWork,
    work: Option<Work>,
    start: Option<(String, nimbeam_core::Config)>,
}

impl Nimbeam {
    pub fn new(s: State, start: Option<(String, nimbeam_core::Config)>) -> Self {
        Self {
            scene: Scene::new(&s),
            s,
            services: ServiceWork::default(),
            work: None,
            start,
        }
    }
    fn begin(&mut self, waker: cpui::Waker) {
        if let Some((dir, file)) = self.start.take() {
            let notify: Notify = Arc::new(move || waker.wake());
            self.scene.terminals = Some(terminal::Terminals::new(notify.clone()));
            self.s.stage.services = std::env::current_exe()
                .ok()
                .and_then(|path| Some(path.to_str()?.to_owned()))
                .and_then(|path| nimbeam_core::Services::start(path, notify.clone()).ok());
            match Work::new(dir, file, notify) {
                Ok(work) => self.work = Some(work),
                Err(_) => self.s.notice = "Could not start the background work.".into(),
            }
        }
    }
}

impl App for Nimbeam {
    fn update(&mut self, app: &mut AppControl<'_>) {
        self.begin(app.waker());
        if let Some(work) = &mut self.work {
            work.tick(&mut self.s);
            if let Some(terminals) = &mut self.scene.terminals {
                self.services.tick(&mut self.s, terminals, &work.notify)
            }
        }
        if app.windows().is_empty() || self.s.quit {
            app.quit()
        }
    }

    fn close_requested(&mut self, _: Window) -> bool {
        let s = &self.s;
        if s.quit {
            return true;
        }
        let ask = if s.file.open() {
            Msg::File(FileMsg::Quit)
        } else if s.asks_to_quit() {
            Msg::Preference(Preference::Ask(Confirmation::Quit))
        } else {
            return true;
        };
        s.send(ask);
        false
    }

    fn paint(&mut self, tag: u32, frame: &mut cpui::Frame<'_>, rect: cpui::Rect) {
        if tag == view::file::FILE_TAG {
            paint_file(&self.s, frame, rect)
        } else if tag == view::terminal::GRID_TAG
            && let (Some(id), Some(terminals)) = (self.s.current, &mut self.scene.terminals)
        {
            view::terminal::paint(terminals, &self.scene.look, id, frame, rect)
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.begin(ui.waker());
        let s = &mut self.s;
        let front = ui.window_focused();
        if front != s.front {
            s.send(Msg::Front(front))
        }
        if let Some(work) = &mut self.work {
            runtime::tall_title_bar();
            work.messages(s);
            work.window(s, ui);
            work.tick(s);
            if let Some(terminals) = &mut self.scene.terminals {
                self.services.tick(s, terminals, &work.notify)
            }
            if let Some(count) = work.badge.take() {
                if count == 0 {
                    ui.clear_badge()
                } else {
                    ui.set_badge(count)
                }
            }
            if work.polling() {
                ui.request_repaint_after(Duration::from_millis(33))
            }
        } else {
            s.settle()
        }
        let focus = s.focus.clone();
        #[cfg(windows)]
        {
            if ui.elapsed().is_zero() {
                window_icon(ui);
            }
            ui.set_appearance(match s.settings.prefs.theme {
                nimbeam_core::Theme::System => cpui::Appearance::System,
                nimbeam_core::Theme::Light => cpui::Appearance::Light,
                nimbeam_core::Theme::Dark => cpui::Appearance::Dark,
            });
        }
        self.scene.refresh(s, ui);
        window(s, ui, &mut self.scene);
        view::window::escape(s, ui);
        if s.focus == focus {
            s.focus = None
        }
        if s.waiting() {
            ui.request_repaint()
        }
        if s.quit {
            ui.quit()
        }
    }
}

impl Drop for Nimbeam {
    fn drop(&mut self) {
        if let Some(work) = &mut self.work {
            work.close(&mut self.s)
        }
    }
}

impl Scene {
    pub fn new(s: &State) -> Self {
        Self {
            look: look_of(s, 1.),
            feed: Feed::default(),
            prompt: PromptField::default(),
            terminals: None,
            revision: s.design.revision,
            scale: 1.,
        }
    }
    /// Binds the fonts and colours again after they have changed.
    fn refresh(&mut self, s: &State, ui: &mut Ui<'_>) {
        let scale = ui.scale_factor();
        if self.revision == s.design.revision && self.scale == scale && ui.elapsed().as_nanos() > 0
        {
            return;
        }
        (self.revision, self.scale) = (s.design.revision, scale);
        self.look = look_of(s, scale);
        ui.set_theme(self.look.theme());
    }
}

fn look_of(s: &State, scale: f32) -> Look {
    let dark = s.is_dark();
    let mut look = Look::of(&s.settings.appearance, dark, s.points(), &s.design.themes);
    look.reduced = s.reduced();
    look.revision = s.design.revision;
    look.logos = Logos::paint_logos(
        nimbeam_core::ENSEMBLE.iter().map(|a| a.profile().logo),
        dark,
        scale,
    );
    look
}

/// Opens the window. A folder given as the first argument is chosen for the first thread.
pub fn launch() -> Result<(), cpui::Error> {
    // SAFETY: No other thread has been started yet.
    let environment = unsafe { take_environment() }.unwrap_or_default();
    let folder = std::env::args().nth(1).filter(|a| !a.starts_with('-'));
    let folder = folder.map(|path| {
        std::fs::canonicalize(path)
            .ok()
            .and_then(|p| p.to_str().map(|p| plain(p).to_owned()))
            .unwrap_or_default()
    });
    let (s, dir, file) = start(folder, environment);
    let app = Nimbeam::new(s, Some((dir, file)));
    let size = (1080., 720.);
    #[cfg(windows)]
    let size = fitting(size);
    let options = Options::new(NAME)
        .size(size.0, size.1)
        .min_size(760, 460)
        .integrated_title_bar(true)
        .app_id("dev.nimbeam.app")
        .fonts(app.scene.look.fonts.clone())
        .theme(app.scene.look.theme());
    #[cfg(windows)]
    let options = options.centered();
    cpui::run(options, app)
}
