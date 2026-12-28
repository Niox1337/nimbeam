use cpui::{Monitor, Options, Ui};

/// Where the window stands on the screen, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowPlace {
    pub position: Option<(f32, f32)>,
    pub size: (f32, f32),
    pub maximized: bool,
    /// The height of the terminal panel.
    #[serde(default)]
    pub terminal: Option<f32>,
}

/// Keeps the place of the window from one start to the next.
#[derive(Default)]
pub struct Placing {
    saved: Option<WindowPlace>,
    now: Option<WindowPlace>,
}

fn path() -> String {
    format!("{}/window.json", nimbeam_core::data_dir())
}

impl Placing {
    pub fn load() -> Self {
        let saved = std::fs::read(path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self { saved, now: saved }
    }

    pub fn terminal(&self) -> Option<f32> {
        self.saved?.terminal
    }

    /// Opens the window as it was left, or with `options` as they are the first time.
    pub fn options(&self, options: Options) -> Options {
        let Some(place) = self.saved else {
            return options;
        };
        let options = options
            .size(place.size.0, place.size.1)
            .maximized(place.maximized);
        match place.position {
            Some((x, y)) => options.position(x, y),
            None => options,
        }
    }

    /// Follows the window. A place that is on no screen moves to the main one at the start.
    pub fn follow(&mut self, ui: &mut Ui<'_>, terminal: Option<f32>) {
        if let Some(place) = &mut self.now {
            place.terminal = terminal
        }
        let maximized = ui.window_maximized();
        if maximized {
            if let Some(place) = &mut self.now {
                place.maximized = true
            }
            return;
        }
        let place = WindowPlace {
            position: ui.window_position(),
            size: ui.window_size(),
            maximized,
            terminal,
        };
        let shown = place.position.is_none() || ui.monitors().iter().any(|m| place.is_on(m));
        if shown {
            let full = cfg!(target_os = "macos") && ui.title_bar_insets().height == 0.;
            if !full {
                self.now = Some(place)
            }
        } else if ui.elapsed().is_zero()
            && let Some(area) = ui
                .monitors()
                .iter()
                .find(|m| m.primary)
                .map(|m| m.work_area)
        {
            let (w, h) = (place.size.0.min(area.w), place.size.1.min(area.h));
            ui.set_window_size(w, h);
            ui.set_window_position(area.x + (area.w - w) / 2., area.y + (area.h - h) / 2.);
        }
    }

    pub fn save(&self) {
        if self.now != self.saved
            && let Some(place) = &self.now
            && let Ok(text) = serde_json::to_string(place)
        {
            let _ = nimbeam_core::write_whole(&path(), &text);
        }
    }
}

impl WindowPlace {
    /// Whether enough of the title bar is on the screen to drag the window by it.
    fn is_on(&self, monitor: &Monitor) -> bool {
        let Some((x, y)) = self.position else {
            return false;
        };
        let area = monitor.work_area;
        let across = (x + self.size.0).min(area.x + area.w) - x.max(area.x);
        across >= 120. && y >= area.y - 10. && y <= area.y + area.h - 30.
    }
}
