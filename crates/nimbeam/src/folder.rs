use crate::*;
use nimbeam_core::{EntryKind, runtime::locate};
use std::{
    collections::HashSet,
    fs,
    path::Path,
    process::{Command, Stdio},
};

pub fn web(link: &str) -> bool {
    web_host(link).is_some()
}
pub fn web_host(link: &str) -> Option<&str> {
    let (scheme, rest) = link.split_once("://")?;
    if link.len() > 65536
        || !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || link
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let (host, suffix) = if host_port.starts_with('[') {
        let at = host_port.find(']')?;
        host_port.get(1..at)?.parse::<std::net::Ipv6Addr>().ok()?;
        host_port.split_at(at + 1)
    } else {
        host_port.split_at(host_port.find(':').unwrap_or(host_port.len()))
    };
    if !suffix.is_empty() {
        let port = suffix.strip_prefix(':')?;
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        port.parse::<u16>().ok()?;
    }
    (!host.is_empty()).then_some(host)
}
pub fn local_file(folder: &str, link: &str) -> Option<String> {
    if folder.is_empty() || link.is_empty() || link.starts_with("//") {
        return None;
    }
    let name = if let Some((path, line)) = link.split_once(':') {
        if path.is_empty() || line.is_empty() || !line.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        path
    } else {
        link
    };
    #[cfg(windows)]
    if Path::new(name).has_root() {
        return None;
    }
    let root = fs::canonicalize(folder).ok()?;
    let path = root.join(name).canonicalize().ok()?;
    if path == root || !path.starts_with(&root) {
        return None;
    }
    let name = plain(path.to_str()?);
    (path.is_file() || path.is_dir() && bundle(name)).then(|| name.into())
}
pub fn viewable(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "pdf"
            )
        })
}
fn launch(folder: &str, editor: &str, dest: Destination) -> bool {
    if let Destination::Link(url) = &dest
        && web(url)
    {
        #[cfg(target_os = "linux")]
        return gio_open(url);
        #[cfg(target_os = "macos")]
        return start_task(Command::new("/usr/bin/open").arg(url));
        #[cfg(windows)]
        return start_task(Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]));
    }
    let Some(mut path) = fs::canonicalize(folder)
        .ok()
        .and_then(|p| p.to_str().map(|p| plain(p).to_owned()))
    else {
        return false;
    };
    if matches!(dest, Destination::Editor) && editor.is_empty() && bundle(&path) {
        return reveal(&path);
    }
    let mut text = false;
    match &dest {
        Destination::Link(link) | Destination::DefaultApp(link) => {
            let Some(file) = local_file(&path, link) else {
                return false;
            };
            path = file;
            if reveal_only(&path) {
                return reveal(&path);
            }
            if matches!(dest, Destination::DefaultApp(_)) || viewable(&path) {
                #[cfg(target_os = "linux")]
                return gio_open(&path);
                #[cfg(windows)]
                return open_document(&path);
                #[cfg(target_os = "macos")]
                return open_with(&path, "", false);
            }
            text = true
        }
        Destination::Finder => return reveal(&path),
        Destination::Terminal => return open_terminal(&path),
        Destination::Editor => {}
    }
    open_with(&path, editor, text)
}
#[derive(Default)]
pub struct Files {
    pub names: HashSet<String>,
    pub checked: HashSet<String>,
    pub links: HashSet<String>,
    pub entries: usize,
    pub rev: u64,
    pub generation: u64,
}
enum ResultItem {
    Branch(String),
    Notice(&'static str),
    Opened(Box<FilePanel>),
    Indexed(Files),
    Done,
}
pub struct Task {
    worker: Worker<ResultItem>,
    branch: Option<u64>,
    obsolete: bool,
}
fn enqueue(
    next: &mut Vec<Task>,
    notify: &Notify,
    branch: Option<u64>,
    task: impl FnOnce() -> ResultItem + Send + 'static,
) -> bool {
    if let Ok(worker) = Worker::start(notify, task) {
        next.push(Task {
            worker,
            branch,
            obsolete: false,
        });
        true
    } else {
        false
    }
}
pub fn folder_tasks(s: &mut State, running: &mut Vec<Task>, notify: &Notify) {
    use ResultItem::*;
    running.retain_mut(|t| {
        if t.branch.is_some() && (t.branch != s.current || s.reading.refresh) {
            t.obsolete = true
        }
        let result = match t.worker.result() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            Err(_) => Notice("Could not finish the folder action."),
        };
        if t.obsolete {
            return false;
        }
        match result {
            Branch(name) => s.reading.branch = name,
            Notice(message) => s.notice = message.into(),
            Opened(file) => {
                if !s.file.open() {
                    s.file = *file
                }
            }
            Indexed(files) => {
                let f = &mut s.reading.files;
                f.names.extend(files.names);
                f.generation += files.links.len() as u64;
                f.links.extend(files.links);
                f.checked.extend(files.checked)
            }
            Done => {}
        }
        false
    });
    if std::mem::take(&mut s.page.config.open) {
        let data = s.page.data.clone();
        let app = s.settings.prefs.editor.clone();
        if !enqueue(running, notify, None, move || {
            if launch(&data, &app, Destination::Link("config.json".into())) {
                Done
            } else {
                Notice("Could not open config.json.")
            }
        }) {
            s.notice = "Could not open config.json.".into()
        }
    }
    if let Some(i) = s.at() {
        if s.reading.refresh {
            let folder = s.stage.threads[i].folder.clone();
            if !enqueue(running, notify, s.current, move || {
                let Some(git) = locate("git") else {
                    return Branch(String::new());
                };
                let mut command = Command::new(git);
                #[cfg(windows)]
                std::os::windows::process::CommandExt::creation_flags(
                    &mut command,
                    windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
                );
                match command
                    .args(["-C", &folder, "symbolic-ref", "--short", "-q", "HEAD"])
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                {
                    Ok(out) if out.status.success() => {
                        Branch(String::from_utf8_lossy(&out.stdout).trim().into())
                    }
                    Ok(_) => Branch(String::new()),
                    Err(_) => Notice("Could not read the Git branch."),
                }
            }) {
                s.notice = "Could not read the Git branch.".into()
            }
        }
        if let Some(dest) = s.file.external.take()
            && (!matches!(dest, Destination::DefaultApp(_)) || saved_document(s))
        {
            let (folder, link, path, app) = (
                s.file.folder.clone(),
                s.file.link.clone(),
                s.file.path.clone(),
                s.settings.prefs.editor.clone(),
            );
            if !enqueue(running, notify, None, move || {
                if local_file(&folder, &link) == Some(path) && launch(&folder, &app, dest) {
                    Done
                } else {
                    Notice("Could not open the item.")
                }
            }) {
                s.notice = "Could not open the item.".into()
            }
        }
        if let Some(dest) = s.reading.open.take() {
            let folder = s.stage.threads[i].folder.clone();
            let app = s.settings.prefs.editor.clone();
            if !enqueue(running, notify, s.current, move || {
                if let Destination::Link(link) = &dest
                    && !web(link)
                    && let Some(path) = local_file(&folder, link)
                    && !viewable(&path)
                    && !bundle(&path)
                {
                    let mut f = Box::<FilePanel>::default();
                    if open_local(&mut f, &folder, link, &path) {
                        Opened(f)
                    } else {
                        Notice("Could not read the file.")
                    }
                } else if launch(&folder, &app, dest) {
                    Done
                } else {
                    Notice("Could not open the item.")
                }
            }) {
                s.notice = "Could not open the item.".into()
            }
        }
    }
    index_files(s, running, notify);
    s.reading.refresh = false;
    s.reading.pending = !running.is_empty()
}
pub fn index_files(s: &mut State, running: &mut Vec<Task>, notify: &Notify) {
    let Some(i) = s.at() else { return };
    let t = &s.stage.threads[i];
    index_pages(&mut s.reading.pages, t, &s.stage.tools);
    let f = &mut s.reading.files;
    let refresh = s.reading.refresh;
    if refresh {
        *f = Files {
            generation: f.generation + 1,
            ..Files::default()
        }
    }
    let n = t.entries.len();
    let rev = t.entries.last().map_or(0, |e| e.rev);
    if !refresh && (n == 0 || f.entries == n && rev == f.rev) {
        return;
    }
    let mut names = HashSet::new();
    for e in t.entries.iter().skip(f.entries.saturating_sub(1)) {
        let text = e.text.replace("**", "").replace('\u{60}', "");
        for a in addresses(&text, e.kind == EntryKind::Reply) {
            let name = address_name(&text, a);
            if !name.contains("://")
                && !f.checked.contains(name.as_ref())
                && (refresh || name.contains(['/', ':']) || f.names.contains(name.as_ref()))
            {
                names.insert(name.into_owned());
            }
        }
    }
    f.entries = n;
    f.rev = rev;
    if names.is_empty() && !refresh {
        return;
    }
    let folder = t.folder.clone();
    let _ = enqueue(running, notify, s.current, move || {
        let mut files = Files::default();
        if refresh && let Ok(items) = fs::read_dir(&folder) {
            for item in items.flatten() {
                if let Ok(name) = item.file_name().into_string()
                    && let Ok(kind) = item.file_type()
                    && (kind.is_file() || kind.is_symlink() || kind.is_dir() && bundle(&name))
                {
                    files.names.insert(name);
                }
            }
        }
        for name in names {
            if refresh && !name.contains(['/', ':']) && !files.names.contains(&name) {
                continue;
            }
            if local_file(&folder, &name).is_some() {
                files.links.insert(name.clone());
            }
            files.checked.insert(name);
        }
        ResultItem::Indexed(files)
    });
}
