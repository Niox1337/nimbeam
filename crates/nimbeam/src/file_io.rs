use crate::*;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};
const FILE_LIMIT: u64 = 2_097_152;
#[derive(Clone, Copy, PartialEq, Eq)]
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
pub(crate) fn regular(path: &Path, nofollow: bool) -> io::Result<File> {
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
pub(crate) fn bounded(path: &Path, limit: u64, nofollow: bool) -> Option<Vec<u8>> {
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
struct Disk {
    stamp: FileStamp,
    text: String,
    readonly: bool,
    message: &'static str,
}
fn read_disk(path: &str, stamp: FileStamp, limit: u64) -> Option<Disk> {
    let mut disk = Disk {
        stamp,
        text: String::new(),
        readonly: false,
        message: "",
    };
    if stamp.size > limit {
        disk.message = "File larger than 2 MB"
    } else {
        let bytes = bounded(Path::new(path), limit, true)?;
        if bytes.contains(&0) {
            disk.message = "Binary file"
        } else {
            disk.text = String::from_utf8(bytes).unwrap_or_else(|e| {
                disk.readonly = true;
                String::from_utf8_lossy(e.as_bytes()).into_owned()
            })
        }
    }
    (file_stamp(path) == Some(stamp)).then_some(disk)
}
impl FilePanel {
    pub fn valid(&self) -> bool {
        local_file(&self.folder, &self.link).as_ref() == Some(&self.path)
    }
    fn read(&mut self, stamp: FileStamp, force: bool) -> bool {
        if !self.valid() {
            return false;
        }
        let Some(disk) = read_disk(
            &self.path,
            stamp,
            FILE_LIMIT.max(self.original.len() as u64),
        ) else {
            return false;
        };
        self.apply_disk(disk, force)
    }
    fn apply_disk(&mut self, disk: Disk, force: bool) -> bool {
        let Disk {
            stamp,
            text,
            readonly,
            message,
        } = disk;
        if self.doc.dirty() && !force {
            if readonly || !message.is_empty() {
                return false;
            }
            self.other = (self.original != text).then_some(text)
        } else if force
            || self.other.is_some()
            || self.original != text
            || self.readonly != readonly
            || self.message != message
        {
            let sel = self.doc.sel;
            self.doc = document(&text);
            self.doc.sel = Selection {
                anchor: self.doc.snap(sel.anchor),
                caret: self.doc.snap(sel.caret),
            };
            self.original = text;
            self.readonly = readonly;
            self.message = message.into();
            self.other = None;
            self.page.rows.clear();
            self.page.marked.clear();
            self.page.drag = None;
            self.page.scroll_ns = 0;
            self.cut = None
        }
        self.stamp = Some(stamp);
        true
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
            f.sync_all()?;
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
}
pub fn open_local(f: &mut FilePanel, folder: &str, link: &str, path: &str) -> bool {
    if f.open() {
        return false;
    }
    let Some(stamp) = file_stamp(path) else {
        return false;
    };
    let mut panel = FilePanel {
        folder: folder.into(),
        link: link.into(),
        path: path.into(),
        language: file_language(path).into(),
        focus: true,
        ..FilePanel::default()
    };
    if !panel.read(stamp, false) {
        return false;
    }
    if let Some(number) = link
        .split_once(':')
        .and_then(|(_, n)| n.parse::<u64>().ok())
        && number > 0
    {
        let row = (panel.doc.lines.len() as u64).min(number) as usize - 1;
        panel.page.mark = Some(row);
        panel.doc.go(Position { row, col: 0 }, false)
    }
    *f = panel;
    true
}

enum Outcome {
    Saved(String),
    Read(Disk),
    Unchanged,
    Failed,
}
fn perform(f: &FilePanel, text: Option<String>, reload: bool) -> Outcome {
    let Some(stamp) = file_stamp(&f.path) else {
        return Outcome::Failed;
    };
    if !f.valid() {
        return Outcome::Failed;
    }
    if let Some(text) = text {
        if f.unchanged(stamp) {
            if !f.doc.dirty() {
                return Outcome::Unchanged;
            }
            return if f.publish(stamp, &text).is_ok() {
                Outcome::Saved(text)
            } else {
                Outcome::Failed
            };
        }
    } else if !reload && f.stamp == Some(stamp) {
        return Outcome::Unchanged;
    }
    read_disk(&f.path, stamp, FILE_LIMIT.max(f.original.len() as u64))
        .map_or(Outcome::Failed, Outcome::Read)
}
fn complete(f: &mut FilePanel, result: Outcome, save: bool, reload: bool, revision: u64) -> bool {
    match result {
        Outcome::Failed => false,
        Outcome::Saved(text) => {
            f.original = text;
            f.doc.saved = revision;
            f.doc.typing = None;
            f.stamp = None;
            true
        }
        Outcome::Read(disk) => {
            f.apply_disk(disk, reload && revision == f.doc.current) && (!save || !f.doc.dirty())
        }
        Outcome::Unchanged => true,
    }
}
pub fn save_file(f: &mut FilePanel) -> bool {
    if !f.editable() || f.other.is_some() {
        return false;
    }
    let result = perform(f, Some(f.doc.text()), false);
    complete(f, result, true, false, f.doc.current)
}
#[derive(Default)]
pub struct FileWork {
    running: Option<Worker<Outcome>>,
    path: String,
    save: bool,
    reload: bool,
    revision: u64,
    watch: Option<ConfigWatch>,
}

pub fn file_work(s: &mut State, job: &mut FileWork, ui: &cpui::Ui<'_>, notify: &Notify) {
    if !s.file.open() {
        *job = FileWork::default();
        return;
    }
    if job.path != s.file.path {
        *job = FileWork {
            path: s.file.path.clone(),
            watch: watch_config(&s.file.path, notify),
            ..FileWork::default()
        }
    }
    let f = &mut s.file;
    if std::mem::take(&mut f.paste)
        && f.editable()
        && let Some(text) = ui.clipboard_text()
        && !text.is_empty()
    {
        f.doc.insert(&text, None);
        f.page.reveal = true
    }
    if std::mem::take(&mut f.focus) {
        s.focus = Some(Focus::Menu(if f.message.is_empty() {
            "file"
        } else {
            "editor"
        }))
    }
    if let Some(worker) = &job.running {
        let outcome = match worker.result() {
            Ok(v) => v,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Outcome::Failed,
        };
        job.running = None;
        let ok = complete(f, outcome, job.save, job.reload, job.revision);
        if !ok && job.save && f.other.is_some() {
            f.resolving = true
        } else if !ok {
            file_error(s, job.save);
            return;
        }
        if ok && job.save && s.review.open {
            s.review.wanted = true
        }
        if ok && (job.save || job.reload) && f.closing {
            s.send(Msg::File(FileMsg::Finish));
            return;
        }
    }
    if !f.save
        && !f.reload
        && (!f.page.marked.is_empty()
            || !(f.other.is_some() && !f.doc.dirty()
                || job.watch.as_ref().is_some_and(ConfigWatch::changed)))
    {
        return;
    }
    job.save = std::mem::take(&mut f.save);
    job.reload = std::mem::take(&mut f.reload);
    job.revision = f.doc.current;
    if job.save && (!f.editable() || f.other.is_some()) {
        file_error(s, true);
        return;
    }
    let text = job.save.then(|| f.doc.text());
    let reload = job.reload;
    let mut snapshot = FilePanel {
        path: f.path.clone(),
        link: f.link.clone(),
        folder: f.folder.clone(),
        stamp: if f.other.is_some() { None } else { f.stamp },
        original: f.original.clone(),
        ..FilePanel::default()
    };
    snapshot.doc.current = f.doc.current;
    snapshot.doc.saved = f.doc.saved;
    if job.save {
        f.doc.typing = None
    }
    match Worker::start(notify, move || perform(&snapshot, text, reload)) {
        Ok(w) => job.running = Some(w),
        Err(_) => file_error(s, job.save),
    }
}
fn file_error(s: &mut State, save: bool) {
    s.notice = if save {
        "Could not save the file."
    } else {
        "Could not reload the file."
    }
    .into();
    s.file.search.open = false;
    s.file.closing = false;
    s.file.resolving = false;
    s.file.quitting = false
}
