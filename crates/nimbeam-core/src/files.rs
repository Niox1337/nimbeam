//! The files of a project folder, on the computer that holds them.

use crate::{
    flush_file,
    remote::{self, Call, is_remote},
};
use nimbeam_locale::mark;
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::{
    borrow::Cow,
    collections::{HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) const FILE_LIMIT: u64 = 2_097_152;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    inode: u64,
    size: u64,
    changed: i64,
    modified: i64,
    mode: u32,
}
pub fn file_stamp(path: &str) -> Option<FileStamp> {
    let m = fs::symlink_metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    #[cfg(unix)]
    return Some(FileStamp {
        inode: m.ino(),
        size: m.len(),
        changed: m
            .ctime()
            .saturating_mul(1_000_000_000)
            .saturating_add(m.ctime_nsec()),
        modified: m
            .mtime()
            .saturating_mul(1_000_000_000)
            .saturating_add(m.mtime_nsec()),
        mode: m.mode() & 4095,
    });
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        Some(FileStamp {
            inode: 0,
            size: m.len(),
            changed: m.creation_time() as i64,
            modified: m.last_write_time() as i64,
            mode: m.file_attributes(),
        })
    }
}
pub fn regular(path: &Path, nofollow: bool) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(libc::O_NONBLOCK | if nofollow { libc::O_NOFOLLOW } else { 0 });
    #[cfg(windows)]
    if nofollow {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000);
    }
    let f = opts.open(path)?;
    if !f.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(f)
}
pub fn bounded(path: &Path, limit: u64, nofollow: bool) -> Option<Vec<u8>> {
    let file = regular(path, nofollow).ok()?;
    let len = file.metadata().ok()?.len();
    if len > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 == len).then_some(bytes)
}
/// The content of a file at one moment.
#[derive(Serialize, Deserialize)]
pub struct Disk {
    pub stamp: FileStamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    pub text: String,
    pub readonly: bool,
    pub message: String,
}
fn read_disk(path: &str, stamp: FileStamp, limit: u64) -> Option<Disk> {
    let mut disk = Disk {
        stamp,
        line: None,
        text: String::new(),
        readonly: false,
        message: String::new(),
    };
    if stamp.size > limit {
        disk.message = mark!("File larger than 2 MB").into()
    } else {
        let bytes = bounded(Path::new(path), limit, true)?;
        if bytes.contains(&0) {
            disk.message = mark!("Binary file").into()
        } else {
            disk.text = String::from_utf8(bytes).unwrap_or_else(|e| {
                disk.readonly = true;
                String::from_utf8_lossy(e.as_bytes()).into_owned()
            })
        }
    }
    (file_stamp(path) == Some(stamp)).then_some(disk)
}
pub fn line_fragment(link: &str) -> Option<(&str, u64)> {
    let (name, range) = link.rsplit_once('#')?;
    let number = |s: &str| {
        let digits = s.strip_prefix('L').unwrap_or(s);
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse::<u64>().ok().filter(|&n| n > 0)
    };
    let first = if let Some((a, b)) = range.split_once('-') {
        let first = number(a)?;
        if number(b)? < first {
            return None;
        }
        first
    } else {
        number(range)?
    };
    (!name.is_empty()).then_some((name, first))
}

pub fn local_file(folder: &str, link: &str) -> Option<String> {
    resolve_file(folder, link).map(|(path, _)| path)
}
fn resolve_file(folder: &str, link: &str) -> Option<(String, Option<u64>)> {
    if folder.is_empty() || link.is_empty() || link.starts_with("//") {
        return None;
    }
    // The colon of a Windows drive does not start a line number.
    let drive = cfg!(windows)
        && matches!(link.as_bytes(), [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic());
    let start = if drive { 2 } else { 0 };
    let name = if let Some((path, line)) = link[start..].split_once(':') {
        if path.is_empty() || line.is_empty() || !line.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        &link[..start + path.len()]
    } else {
        link
    };
    #[cfg(windows)]
    if !drive && Path::new(name).has_root() {
        return None;
    }
    let root = fs::canonicalize(folder).ok()?;
    let mut line = None;
    let literal = root.join(name);
    let path = match literal.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound && name == link => {
            let (file, first) = line_fragment(name)?;
            line = Some(first);
            root.join(file).canonicalize().ok()?
        }
        Err(_) => return None,
    };
    if path == root || !path.starts_with(&root) {
        return None;
    }
    let name = plain(path.to_str()?);
    (path.is_file() || path.is_dir() && bundle(&name)).then(|| (name.into(), line))
}
fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}
pub fn bundle(path: &str) -> bool {
    matches!(
        extension(path).as_str(),
        "app"
            | "bundle"
            | "plugin"
            | "workflow"
            | "action"
            | "service"
            | "prefpane"
            | "kext"
            | "pkg"
            | "mpkg"
            | "scptd"
            | "saver"
            | "qlgenerator"
            | "wdgt"
    )
}
/// The path without the `\\?\` prefix of Windows, which other programs do not accept.
pub fn plain(path: &str) -> Cow<'_, str> {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}").into();
    }
    path.strip_prefix(r"\\?\")
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(path)
        .into()
}

