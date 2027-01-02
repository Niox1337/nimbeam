use super::*;
use crate::terminal::INSTALLERS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ProjectPart {
    Card,
    Description,
    Roadmap,
    Chats,
    All,
}

pub enum ProjectsMsg {
    Toggle(ProjectPart),
    Type(Option<String>, String),
    Save(Option<String>),
    Enter(String),
    Cancel(String),
    Add,
    Tick(String),
    Remove(String),
    Move(String, String, bool),
    Menu(Rect),
    Forget,
    Start,
}

#[derive(Default)]
pub struct Projects {
    pub revision: u64,
    pub toggled: HashMap<String, HashSet<ProjectPart>>,
    pub menu: Option<(String, Rect)>,
    duplicates: Vec<ProjectEdit>,
    pub skipped: Option<(String, String)>,
    pub edit: Option<ProjectEdit>,
    pub due_ns: u64,
    pub consoles: Vec<String>,
    pub console: Option<u128>,
    pub play: Option<String>,
}

pub struct ProjectEdit {
    pub folder: String,
    pub row: Option<String>,
    pub text: String,
    dirty: bool,
}

impl Projects {
    pub fn expanded(&self, folder: &str, part: ProjectPart) -> bool {
        self.toggled
            .get(folder)
            .is_some_and(|parts| parts.contains(&part))
    }

    fn active(&self, folder: &str, row: Option<&str>) -> bool {
        self.edit
            .as_ref()
            .is_some_and(|e| e.folder == folder && e.row.as_deref() == row)
    }

    pub fn duplicate(&self, folder: &str, row: &str) -> bool {
        self.duplicates
            .iter()
            .any(|e| e.folder == folder && e.row.as_deref() == Some(row))
    }

    pub fn console_id(&self, folder: &str) -> Option<u128> {
        let i = self.consoles.iter().position(|path| path == folder)?;
        Some((1u128 << 64) + i as u128)
    }

    pub fn editing(&self, folder: &str, row: Option<&str>) -> Option<&ProjectEdit> {
        self.edit
            .iter()
            .chain(&self.duplicates)
            .find(|e| e.folder == folder && e.row.as_deref() == row)
    }
}

pub(crate) fn project_mut<'a>(settings: &'a mut Settings, folder: &str) -> &'a mut Project {
    let projects = &mut settings.projects;
    let at = projects
        .iter()
        .position(|p| p.folder == folder)
        .unwrap_or_else(|| {
            projects.push(Project {
                folder: folder.into(),
                ..Default::default()
            });
            projects.len() - 1
        });
    &mut projects[at]
}

impl State {
    pub fn visible_console(&self) -> Option<u128> {
        if self.projects_open() {
            self.project.page.console
        } else if self.in_settings {
            (self.page.installs && self.page.section == Section::Agents).then_some(INSTALLERS)
        } else {
            self.current
                .filter(|id| self.terminals.contains(id))
                .map(u128::from)
        }
    }

    pub fn projects_open(&self) -> bool {
        self.in_settings && self.page.section == Section::Projects
    }

    pub fn add_project(&mut self, folder: String) {
        project_mut(&mut self.settings, &folder).hidden = false;
        self.save_settings = true;
        self.project.page.revision += 1;
        self.project
            .page
            .toggled
            .entry(folder)
            .or_default()
            .insert(ProjectPart::Card);
    }

    pub fn restore_project(&mut self, folder: &str) {
        if self.settings.project_hidden(folder) {
            project_mut(&mut self.settings, folder).hidden = false;
            self.save_settings = true;
            self.brief();
        }
    }

    pub fn project_running(&self, folder: &str) -> bool {
        let page = &self.project.page;
        page.play.as_deref() == Some(folder)
            || page.console_id(folder).is_some_and(|id| {
                self.services
                    .iter()
                    .any(|r| r.thread == id && r.end.is_none())
            })
    }

    pub fn can_forget_project(&self, folder: &str) -> bool {
        !self.project_running(folder)
            && !self
                .project
                .page
                .console_id(folder)
                .is_some_and(|id| self.shells.iter().any(|&(thread, _)| thread == id))
            && !self.settings.project_hidden(folder)
            && (self.settings.project(folder).is_some()
                || self.stage.threads.iter().any(|t| t.home() == folder))
    }

