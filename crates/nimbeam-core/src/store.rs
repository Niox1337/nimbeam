use crate::*;
use list::{history_count, read_listed};
use std::{
    collections::HashSet,
    env, fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

mod list;
/// What the user has set up.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    /// The agents in use with all their accounts.
    pub agents: Vec<Agent>,
    pub accounts: Vec<Account>,
    pub prefs: Prefs,
    /// The model and effort new threads start with, for agents whose own choice is not wanted.
    pub choices: Vec<Choice>,
    pub favourites: Vec<Choice>,
    pub appearance: Appearance,
    pub pictures: Pictures,
    pub shortcuts: Shortcuts,
}

#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// How the user wants Nimbeam to look and behave.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub theme: Theme,
    /// Size of the text of a conversation in points.
    pub text_size: u64,
    pub split_diff: bool,
    /// The folder of new threads. Without one it is the folder used last.
    pub folder: String,
    #[serde(alias = "edits")]
    pub mode: Mode,
    pub allow_bypass: bool,
    /// Whether Return only adds a line and Command with Return sends.
    pub send_with_cmd: bool,
    /// The application that opens files and folders. Without one the system chooses.
    pub editor: String,
    pub folded: Vec<String>,
    pub confirm_delete: bool,
    pub confirm_quit: bool,
    pub notify_asks: bool,
    pub notify_ends: bool,
    pub badge: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Default::default(),
            text_size: 14,
            split_diff: Default::default(),
            folder: Default::default(),
            mode: Default::default(),
            allow_bypass: Default::default(),
            send_with_cmd: Default::default(),
            editor: Default::default(),
            folded: Default::default(),
            confirm_delete: true,
            confirm_quit: true,
            notify_asks: true,
            notify_ends: true,
            badge: true,
        }
    }
}

/// The model and effort of an agent. An empty one leaves the choice to the agent.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Choice {
    pub agent: Agent,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct UnreadThreads {
    pub folder: bool,
    pub files: Vec<String>,
}

pub fn timeline_dir() -> String {
    format!("{}/timeline", data_dir())
}

pub fn data_dir() -> String {
    if let Ok(dir) = env::var("NIMBEAM_HOME") {
        return dir;
    }
    let non_empty = |name: &str| env::var(name).ok().filter(|s| !s.is_empty());
    #[cfg(target_os = "macos")]
    let data = format!(
        "{}/Library/Application Support",
        non_empty("HOME").as_deref().unwrap_or(".")
    );
    #[cfg(windows)]
    let data = non_empty("LOCALAPPDATA").unwrap_or_else(|| ".".into());
    #[cfg(not(any(windows, target_os = "macos")))]
    let data = non_empty("XDG_STATE_HOME")
        .filter(|s| Path::new(s).is_absolute())
        .or_else(|| non_empty("HOME").map(|h| format!("{h}/.local/state")))
        .unwrap_or_else(|| ".".into());
    format!("{data}/Nimbeam")
}