/// A file of a project to read again or to store.
#[derive(Serialize, Deserialize)]
pub struct FileJob {
    pub folder: String,
    pub link: String,
    pub path: String,
    /// What the reader has already seen.
    pub stamp: Option<FileStamp>,
    pub original: String,
    /// The text to store.
    pub text: Option<String>,
    pub reload: bool,
}

#[derive(Serialize, Deserialize)]
pub enum FileOutcome {
    Saved(String),
    Read(Disk),
    Unchanged,
    Failed,
}

impl FileJob {
    fn valid(&self) -> bool {
        local_file(&self.folder, &self.link).as_ref() == Some(&self.path)
    }

    fn unchanged(&self, stamp: FileStamp) -> bool {
        self.valid()
            && self.original.len() as u64 == stamp.size
            && bounded(Path::new(&self.path), stamp.size, true).as_deref()
                == Some(self.original.as_bytes())
            && file_stamp(&self.path) == Some(stamp)
    }

    fn publish(&self, stamp: FileStamp, text: &str) -> io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let temp = format!(
            "{}.{}.{}.new",
            self.path,
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut opts = OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts.open(&temp)?;
        let result = (|| {
            f.write_all(text.as_bytes())?;
            #[cfg(unix)]
            f.set_permissions(fs::Permissions::from_mode(stamp.mode))?;
            flush_file(&f)?;
            drop(f);
            if !self.unchanged(stamp) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            fs::rename(&temp, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    /// Stores the text when nobody else has changed the file, and reads the file otherwise.
    pub fn perform(self) -> FileOutcome {
        if is_remote(&self.folder) {
            let folder = self.folder.clone();
            return remote::call(&folder, &Call::File(self)).unwrap_or(FileOutcome::Failed);
        }
        let Some(stamp) = file_stamp(&self.path).filter(|_| self.valid()) else {
            return FileOutcome::Failed;
        };
        if let Some(text) = &self.text {
            if self.unchanged(stamp) {
                return match self.publish(stamp, text) {
                    Ok(()) => FileOutcome::Saved(self.text.unwrap_or_default()),
                    Err(_) => FileOutcome::Failed,
                };
            }
        } else if !self.reload && self.stamp == Some(stamp) {
            return FileOutcome::Unchanged;
        }
        read_disk(
            &self.path,
            stamp,
            FILE_LIMIT.max(self.original.len() as u64),
        )
        .map_or(FileOutcome::Failed, FileOutcome::Read)
    }
}

/// Finds the file a link leads to and reads it.
pub fn open_link(folder: &str, link: &str) -> Option<(String, Disk)> {
    if is_remote(folder) {
        return remote::open(folder, link);
    }
    let (path, line) = resolve_file(folder, link)?;
    let mut disk = read_disk(&path, file_stamp(&path)?, FILE_LIMIT)?;
    disk.line = line;
    Some((path, disk))
}

/// The branch checked out in a folder, empty without one.
pub fn read_branch(folder: &str) -> io::Result<String> {
    if is_remote(folder) {
        return remote::call::<Result<_, String>>(folder, &Call::Branch)?.map_err(io::Error::other);
    }
    let Some(git) = crate::locate("git") else {
        return Ok(String::new());
    };
    let mut command = Command::new(git);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    let out = command
        .args(["-C", folder, "symbolic-ref", "--short", "-q", "HEAD"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    let name = String::from_utf8_lossy(&out.stdout);
    Ok(if out.status.success() {
        name.trim().into()
    } else {
        String::new()
    })
}

/// The names of the files directly in a folder.
pub fn file_names(folder: &str) -> HashSet<String> {
    if is_remote(folder) {
        return remote::call(folder, &Call::Names).unwrap_or_default();
    }
    let items = fs::read_dir(folder).into_iter().flatten().flatten();
    items
        .filter_map(|item| {
            let name = item.file_name().into_string().ok()?;
            let kind = item.file_type().ok()?;
            let shown = kind.is_file() || kind.is_symlink() || kind.is_dir() && bundle(&name);
            shown.then_some(name)
        })
        .collect()
}

/// A folder and the names of the folders in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    pub path: String,
    pub names: Vec<String>,
}

/// Lists the folders in `path`, or in the home folder when it is empty.
pub fn list_folders(path: &str) -> io::Result<Folders> {
    let home = crate::runtime::locate::home_dir().unwrap_or_else(|| "/".into());
    let path = match path.strip_prefix('~') {
        _ if path.is_empty() => home,
        Some(rest) if rest.is_empty() || rest.starts_with('/') => home + rest,
        _ => path.into(),
    };
    let path = fs::canonicalize(path)?;
    let mut names: Vec<_> = fs::read_dir(&path)?
        .flatten()
        .filter(|item| item.path().is_dir())
        .filter_map(|item| item.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && !name.contains(['\n', '\r']))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    let path = path.to_str().ok_or(io::ErrorKind::InvalidData)?;
    Ok(Folders {
        path: plain(path).into(),
        names,
    })
}

/// The files of a project, those Git ignores left out.
pub fn list_files(folder: &str) -> Option<Vec<String>> {
    if is_remote(folder) {
        return remote::call(folder, &Call::Files).ok().flatten();
    }
    git_files(folder).or_else(|| walk_files(folder))
}

/// Those names that lead to a file of the project.
pub fn existing_links(folder: &str, names: Vec<String>) -> Vec<String> {
    if is_remote(folder) && !names.is_empty() {
        return remote::call(folder, &Call::Links(names)).unwrap_or_default();
    }
    let mut names = names;
    names.retain(|name| local_file(folder, name).is_some());
    names
}

fn git_files(folder: &str) -> Option<Vec<String>> {
    use std::{sync::mpsc, time::Duration};
    let mut command = Command::new(crate::locate("git")?);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    let mut child = command
        .args(["-c", "core.fsmonitor=false"])
        .args(["ls-files", "-co", "--exclude-standard", "-z"])
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let pipe = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::Builder::new().spawn(move || {
        let mut buf = vec![];
        let read = pipe.take(8388609).read_to_end(&mut buf);
        let _ = tx.send(read.map(|_| buf));
    });
    let data = if reader.is_ok() {
        rx.recv_timeout(Duration::from_secs(3))
            .ok()
            .and_then(Result::ok)
    } else {
        None
    };
    let truncated = data.as_ref().is_some_and(|b| b.len() > 8388608);
    if data.is_none() || truncated {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    if !status.success() && !truncated {
        return None;
    }
    let mut data = data?;
    data.truncate(8388608);
    Some(
        data.split_inclusive(|&b| b == 0)
            .filter_map(|p| std::str::from_utf8(p.strip_suffix(&[0])?).ok())
            .filter(|p| !p.is_empty() && !p.contains('\n'))
            .map(String::from)
            .collect(),
    )
}
fn walk_files(folder: &str) -> Option<Vec<String>> {
    let mut dirs = VecDeque::from([String::new()]);
    let mut files = vec![];
    let mut left = 12000;
    for k in 0..512 {
        let Some(prefix) = dirs.pop_front() else {
            break;
        };
        let Ok(entries) = fs::read_dir(format!("{folder}/{prefix}")) else {
            if k == 0 {
                return None;
            }
            continue;
        };
        for entry in entries.flatten() {
            if left == 0 {
                return Some(files);
            }
            left -= 1;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name == ".git" || name.contains('\n') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                dirs.push_back(format!("{prefix}{name}/"))
            } else if kind.is_file() {
                files.push(format!("{prefix}{name}"))
            }
        }
    }
    Some(files)
}
