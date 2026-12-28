//! Opens project folders on other computers over SSH.

use super::*;
use nimbeam_core::{
    Dial, DialEvent, Folders, QuestionKind, SshQuestion, Target, configured_hosts, dial, host_of,
    is_connected, is_remote, list_remote_folders, remote_folder, ssh_target, upload,
};

pub enum HostMsg {
    Open,
    Query(String),
    Select(usize, bool),
    Choose,
    Secret(String),
    /// Answers the question of `ssh`.
    Answer,
}

/// A row of the list below the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostRow {
    Host(Target),
    /// Opens the folder that is listed.
    Use,
    Up,
    Folder(String),
    /// Lists the folder whose path was typed.
    Path(String),
}

#[derive(Default)]
pub struct HostState {
    pub open: bool,
    pub query: String,
    known: Vec<Target>,
    pub rows: Vec<HostRow>,
    pub selected: usize,
    /// Rises when the list has to scroll to the selected row.
    pub reveal: u64,
    pub target: Option<Target>,
    pub stage: &'static str,
    pub question: Option<SshQuestion>,
    pub secret: String,
    pub problem: String,
    /// The folder that is listed, once a host is connected.
    pub folders: Option<Folders>,
    /// The conversation is on this host already and only needs its connection.
    pub again: bool,
    /// What goes on in this conversation once the connection stands.
    pub next: Option<(Option<u64>, Msg)>,
    dial: bool,
    path: Option<String>,
}

/// The work of the popup and the files on their way to a host.
#[derive(Default)]
pub struct HostWork {
    dial: Option<Dial>,
    list: Option<Worker<Result<Folders, String>>>,
    upload: Option<Worker<Uploads>>,
}

const COPYING: &str = "Copying the files to the host";

/// The files of a prompt, with their new places or the first that failed.
type Uploads = Result<Vec<(String, String)>, String>;

impl State {
    /// The hosts of the threads, and then those of the SSH settings.
    fn known_hosts(&self) -> Vec<Target> {
        let mut known: Vec<Target> = Vec::new();
        let used = self.stage.threads.iter().filter_map(|t| host_of(t.home()));
        let named = configured_hosts();
        for host in used.chain(named.iter().filter_map(|n| ssh_target(n))) {
            if !known.contains(&host) {
                known.push(host)
            }
        }
        known
    }
}

/// Whether the folder is on a host without a connection.
pub fn is_cut_off(folder: &str) -> bool {
    host_of(folder).is_some_and(|host| !is_connected(&host))
}

/// Asks for the connection first when a prompt goes to a host, and copies its files there.
pub fn host_intercepts(s: &mut State, msg: &Msg) -> bool {
    let send = matches!(msg, Msg::Send);
    let waiting = s.at().is_some_and(|i| !s.stage.threads[i].queue.is_empty());
    if send && !s.ready() && !waiting {
        return false;
    }
    let Some(target) = host_of(&s.setup.folder) else {
        return false;
    };
    if !is_connected(&target) {
        s.host = HostState {
            open: true,
            again: true,
            ..Default::default()
        };
        connect(&mut s.host, target);
        s.focus(Focus::Menu("host"));
        return true;
    }
    let copying = s.sending.copy.as_ref();
    let here = copying.is_some_and(|c| c.thread == s.current && c.folder == s.setup.folder);
    let local = send && s.composer.files.iter().any(|f| !is_remote(f));
    if send && here || local && copying.is_some() {
        s.notice = COPYING.into();
        return true;
    }
    if local {
        s.sending.copy = Some(Copying {
            folder: s.setup.folder.clone(),
            thread: s.current,
            background: s.sending.background,
            prompt: s.composer.prompt(),
        })
    }
    local
}

fn connect(m: &mut HostState, target: Target) {
    m.query.clear();
    m.rows.clear();
    m.problem.clear();
    m.stage = "Connecting";
    m.dial = true;
    m.target = Some(target)
}

fn list(m: &mut HostState, path: String) {
    m.query.clear();
    m.rows.clear();
    m.problem.clear();
    m.stage = "Reading folders";
    m.path = Some(path)
}

