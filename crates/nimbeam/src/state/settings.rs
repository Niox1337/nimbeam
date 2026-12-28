use crate::*;
use nimbeam_core::{
    Appearance, Mode, Shortcuts, Theme, Thread, archived, delete_archived, restore_archived,
};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Section {
    #[default]
    General,
    Appearance,
    Agents,
    Notifications,
    Shortcuts,
    Archive,
    About,
}
pub const SECTIONS: [Section; 7] = [
    Section::General,
    Section::Appearance,
    Section::Agents,
    Section::Notifications,
    Section::Shortcuts,
    Section::Archive,
    Section::About,
];
impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Agents => "Agents",
            Self::Notifications => "Notifications",
            Self::Shortcuts => "Shortcuts",
            Self::Archive => "Archive",
            Self::About => "About",
        }
    }
    pub fn scroll_name(self) -> &'static str {
        if self == Self::Agents {
            "settings"
        } else {
            self.label()
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Folder,
    Mode,
    Send,
    Editor,
    Theme,
    LightTheme,
    DarkTheme,
    Accent,
    InterfaceFont,
    TextFont,
    CodeFont,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Confirmation {
    Delete(u64),
    /// Archives a conversation whose services still run.
    Archive(u64),
    Quit,
    Bypass,
    Shortcuts,
    ResetAppearance,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsWork {
    Load,
    Editors,
    Folder,
    Reveal,
    RevealConfig,
    Restore(u64),
    Delete(u64),
}
pub struct SettingsPage {
    pub config: ConfigPage,
    pub filter: String,
    pub recorder: Option<Recorder>,
    pub shortcut_notice: String,
    pub section: Section,
    pub menu: Option<Setting>,
    pub confirm: Option<Confirmation>,
    pub work: Option<SettingsWork>,
    pub archive: Vec<Thread>,
    pub editors: Vec<String>,
    pub data: String,
    pub launch: Option<String>,
    pub last_folder: String,
    pub badged: bool,
}
impl Default for SettingsPage {
    fn default() -> Self {
        Self {
            config: ConfigPage::default(),
            filter: String::new(),
            recorder: None,
            shortcut_notice: String::new(),
            section: Section::General,
            menu: None,
            confirm: None,
            work: None,
            archive: Vec::new(),
            editors: Vec::new(),
            data: String::new(),
            launch: None,
            last_folder: String::new(),
            badged: true,
        }
    }
}
pub enum Preference {
    Shortcut(BindingEdit),
    Show(Section),
    Menu(Setting),
    ChooseFolder,
    LastFolder,
    Mode(Mode),
    DisableBypass,
    Send(bool),
    Editor(String),
    Theme(Theme),
    Size(u64),
    Appearance(Setting, String),
    FontSize(Setting, u64),
    Filter(String),
    ConfirmDelete,
    ConfirmQuit,
    Asks,
    Ends,
    Badge,
    Reveal,
    OpenConfig,
    RevealConfig,
    RestoreConfig,
    Restore(u64),
    Ask(Confirmation),
    Confirm(Confirmation),
}
impl State {
    pub fn dismiss_settings(&mut self) {
        self.page.recorder = None;
        self.pictures.edit = None;
        self.pictures.choose = false;
        self.page.menu = None;
        self.page.confirm = None
    }
    pub fn show_section(&mut self, section: Section) {
        let same = self.in_settings && self.page.section == section;
        self.dismiss_settings();
        self.choosing = false;
        self.popup = None;
        self.naming = None;
        if section == Section::Appearance {
            self.design.refresh = true
        }
        if same {
            return;
        }
        self.held = None;
        self.in_settings = true;
        self.page.section = section;
        self.find = section == Section::Agents;
        self.page.archive = Vec::new();
        self.page.work = match section {
            Section::Archive => Some(SettingsWork::Load),
            Section::General => Some(SettingsWork::Editors),
            _ => None,
        }
    }
    pub fn defaults(&mut self) {
        self.setup.mode = self.settings.prefs.mode.allowed(false);
        self.setup.folder = self.page.launch.take().unwrap_or_else(|| self.new_folder())
    }
    pub fn new_folder(&self) -> String {
        if self.settings.prefs.folder.is_empty() {
            self.page.last_folder.clone()
        } else {
            self.settings.prefs.folder.clone()
        }
    }
    fn default_folder(&mut self, path: String) {
        self.settings.prefs.folder = path;
        if self.current.is_none() {
            let folder = self.new_folder();
            self.choose_draft(&folder)
        }
        self.save_settings = true
    }
}
pub fn preference(s: &mut State, action: Preference) {
    let confirm = s.page.confirm;
    match action {
        Preference::Filter(change) => {
            s.design.field = change;
            return;
        }
        Preference::Shortcut(edit) => return edit_binding(s, edit),
        _ => s.dismiss_settings(),
    }
    let prefs = &mut s.settings.prefs;
    match action {
        Preference::Filter(_) | Preference::Shortcut(_) => return,
        Preference::Show(section) => return s.show_section(section),
        Preference::Menu(setting) => {
            s.page.menu = Some(setting);
            s.design.first = 0;
            if matches!(
                setting,
                Setting::Accent | Setting::InterfaceFont | Setting::TextFont | Setting::CodeFont
            ) {
                s.design.field = if setting == Setting::Accent {
                    accent_hex(s)
                } else {
                    String::new()
                };
                s.focus = Some(Focus::Menu("input"))
            }
            return;
        }
        Preference::ChooseFolder => {
            s.page.work = Some(SettingsWork::Folder);
            return;
        }
        Preference::LastFolder => s.default_folder(String::new()),
        Preference::Mode(mode) => {
            if !offered_modes(s, true).contains(&mode) {
                return;
            }
            s.settings.prefs.mode = mode;
            if s.current.is_none() {
                s.setup.mode = mode
            }
        }
        Preference::DisableBypass => allow_bypass(s, false),
        Preference::Send(cmd) => s.settings.send_preset(cmd),
        Preference::Editor(name) => prefs.editor = name,
        Preference::Theme(theme) => prefs.theme = theme,
        Preference::Appearance(setting, value) => set_appearance(s, setting, value),
        Preference::FontSize(setting, size) => match setting {
            Setting::InterfaceFont => s.settings.appearance.interface_size = size.clamp(11, 15),
            Setting::CodeFont => s.settings.appearance.code_size = size.clamp(11, 17),
            _ => {}
        },
        Preference::Size(size) => prefs.text_size = size.clamp(12, 18),
        Preference::ConfirmDelete => prefs.confirm_delete = !prefs.confirm_delete,
        Preference::ConfirmQuit => prefs.confirm_quit = !prefs.confirm_quit,
        Preference::Asks => prefs.notify_asks = !prefs.notify_asks,
        Preference::Ends => prefs.notify_ends = !prefs.notify_ends,
        Preference::Badge => prefs.badge = !prefs.badge,
        Preference::OpenConfig => {
            s.page.config.open = true;
            s.reading.pending = true;
            return;
        }
        Preference::RevealConfig => {
            s.page.work = Some(SettingsWork::RevealConfig);
            return;
        }
        Preference::RestoreConfig => {
            s.page.config.restore = !s.page.config.problem.is_empty();
            return;
        }
        Preference::Reveal => {
            s.page.work = Some(SettingsWork::Reveal);
            return;
        }
        Preference::Restore(id) => {
            s.page.work = Some(SettingsWork::Restore(id));
            return;
        }
        Preference::Ask(what) => {
            if let Confirmation::Delete(id) = what
                && !prefs.confirm_delete
            {
                s.page.work = Some(SettingsWork::Delete(id))
            } else {
                s.popup = None;
                s.naming = None;
                s.choosing = false;
                s.page.confirm = Some(what);
                s.focus = Some(Focus::Menu("cancel"))
            }
            return;
        }
        Preference::Confirm(what) => {
            if confirm != Some(what) {
                return;
            }
            match what {
                Confirmation::Bypass => allow_bypass(s, true),
                Confirmation::ResetAppearance => {
                    s.settings.appearance = Appearance::default();
                    prefs.theme = Theme::System;
                    prefs.text_size = 14;
                    s.save_settings = true
                }
                Confirmation::Quit => s.quit = true,
                Confirmation::Archive(id) => archive_thread(s, id),
                Confirmation::Shortcuts => {
                    s.settings.shortcuts = Shortcuts::default();
                    s.save_settings = true
                }
                Confirmation::Delete(id) => s.page.work = Some(SettingsWork::Delete(id)),
            }
            return;
        }
    }
    s.save_settings = true
}
#[cfg(not(windows))]
fn installed_editors() -> Vec<String> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let mut dirs = vec![std::path::PathBuf::from("/Applications")];
    if let Some(home) = std::env::home_dir() {
        dirs.push(home.join("Applications"))
    }
    [
        "Visual Studio Code",
        "Cursor",
        "Zed",
        "Xcode",
        "Sublime Text",
    ]
    .into_iter()
    .filter(|name| dirs.iter().any(|d| d.join(format!("{name}.app")).is_dir()))
    .map(str::to_owned)
    .collect()
}
pub enum SettingsResult {
    Editors(Vec<String>),
    Load(Vec<Thread>, bool),
    Restore(Box<Thread>),
    Delete(u64, Option<String>),
    Notice(&'static str),
}
pub fn settings_work(
    s: &mut State,
    dir: &str,
    job: &mut Option<Worker<SettingsResult>>,
    ui: &mut cpui::Ui<'_>,
    notify: &Notify,
) {
    use cpui::{FileDialog, FileDialogOutcome};
    if let Some(outcome) = ui.file_dialog_outcome("default_folder") {
        match outcome {
            FileDialogOutcome::Chosen(paths) => {
                if let Some(path) = paths.first().and_then(|p| p.to_str()) {
                    s.default_folder(path.into())
                }
            }
            FileDialogOutcome::Unavailable => s.notice = "Could not open the folder picker.".into(),
            _ => {}
        }
    }
    if let Some(worker) = job {
        match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => s.notice = "Could not finish the folder action.".into(),
            Ok(result) => match result {
                SettingsResult::Editors(list) => s.page.editors = list,
                SettingsResult::Load(list, skipped) => {
                    if s.in_settings && s.page.section == Section::Archive {
                        s.page.archive = list;
                        if skipped {
                            s.notice = "Some archived threads could not be read.".into()
                        }
                    }
                }
                SettingsResult::Restore(t) => {
                    s.page.archive.retain(|a| a.id != t.id);
                    s.inbox.forget(t.id);
                    restore_mark(&mut s.unread, &t);
                    if s.stage.find(t.id).is_none() {
                        s.stage.restore(*t)
                    }
                }
                SettingsResult::Delete(id, home) => {
                    if !s.skipped.folder && !s.skipped.files.contains(&format!("{id}.json")) {
                        if let Some(folder) = home {
                            s.history.forget(id, &folder)
                        }
                        forget_draft(s, dir, id)
                    }
                    s.page.archive.retain(|t| t.id != id)
                }
                SettingsResult::Notice(message) => {
                    if !message.is_empty() {
                        s.notice = message.into()
                    }
                }
            },
        }
        *job = None
    }
    let Some(work) = s.page.work.take() else {
        return;
    };
    if work == SettingsWork::Folder {
        let mut dialog = FileDialog::open_folder().title("Choose");
        if !s.settings.prefs.folder.is_empty() {
            dialog = dialog.directory(&s.settings.prefs.folder)
        }
        ui.show_file_dialog("default_folder", dialog);
        return;
    }
    let mut thread = None;
    if let SettingsWork::Restore(id) | SettingsWork::Delete(id) = work {
        let Some(t) = s.page.archive.iter().find(|t| t.id == id) else {
            return;
        };
        if s.stage.find(id).is_some() {
            s.notice = "Could not restore this thread.".into();
            return;
        }
        thread = Some(t.clone())
    }
    let dir = dir.to_owned();
    let data = s.page.data.clone();
    let result = Worker::start(notify, move || {
        use SettingsResult::*;
        match work {
            SettingsWork::Editors => Editors(installed_editors()),
            SettingsWork::Load => {
                let (list, skipped) = archived(&dir);
                Load(list, skipped)
            }
            SettingsWork::RevealConfig => Notice(if reveal(&format!("{data}/config.json")) {
                ""
            } else {
                "Could not reveal config.json."
            }),
            SettingsWork::Reveal => {
                Notice(if std::fs::create_dir_all(&data).is_ok() && reveal(&data) {
                    ""
                } else {
                    "Could not reveal the data folder."
                })
            }
            SettingsWork::Restore(id) => {
                if let Some(t) = thread
                    && restore_archived(&dir, id).is_ok()
                {
                    Restore(Box::new(t))
                } else {
                    Notice("Could not restore this thread.")
                }
            }
            SettingsWork::Delete(id) => {
                if delete_archived(&dir, id).is_ok() {
                    Delete(id, thread.map(|t| t.home().into()))
                } else {
                    Notice("Could not delete this thread.")
                }
            }
            SettingsWork::Folder => Notice(""),
        }
    });
    match result {
        Ok(w) => *job = Some(w),
        Err(_) => s.notice = "Could not finish the folder action.".into(),
    }
}