pub fn protect_threads(dir: &str) -> io::Result<()> {
    for folder in [dir, &format!("{dir}/../archive")] {
        fs::create_dir_all(folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::File::open(folder)?.set_permissions(fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

fn invalid(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, path.to_owned())
}

fn read_thread(path: &str) -> io::Result<Thread> {
    let bytes = fs::read(path)?;
    let mut t: Thread = serde_json::from_slice(&bytes).map_err(|_| invalid(path))?;
    history_count(&bytes, t.id).map_err(|_| invalid(path))?;
    t.away = None;
    t.source.clear();
    t.close_reply();
    Ok(t)
}

impl Thread {
    fn history_path(&self, dir: &str) -> io::Result<String> {
        let path = format!("{dir}/{}.json", self.id);
        if !self.source.is_empty() && !Path::new(&path).try_exists()? {
            if Path::new(&self.source).file_name().and_then(|s| s.to_str()) != Some(&self.source)
                || !self.source.ends_with(".json")
            {
                return Err(invalid(&path));
            }
            return Ok(format!("{dir}/{}", self.source));
        }
        Ok(path)
    }

    /// Restore just the history, preserving local settings and pending work.
    pub fn read_entries(&mut self, dir: &str) -> io::Result<()> {
        if self.away.is_none() {
            return Ok(());
        }
        let path = self.history_path(dir)?;
        let saved = read_thread(&path)?;
        if saved.id != self.id || (saved.entries.len() as u64) < self.entry_count() {
            return Err(invalid(&path));
        }
        self.entries = saved.entries;
        self.away = None;
        Ok(())
    }
}

/// A closed thread takes its entire history from the saved file.
pub fn save(dir: &str, t: &Thread) -> io::Result<()> {
    let path = format!("{dir}/{}.json", t.id);
    if t.entry_count() == 0 {
        return Err(invalid(&path));
    }
    fs::create_dir_all(dir)?;
    let source = t.history_path(dir)?;
    let previous = match fs::symlink_metadata(&source) {
        Ok(meta) if meta.is_file() => Some(fs::read(&source)?),
        Err(e)
            if e.kind() == io::ErrorKind::NotFound && t.away.is_none() && t.source.is_empty() =>
        {
            None
        }
        Err(e) => return Err(e),
        _ => return Err(invalid(&source)),
    };
    let count = previous
        .as_deref()
        .map(|bytes| history_count(bytes, t.id))
        .transpose()
        .map_err(|_| invalid(&source))?;
    if count.is_none() {
        let archived = format!("{dir}/../archive/{}.json", t.id);
        match verify_thread(&archived, t.id) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    let mut full;
    let thread = if t.away.is_some() {
        let mut saved: Thread =
            serde_json::from_slice(previous.as_deref().ok_or_else(|| invalid(&source))?)
                .map_err(|_| invalid(&source))?;
        if saved.id != t.id
            || (saved.entries.len() as u64) < t.entry_count()
            || !t.entries.is_empty()
        {
            return Err(invalid(&source));
        }
        saved.close_reply();
        full = t.clone();
        full.entries = saved.entries;
        full.away = None;
        full.source.clear();
        &full
    } else {
        if count.is_some_and(|n| n > t.entry_count()) {
            return Err(invalid(&source));
        }
        if t.source.is_empty() {
            t
        } else {
            full = t.clone();
            full.source.clear();
            &full
        }
    };
    let bytes = serde_json::to_vec(thread)?;
    let create = source != path || previous.is_none();
    let replaced = atomic_write(
        &path,
        &bytes,
        || {
            if let Some(old) = previous
                && fs::read(&source)? != old
            {
                return Ok(false);
            }
            Ok(true)
        },
        create,
    )?;
    if !replaced {
        return Err(invalid(&path));
    }
    Ok(())
}

pub(crate) fn write_whole(path: &str, text: &str) -> io::Result<()> {
    atomic_write(path, text.as_bytes(), || Ok(true), false).map(|_| ())
}

/// Stage beside the destination and check it again before publishing.
pub(crate) fn atomic_write(
    path: &str,
    bytes: &[u8],
    check: impl FnOnce() -> io::Result<bool>,
    create: bool,
) -> io::Result<bool> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut opts = fs::OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let draft = format!(
        "{path}.{}.{}.new",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let mut file = opts.open(&draft)?;
    let result = (|| {
        file.write_all(bytes)?;
        drop(file);
        if !check()? {
            return Ok(false);
        }
        if create {
            fs::hard_link(&draft, path)?;
        } else {
            fs::rename(&draft, path)?;
        }
        Ok(true)
    })();
    if create || !matches!(result, Ok(true)) {
        let _ = fs::remove_file(draft);
    }
    result
}

pub fn archive(dir: &str, id: u64) -> io::Result<()> {
    let to = format!("{dir}/../archive");
    fs::create_dir_all(&to)?;
    move_thread(&format!("{dir}/{id}.json"), &format!("{to}/{id}.json"), id)
}

pub fn load(dir: &str) -> Vec<Thread> {
    load_with_report(dir).0
}

impl UnreadThreads {
    pub fn any(&self) -> bool {
        self.folder || !self.files.is_empty()
    }
}

pub fn load_with_report(dir: &str) -> (Vec<Thread>, UnreadThreads) {
    read_threads(dir, false)
}

pub(crate) fn read_threads(dir: &str, archive: bool) -> (Vec<Thread>, UnreadThreads) {
    let mut skipped = UnreadThreads::default();
    let files = match fs::read_dir(dir) {
        Ok(files) => files,
        Err(e) => {
            skipped.folder = e.kind() != io::ErrorKind::NotFound;
            return (vec![], skipped);
        }
    };
    let mut names = HashSet::new();
    let mut paths = Vec::new();
    for file in files {
        let Ok(file) = file else {
            skipped.folder = true;
            continue;
        };
        let name = file.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".json") {
            continue;
        }
        names.insert(name.to_string());
        let kind = file.file_type();
        if !kind.is_ok_and(|f| f.is_file() || (!archive && f.is_symlink()))
            || file.path().to_str().is_none()
        {
            skipped.files.push(name.into_owned());
            continue;
        }
        paths.push((name.into_owned(), file.path()));
    }
    let mut out = Vec::with_capacity(paths.len());
    let mut bytes = Vec::new();
    for (name, path) in paths {
        bytes.clear();
        let Ok(mut t) = read_listed(&path, archive, &mut bytes) else {
            skipped.files.push(name);
            continue;
        };
        let target = format!("{}.json", t.id);
        if name != target {
            if archive || names.contains(&target) {
                skipped.files.push(name);
                continue;
            }
            t.source = name;
        }
        t.phase = Phase::Idle;
        for part in &mut t.score {
            if part.status == PartStatus::Playing {
                part.status = PartStatus::Stopped;
            }
        }
        out.push(t);
    }
    newest_first(&mut out);
    (out, skipped)
}

pub(crate) fn newest_first(threads: &mut [Thread]) {
    threads.sort_by_key(|t| std::cmp::Reverse(t.id));
}

pub(crate) fn verify_thread(path: &str, id: u64) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(invalid(path));
    }
    history_count(&fs::read(path)?, id).map_err(|_| invalid(path))?;
    Ok(())
}
