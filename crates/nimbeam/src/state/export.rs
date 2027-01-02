use super::*;
use crate::view::steps::step_words;
use std::fmt::Write;
/// A file that the user chooses a place for.
pub struct Export {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub fn timeline_files(
    s: &mut State,
    dir: &str,
    save_file: impl FnOnce(&str, &str) -> io::Result<Option<String>>,
) -> bool {
    if let Some(id) = s.timeline.deleting.take() {
        let Some(i) = s.stage.find(id) else {
            return false;
        };
        let folder = s.stage.threads[i].home().to_owned();
        if s.git.thread != Some(id) && s.stage.delete(dir, id) {
            s.tabs.forget(id);
            s.unsaved.remove(&id);
            s.history.forget(id, &folder);
            s.unread.remove(&id);
            if s.current == Some(id) {
                s.composer.clear();
                s.update(Msg::New)
            }
            forget_draft(s, dir, id)
        } else {
            s.notice = t!("The thread could not be deleted.").into()
        }
        return true;
    }
    if let Some(id) = s.timeline.exporting.take()
        && let Some(i) = s.stage.find(id)
    {
        if !ensure_entries(s, dir, i) {
            return true;
        }
        match save_file(&format!("{}.md", t!("Thread {id}", id)), "md") {
            Ok(Some(path)) => {
                if atomic_file(&path, markdown_thread(&s.stage.threads[i]).as_bytes(), true)
                    .is_err()
                {
                    s.notice = t!("The thread could not be saved to {path}.", path)
                }
            }
            Ok(None) => {}
            Err(_) => s.notice = t!("The save dialogue could not be opened.").into(),
        }
        return true;
    }
    false
}
pub fn markdown_thread(t: &Thread) -> String {
    let mut out = format!("# {}\n\n{}  \n{}\n", t.title, t!("Folder"), t.folder);
    for e in &t.entries {
        let agent = e.agent.label();
        let _ = match e.kind {
            EntryKind::Prompt if e.from.is_some() => {
                let head = if e.from == Some(t.id) {
                    t!("From {name}", name = agent)
                } else {
                    t!("Another thread to {agent}", agent)
                };
                writeln!(out, "\n## {head}\n\n{}", e.text)
            }
            EntryKind::Prompt => {
                let head = t!("You to {agent}", agent);
                writeln!(out, "\n## {head}\n\n{}", e.text)
            }
            EntryKind::Reply => writeln!(out, "\n## {agent}\n\n{}", e.reply()),
            EntryKind::Fault => {
                let head = t!("{agent} error", agent);
                writeln!(out, "\n## {head}\n\n{}", tr(&e.text))
            }
            EntryKind::Step => writeln!(
                out,
                "\n- **{agent}** {}",
                headline(&step_words(&e.text), 120).replace(['\n', '\r'], " ")
            ),
            EntryKind::Score => {
                let _ = writeln!(out, "\n## {}", step_words(&e.text));
                for part in &t.score {
                    let _ = writeln!(
                        out,
                        "\n### {} ({})\n\n{}",
                        part.title,
                        part.agent.label(),
                        part.prompt
                    );
                    if !part.result.is_empty() {
                        let result = match part.status {
                            PartStatus::Failed => tr(&part.result),
                            _ => &part.result,
                        };
                        let _ = writeln!(out, "\n{result}");
                    }
                }
                Ok(())
            }
        };
    }
    out
}
pub fn atomic_file(path: &str, bytes: &[u8], replace: bool) -> io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let tmp = format!(
        "{path}.{}.{}.new",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = options.write(true).create_new(true).open(&tmp)?;
    let result = f
        .write_all(bytes)
        .and_then(|()| nimbeam_core::flush_file(&f));
    drop(f);
    let result = result.and_then(|()| {
        if replace {
            fs::rename(&tmp, path)
        } else {
            nimbeam_core::publish(&tmp, path)
        }
    });
    if !replace || result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
