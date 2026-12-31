use crate::*;
use nimbeam_core::{Disk, FileJob, FileOutcome};
use nimbeam_locale::t;
impl FilePanel {
    fn unsaved(&self) -> Option<String> {
        self.doc.dirty().then(|| self.doc.text())
    }
    fn job(&self, text: Option<String>, reload: bool) -> FileJob {
        FileJob {
            folder: self.folder.clone(),
            link: self.link.clone(),
            path: self.path.clone(),
            stamp: self.stamp.filter(|_| self.other.is_none()),
            original: self.original.clone(),
            text,
            reload,
        }
    }
    fn apply_disk(&mut self, disk: Disk, force: bool) -> bool {
        let Disk {
            stamp,
            text,
            readonly,
            message,
            ..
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
            self.message = message;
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
}
pub fn open_file(f: &mut FilePanel, folder: &str, link: &str) -> bool {
    if f.open() {
        return false;
    }
    let Some((path, disk)) = nimbeam_core::open_link(folder, link) else {
        return false;
    };
    let mut panel = FilePanel {
        folder: folder.into(),
        link: link.into(),
        language: file_language(&path).into(),
        path,
        focus: true,
        ..FilePanel::default()
    };
    let line = disk
        .line
        .or_else(|| link.rsplit_once(':')?.1.parse::<u64>().ok());
    panel.apply_disk(disk, false);
    if let Some(number) = line
        && number > 0
    {
        let row = (panel.doc.lines.len() as u64).min(number) as usize - 1;
        panel.page.mark = Some(row);
        panel.doc.go(Position { row, col: 0 }, false)
    }
    *f = panel;
    true
}

/// Starts a save. Until it has ended, no text counts as the one on disk.
pub(crate) fn begin_save(f: &mut FilePanel) -> FileJob {
    let text = f.unsaved();
    if text.is_some() {
        f.doc.saved = u64::MAX
    }
    f.doc.typing = None;
    f.job(text, false)
}
pub(crate) fn complete(
    f: &mut FilePanel,
    result: FileOutcome,
    save: bool,
    reload: bool,
    revision: u64,
) -> bool {
    match result {
        FileOutcome::Failed => false,
        FileOutcome::Saved(text) => {
            f.original = text;
            f.doc.saved = revision;
            f.doc.typing = None;
            f.stamp = None;
            true
        }
        FileOutcome::Read(disk) => {
            f.apply_disk(disk, reload && revision == f.doc.current) && (!save || !f.doc.dirty())
        }
        FileOutcome::Unchanged => true,
    }
}
pub fn save_file(f: &mut FilePanel) -> bool {
    if !f.editable() || f.other.is_some() {
        return false;
    }
    let result = begin_save(f).perform();
    complete(f, result, true, false, f.doc.current)
}
#[derive(Default)]
pub struct FileWork {
    running: Option<Worker<FileOutcome>>,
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
            Err(_) => FileOutcome::Failed,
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
    let work = if job.save {
        begin_save(f)
    } else {
        f.job(None, job.reload)
    };
    match Worker::start(notify, move || work.perform()) {
        Ok(w) => job.running = Some(w),
        Err(_) => file_error(s, job.save),
    }
}
fn file_error(s: &mut State, save: bool) {
    s.notice = if save {
        t!("Could not save the file.")
    } else {
        t!("Could not reload the file.")
    }
    .into();
    s.file.search.open = false;
    s.file.closing = false;
    s.file.resolving = false;
    s.file.quitting = false
}