pub fn update_host(s: &mut State, msg: HostMsg) {
    let known = matches!(msg, HostMsg::Open).then(|| s.known_hosts());
    let m = &mut s.host;
    match msg {
        HostMsg::Open => {
            *m = HostState {
                open: true,
                known: known.unwrap_or_default(),
                ..Default::default()
            };
            match_rows(m);
            s.focus(Focus::Menu("host"))
        }
        HostMsg::Query(query) => {
            m.query = query;
            m.problem.clear();
            match_rows(m)
        }
        HostMsg::Select(i, reveal) => {
            m.selected = i;
            m.reveal += u64::from(reveal)
        }
        HostMsg::Secret(text) => m.secret = text,
        HostMsg::Answer => {
            if let Some(q) = m.question.take() {
                let text = match q.kind {
                    QuestionKind::Secret => std::mem::take(&mut m.secret),
                    _ => "yes".into(),
                };
                q.answer(&text);
                wipe(&mut text.into_bytes());
                s.focus(Focus::Menu("host"))
            }
        }
        HostMsg::Choose => {
            let Some(row) = m.rows.get(m.selected).cloned() else {
                return;
            };
            let here = m.folders.as_ref().map(|f| f.path.clone());
            let here = here.unwrap_or_default();
            s.focus = Some(Focus::Menu("host"));
            match row {
                HostRow::Host(target) if is_connected(&target) => {
                    m.target = Some(target);
                    list(m, String::new())
                }
                HostRow::Host(target) => connect(m, target),
                HostRow::Up => {
                    let up = here.rsplit_once('/').map_or("", |(up, _)| up);
                    list(m, if up.is_empty() { "/" } else { up }.into())
                }
                HostRow::Folder(name) => {
                    let path = format!("{}/{name}", here.trim_end_matches('/'));
                    list(m, path)
                }
                HostRow::Path(path) => list(m, path),
                HostRow::Use => {
                    let Some(target) = m.target.take() else {
                        return;
                    };
                    let folder = remote_folder(&target, &here);
                    s.host = HostState::default();
                    s.page.last_folder.clone_from(&folder);
                    s.choose_draft(&folder);
                    s.offer();
                    s.focus(Focus::Composer)
                }
            }
        }
    }
}

fn match_rows(m: &mut HostState) {
    let typed = m.query.trim();
    let query = folded_text(typed);
    let fits = |text: &str| match_at(text, &query).is_some();
    m.rows = match &m.folders {
        Some(_) if typed.starts_with(['/', '~', '\\']) || typed.contains(":\\") => {
            vec![HostRow::Path(typed.into())]
        }
        Some(f) => {
            let mut rows = vec![];
            if query.is_empty() && f.path != "/" {
                rows.extend([HostRow::Use, HostRow::Up])
            }
            let names = f.names.iter().filter(|name| fits(name)).cloned();
            rows.extend(names.map(HostRow::Folder));
            rows
        }
        None => {
            let known = m.known.iter().filter(|host| fits(host.as_str())).cloned();
            let mut rows: Vec<_> = known.map(HostRow::Host).collect();
            if let Some(host) = ssh_target(typed)
                && !m.known.contains(&host)
            {
                rows.push(HostRow::Host(host))
            }
            rows
        }
    };
    m.selected = 0;
    m.reveal += 1
}

/// Connects, lists folders and copies files on threads of their own. Returns the message that
/// waited for the connection.
pub fn host_work(s: &mut State, job: &mut HostWork, notify: &Notify) -> Option<Msg> {
    copy_files(s, job, notify);
    let m = &mut s.host;
    if !m.open {
        job.dial = None;
        job.list = None;
        return None;
    }
    if std::mem::take(&mut m.dial)
        && let Some(target) = m.target.clone()
    {
        let servers = s.stage.servers.iter();
        let names = servers.flat_map(|server| server.variables().map(String::from));
        match dial(target, names.collect(), notify.clone()) {
            Ok(d) => job.dial = Some(d),
            Err(e) => (m.stage, m.problem) = ("", e.to_string()),
        }
    }
    while let Some(event) = job.dial.as_mut().and_then(Dial::poll) {
        let m = &mut s.host;
        m.question = None;
        match event {
            DialEvent::Stage(text) => m.stage = text,
            DialEvent::Question(q) => {
                m.question = Some(q);
                s.focus(Focus::Menu("host"))
            }
            DialEvent::Done(result) => {
                job.dial = None;
                m.stage = "";
                match result {
                    Err(problem) => {
                        m.problem = problem;
                        m.target = None;
                        match_rows(m)
                    }
                    Ok(()) if m.again => {
                        let HostState { next, target, .. } = take(&mut s.host);
                        s.reading.refresh = s.current.is_some();
                        s.git.folder.clear();
                        s.offer();
                        s.focus(Focus::Composer);
                        let here = host_of(&s.setup.folder) == target;
                        return next
                            .filter(|(at, _)| here && *at == s.current)
                            .map(|(_, msg)| msg);
                    }
                    Ok(()) => list(m, String::new()),
                }
            }
        }
    }
    let m = &mut s.host;
    if let Some(worker) = &job.list {
        let result = match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            result => result.unwrap_or_else(|_| Err("Could not read the folder.".into())),
        };
        job.list = None;
        m.stage = "";
        match result {
            Ok(folders) => m.folders = Some(folders),
            Err(problem) => m.problem = problem,
        }
        match_rows(m)
    }
    if let (Some(path), Some(target)) = (m.path.take(), m.target.clone()) {
        let read = move || list_remote_folders(&target, &path).map_err(|e| e.to_string());
        match Worker::start(notify, read) {
            Ok(worker) => job.list = Some(worker),
            Err(e) => (m.stage, m.problem) = ("", e.to_string()),
        }
    }
    None
}