    pub fn project_chats(&self) -> Vec<(String, Vec<usize>)> {
        let threads = &self.stage.threads;
        let (ordered, heads) = thread_order(self);
        let folders = ordered[heads.all()..]
            .iter()
            .map(|row| threads[row.i].home())
            .chain(threads.iter().map(Thread::home))
            .chain(self.settings.projects.iter().map(|p| p.folder.as_str()));
        let mut groups = Vec::new();
        let mut indices = HashMap::new();
        for folder in folders.filter(|f| !f.is_empty()) {
            indices.entry(folder).or_insert_with(|| {
                groups.push((folder.to_owned(), Vec::new()));
                groups.len() - 1
            });
        }
        for (i, thread) in threads.iter().enumerate() {
            if let Some(&j) = indices.get(thread.home()) {
                groups[j].1.push(i)
            }
        }
        groups.retain(|(folder, _)| !self.settings.project_hidden(folder));
        for (_, chats) in &mut groups {
            chats.sort_by_key(|&i| std::cmp::Reverse(threads[i].id))
        }
        groups
    }
}

pub fn keep_project_edit(s: &mut State, now: u64, finish: bool) {
    let finish = finish || !s.projects_open() || !s.front;
    let page = &mut s.project.page;
    let Some(edit) = &page.edit else { return };
    if edit.dirty && !finish && page.due_ns == 0 {
        page.due_ns = now.saturating_add(500_000_000);
    }
    if !finish && (!edit.dirty || now < page.due_ns) {
        return;
    }
    page.due_ns = 0;
    if let Some(edit) = page.edit.take().filter(|e| e.dirty) {
        let project = project_mut(&mut s.settings, &edit.folder);
        if let Some(old) = &edit.row {
            let rows = &mut project.roadmap;
            let mut lines = edit
                .text
                .split(['\r', '\n'])
                .map(str::trim)
                .filter(|t| !t.is_empty());
            let mut at = rows.len();
            if !old.is_empty()
                && let Some(i) = rows.iter().position(|r| r.text == *old)
                && let Some(text) = lines.next()
            {
                at = i + 1;
                if text != old && rows.iter().any(|r| r.text == text) {
                    page.duplicates.push(ProjectEdit {
                        folder: edit.folder.clone(),
                        row: edit.row.clone(),
                        text: text.into(),
                        dirty: false,
                    });
                } else if text != old {
                    rows[i].text = text.into();
                    s.save_settings = true;
                }
            }
            let mut skipped = Vec::new();
            for text in lines {
                if rows.iter().any(|r| r.text == text) {
                    skipped.push(text);
                    continue;
                }
                rows.insert(
                    at,
                    RoadmapRow {
                        text: text.into(),
                        done: false,
                    },
                );
                at += 1;
                s.save_settings = true;
            }
            if !skipped.is_empty() {
                page.skipped = Some((edit.folder.clone(), skipped.join(", ")));
                if !finish {
                    page.edit = Some(ProjectEdit {
                        dirty: false,
                        ..edit
                    });
                }
            }
        } else if project.description != edit.text {
            project.description = edit.text;
            s.save_settings = true
        }
    }
}

