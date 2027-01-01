use cpui::{Monitor, Options, Ui};
use std::collections::{HashMap, HashSet};
use std::thread::{self, JoinHandle};

/// Where the window stands on the screen, in logical pixels.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowPlace {
    pub position: Option<(f32, f32)>,
    pub size: (f32, f32),
    pub maximized: bool,
    /// The height of the terminal panel.
    #[serde(default)]
    pub terminal: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<u64>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub projects: HashMap<String, HashSet<crate::ProjectPart>>,
}

/// Keeps the place of the window from one start to the next.
#[derive(Default)]
pub struct Placing {
    saved: Option<WindowPlace>,
    now: Option<WindowPlace>,
    due_ns: Option<u64>,
    writing: Option<JoinHandle<bool>>,
    project_revision: u64,
}

fn path(dir: &str) -> String {
    format!("{dir}/window.json")
}

/// The thread the next start opens.
fn shown(s: &crate::State) -> Option<u64> {
    s.current.filter(|_| s.settings.prefs.thread_tabs)
}

impl Placing {
    pub fn load(dir: &str) -> Self {
        let saved: Option<WindowPlace> = std::fs::read(path(dir))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self {
            now: saved.clone(),
            saved,
            ..Self::default()
        }
    }

    pub fn terminal(&self) -> Option<f32> {
        self.saved.as_ref()?.terminal
    }

    /// Opens the window as it was left, or with `options` as they are the first time.
    pub fn options(&self, options: Options) -> Options {
        let Some(place) = &self.saved else {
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
            tabs: Vec::new(),
            current: None,
            projects: HashMap::new(),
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

    pub fn restore_tabs(&self, s: &mut crate::State, launch_folder: bool) {
        let Some(place) = &self.saved else { return };
        s.project.page.toggled.clone_from(&place.projects);
        if !s.settings.prefs.thread_tabs {
            s.tabs.hidden.clone_from(&place.tabs);
            return;
        }
        s.tabs.restore(&place.tabs, &s.stage);
        if !launch_folder && let Some(id) = place.current.filter(|&id| s.stage.find(id).is_some()) {
            let notice = std::mem::take(&mut s.notice);
            s.update(crate::Msg::Open(id));
            s.notice = notice
        }
    }

    pub fn keep_tabs(&mut self, s: &mut crate::State, now: u64) -> Option<u64> {
        let saved = self.saved.as_ref();
        let selected = saved.and_then(|p| p.current) != shown(s);
        let projects = self.project_revision != s.project.page.revision;
        if self.now.is_none() || !s.tabs.changed && !selected && !projects {
            self.due_ns = None;
            return None;
        }
        let next = now.saturating_add(1_000_000_000);
        if now >= *self.due_ns.get_or_insert(next) {
            if self.writing.as_ref().is_some_and(|w| !w.is_finished()) {
                self.due_ns = Some(next);
            } else {
                self.due_ns = None;
                s.tabs.changed = false;
                if projects || selected || saved.map_or(&[][..], |p| &p.tabs) != s.tab_ids() {
                    self.write(s);
                }
            }
        }
        self.due_ns
    }

    fn write(&mut self, s: &crate::State) {
        let failed = self
            .writing
            .take()
            .is_some_and(|w| !w.join().unwrap_or(false));
        let Some(place) = &self.now else { return };
        let snapshot = WindowPlace {
            tabs: s.tab_ids().to_vec(),
            projects: s.project.page.toggled.clone(),
            current: shown(s),
            ..*place
        };
        self.project_revision = s.project.page.revision;
        if !failed && self.saved.as_ref() == Some(&snapshot) {
            return;
        }
        let pending = snapshot.clone();
        let file = path(&s.page.data);
        self.writing = thread::Builder::new()
            .spawn(move || {
                serde_json::to_string(&pending)
                    .is_ok_and(|text| nimbeam_core::write_whole(&file, &text).is_ok())
            })
            .ok();
        if self.writing.is_some() {
            self.saved = Some(snapshot);
        }
    }

    pub fn save(&mut self, s: &crate::State) {
        self.write(s);
        if let Some(write) = self.writing.take() {
            let _ = write.join();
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

#[test]
fn hidden_tabs_survive_a_restart_and_rejoin_the_current_thread() {
    use crate::{Msg, Preference, shots, state::test_helper::TempDir};
    let dir = TempDir::new().unwrap();
    let mut s = shots::sample();
    s.page.data.clone_from(&dir.0);
    let mut place = Placing {
        now: Some(WindowPlace {
            position: None,
            size: (900., 600.),
            maximized: false,
            terminal: None,
            tabs: vec![],
            current: None,
            projects: HashMap::new(),
        }),
        ..Default::default()
    };
    s.update(Msg::Open(7));
    let due = place.keep_tabs(&mut s, 1).unwrap();
    s.update(Msg::Open(3));
    s.update(Msg::Preference(Preference::ThreadTabs));
    assert_eq!(place.keep_tabs(&mut s, due - 1), Some(due));
    assert_eq!(place.keep_tabs(&mut s, due), None);
    assert!(place.writing.take().unwrap().join().unwrap());
    assert_eq!(Placing::load(&dir.0).saved.unwrap().tabs, [7, 3]);
    assert_eq!(place.keep_tabs(&mut s, due + 1), None);
    s.update(Msg::Open(5));
    place.save(&s);

    let mut next = shots::sample();
    next.settings.prefs.thread_tabs = false;
    next.current = None;
    Placing::load(&dir.0).restore_tabs(&mut next, false);
    next.settle();
    assert_eq!(next.current, None);
    assert!(next.tabs.ids.is_empty());
    next.update(Msg::Archive(3));
    next.update(Msg::Preference(Preference::ThreadTabs));
    assert_eq!(next.tabs.ids, [7]);

    place.saved.as_mut().unwrap().current = Some(7);
    next.current = None;
    next.notice = "Config error.".into();
    place.restore_tabs(&mut next, false);
    next.settle();
    assert_eq!(next.current, Some(7));
    assert_eq!(next.notice, "Config error.");
}