/// Copies the files of the prompt to the host of its folder and sends it then.
fn copy_files(s: &mut State, job: &mut HostWork, notify: &Notify) {
    let Some(copying) = &s.sending.copy else {
        return;
    };
    if let Some(worker) = &job.upload {
        // The text in the box changes hands between two inputs, not during one.
        if s.composer.composing || s.composer.paste {
            return;
        }
        let result = match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            result => result.unwrap_or_else(|_| Err("the files".into())),
        };
        job.upload = None;
        if let Some(copying) = s.sending.copy.take() {
            files_copied(s, copying, result)
        }
        return;
    }
    let folder = copying.folder.clone();
    let mut files = copying.prompt.files.clone();
    let Some(target) = host_of(&folder) else {
        s.sending.copy = None;
        return;
    };
    files.retain(|f| !is_remote(f));
    let copy = move || -> Uploads {
        let one = |file: String| match upload(&folder, &file) {
            Ok(path) => Ok((file, remote_folder(&target, &path))),
            Err(_) => Err(folder_name(&file).to_owned()),
        };
        files.into_iter().map(one).collect()
    };
    match Worker::start(notify, copy) {
        Ok(worker) => {
            s.notice = COPYING.into();
            job.upload = Some(worker)
        }
        Err(_) => {
            s.sending.copy = None;
            s.notice = "Could not copy the files to the host.".into()
        }
    }
}

/// Sends the prompt as it was when its files began to be copied. What was typed since then stays
/// in the box.
pub(super) fn files_copied(s: &mut State, copying: Copying, result: Uploads) {
    let Copying {
        folder,
        thread,
        background,
        mut prompt,
    } = copying;
    let same = folder == s.setup.folder && thread == s.current && s.sending.revision.is_none();
    s.notice.clear();
    let copied = match result {
        Ok(copied) if same => copied,
        Ok(_) => {
            s.notice = "The prompt was not sent.".into();
            return;
        }
        Err(file) => {
            if same {
                give_back(s, prompt)
            }
            s.notice = format!("Could not copy {file} to the host.");
            return;
        }
    };
    let mut next = take(&mut s.composer);
    s.composer.drafts = take(&mut next.drafts);
    if let Some(added) = next.field.strip_prefix(&prompt.text) {
        let added = added.trim_start().to_owned();
        next.show(added)
    }
    next.files.retain(|f| !prompt.files.contains(f));
    for file in &mut prompt.files {
        if let Some((_, there)) = copied.iter().find(|(here, _)| here == file) {
            file.clone_from(there)
        }
    }
    s.composer.show(&prompt.text);
    s.composer.files.clone_from(&prompt.files);
    // An open file keeps other messages away from the conversation.
    let file = take(&mut s.file);
    s.update(if background {
        Msg::Prompt(PromptMsg::Background)
    } else {
        Msg::Send
    });
    s.file = file;
    if s.file.open() {
        s.focus = None
    }
    let first = s.git.first.as_ref();
    let waits = first.is_some_and(|first| first.prompt == prompt)
        || s.current.and_then(|id| s.stage.plans.get(&id)) == Some(&prompt);
    let kept = s.composer.prompt() == prompt && !waits;
    if kept && s.notice.is_empty() {
        s.notice = "The prompt was not sent.".into()
    }
    if !next.has_prompt() {
        return;
    }
    if thread.is_some() && s.current != thread {
        s.composer.drafts.saved.push(SavedPrompt {
            thread,
            prompt: next.prompt(),
            ..Default::default()
        })
    } else {
        next.drafts = take(&mut s.composer.drafts);
        s.composer = next;
        if kept {
            give_back(s, prompt)
        }
    }
    s.composer.drafts.dirty = true
}

/// Puts a prompt that was not sent before what was typed since then.
fn give_back(s: &mut State, prompt: Prompt) {
    let c = &mut s.composer;
    if !c.field.contains(&prompt.text) {
        let mut text = prompt.text;
        if !c.field.is_empty() {
            text.push('\n');
            text.push_str(&c.field)
        }
        c.show(text)
    }
    c.add_files(prompt.files)
}