pub fn update_projects(s: &mut State, folder: String, msg: ProjectsMsg) {
    use ProjectsMsg::*;
    if let Cancel(row) = msg {
        let page = &mut s.project.page;
        if page.active(&folder, Some(&row)) {
            page.edit = None;
            page.due_ns = 0;
        }
        page.duplicates
            .retain(|e| e.folder != folder || e.row.as_ref() != Some(&row));
        page.skipped = None;
        return;
    }
    if let Type(row, text) = msg {
        if !s.project.page.active(&folder, row.as_deref()) {
            keep_project_edit(s, 0, true)
        }
        let page = &mut s.project.page;
        if let Some(i) = page
            .duplicates
            .iter()
            .position(|e| e.folder == folder && e.row == row)
        {
            page.edit = Some(page.duplicates.remove(i))
        }
        let edit = page.edit.get_or_insert_with(|| ProjectEdit {
            folder,
            row,
            text: String::new(),
            dirty: false,
        });
        edit.text = text;
        edit.dirty = true;
        page.due_ns = 0;
        if edit.row.is_some() && edit.text.contains(['\r', '\n']) {
            keep_project_edit(s, 0, true);
        }
        return;
    }
    if let Save(row) = &msg
        && !s.project.page.active(&folder, row.as_deref())
    {
        return;
    }
    if !matches!(msg, Tick(_) | Remove(_) | Move(..)) {
        keep_project_edit(s, 0, true);
    }
    let page = &mut s.project.page;
    match msg {
        Type(..) | Save(_) | Cancel(_) => {}
        Toggle(part) => {
            page.revision += 1;
            let parts = page.toggled.entry(folder).or_default();
            let opening = part != ProjectPart::Card && parts.insert(ProjectPart::Card);
            if opening || !parts.remove(&part) {
                parts.insert(part);
            }
        }
        Menu(at) => {
            page.menu = Some((folder, at));
            s.focus(Focus::Menu("project_actions"))
        }
        Forget => {
            if !s.can_forget_project(&folder) {
                return;
            }
            let before = s.settings.project(&folder).cloned();
            if before.as_ref().is_some_and(Project::is_empty)
                && !s.stage.threads.iter().any(|t| t.home() == folder)
            {
                s.settings.projects.retain(|p| p.folder != folder);
            } else {
                project_mut(&mut s.settings, &folder).hidden = true;
            }
            s.project.page.revision += 1;
            s.project.page.toggled.remove(&folder);
            s.project.page.duplicates.retain(|e| e.folder != folder);
            s.project.page.skipped = None;
            if folder == s.setup.folder {
                s.switch_defaults(before)
            }
            s.save_settings = true
        }
        Enter(ref row) if page.duplicate(&folder, row) => {}
        Add | Enter(_) => {
            if matches!(msg, Add) {
                page.skipped = None;
            }
            page.edit = Some(ProjectEdit {
                folder,
                row: Some(String::new()),
                text: String::new(),
                dirty: false,
            });
            s.focus(Focus::Menu("roadmap"))
        }
        Start => {
            if s.project_running(&folder) {
                let id = s.project.page.console_id(&folder);
                s.project.page.console = id;
                s.service_shown = s
                    .services
                    .iter()
                    .find(|r| Some(r.thread) == id && r.end.is_none())
                    .map(|r| r.id);
                return;
            }
            if !is_remote(&folder) && !std::path::Path::new(&folder).is_dir() {
                s.notice = t!("The folder {folder} no longer exists.", folder);
                return;
            }
            if is_cut_off(&folder) {
                s.notice = t!("No connection").into();
                return;
            }
            let page = &mut s.project.page;
            if page.console_id(&folder).is_none() {
                page.consoles.push(folder.clone())
            }
            page.console = page.console_id(&folder);
            page.play = Some(folder);
        }
        Tick(ref text) | Remove(ref text) | Move(ref text, _, _) => {
            if matches!(msg, Remove(_)) && page.duplicate(&folder, text) {
                page.duplicates
                    .retain(|e| e.folder != folder || e.row.as_ref() != Some(text));
            } else if matches!(msg, Remove(_)) && page.editing(&folder, Some(text)).is_some() {
                page.edit = None;
                page.due_ns = 0;
            }
            let Some(project) = s.settings.projects.iter_mut().find(|p| p.folder == folder) else {
                return;
            };
            let rows = &mut project.roadmap;
            let Some(i) = rows.iter().position(|row| row.text == *text) else {
                return;
            };
            match msg {
                Tick(_) => rows[i].done = !rows[i].done,
                Remove(_) => {
                    rows.remove(i);
                }
                Move(_, ref target, after) => {
                    let Some(j) = rows.iter().position(|row| row.text == *target) else {
                        return;
                    };
                    if i == j {
                        return;
                    }
                    let row = rows.remove(i);
                    rows.insert(j + usize::from(after) - usize::from(i < j), row);
                }
                _ => unreachable!(),
            }
            s.save_settings = true
        }
    }
}
