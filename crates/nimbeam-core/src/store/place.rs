use super::lock::{claim_store, leave_store};
use crate::*;
use nimbeam_locale::t;
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::SystemTime,
};

/// The folders with conversations and their files.
const FOLDERS: [&str; 4] = ["attachments", "media", "timeline", "archive"];
pub(super) const FILES: [&str; 7] = [
    "drafts.json",
    "usage.json",
    "activity.json",
    "commands.json",
    "models.json",
    "index.json",
    "list.json",
];
static CURRENT: OnceLock<String> = OnceLock::new();

/// Where the conversations are. An empty folder is the data folder.
#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
struct Place {
    folder: String,
    /// The folder the next start moves them to.
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<String>,
    /// What the next start tells the user.
    #[serde(skip_serializing_if = "String::is_empty")]
    notice: String,
}

fn place_file() -> String {
    format!("{}/storage.json", data_dir())
}

fn read_place() -> io::Result<Place> {
    match fs::read(place_file()) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Place::default()),
        bytes => Ok(serde_json::from_slice(&bytes?)?),
    }
}

fn write_place(place: &Place) -> io::Result<()> {
    fs::create_dir_all(data_dir())?;
    write_whole(&place_file(), &serde_json::to_string(place)?)
}

/// The folder in use for conversations and their files.
pub fn store_dir() -> String {
    CURRENT.get().cloned().unwrap_or_else(data_dir)
}

/// The folder for conversations inside a chosen folder.
pub fn store_in(chosen: &str) -> Result<String, &'static str> {
    if chosen.contains(['%', '<', '>', '\n']) {
        return Err(t!("Choose a folder without %, < or > in its path."));
    }
    let path = Path::new(chosen);
    let own = path.file_name().is_some_and(|name| name == "Nimbeam") || is_store(chosen);
    let target = if own {
        path.to_owned()
    } else {
        path.join("Nimbeam")
    };
    let used = [store_dir(), data_dir()].map(|dir| fs::canonicalize(&dir).unwrap_or(dir.into()));
    let real = fs::canonicalize(path).unwrap_or(path.into());
    if used.iter().any(|dir| real != *dir && real.starts_with(dir)) {
        return Err(t!("Choose a folder outside Nimbeam's data folder."));
    }
    target
        .into_os_string()
        .into_string()
        .map_err(|_| t!("Could not read the name of this folder."))
}

/// Lets the next start move the conversations. An empty folder is the data folder.
pub fn choose_store(folder: &str) -> io::Result<()> {
    let mut place = read_place()?;
    place.next = Some(folder.into());
    write_place(&place)
}

/// Keeps what `open_store` returned for the next start.
pub fn keep_notice(notice: String) -> io::Result<()> {
    let mut place = read_place()?;
    place.notice = notice;
    write_place(&place)
}

/// The folder the user has chosen for the conversations, when it is there.
pub fn chosen_store() -> Option<String> {
    let folder = read_place().ok()?.folder;
    is_store(&folder).then_some(folder)
}

/// Whether the user has chosen a folder, which can be out of reach.
pub fn has_chosen_store() -> bool {
    read_place().is_ok_and(|place| !place.folder.is_empty())
}

fn is_store(folder: &str) -> bool {
    Path::new(folder).join("timeline").is_dir()
}

/// Opens the chosen folder, moves the conversations first when that is due, and returns what the
/// user should know.
pub fn open_store() -> String {
    let data = data_dir();
    let Ok(mut place) = read_place() else {
        return t!(
            "Could not read storage.json. The conversations in the chosen folder are not shown."
        )
        .into();
    };
    let mut notices = Vec::new();
    let (mut kept, mut left) = (0, 0);
    if !place.notice.is_empty() {
        notices.push(std::mem::take(&mut place.notice));
        let _ = write_place(&place);
    }
    if let Some(next) = place.next.take() {
        let folder = |name: &str| if name.is_empty() { &data } else { name }.to_owned();
        let (from, to) = (folder(&place.folder), folder(&next));
        let chosen = Place {
            folder: next,
            ..Default::default()
        };
        let moved = if from == to || to == data && !is_store(&from) {
            write_place(&chosen).map(|()| (0, 0))
        } else if from != data && !is_store(&from) {
            Err(io::Error::other(t!(
                "{folder} is not available",
                folder = from
            )))
        } else if !claim_store(&to) {
            Err(io::Error::other(t!("another Nimbeam has it open")))
        } else {
            gather(&from, &to, || write_place(&chosen))
        };
        match moved {
            Ok(n) => {
                (kept, left) = n;
                if from != data && !same_folder(Path::new(&from), Path::new(&to)) {
                    leave_store(&from)
                }
                place = chosen
            }
            Err(e) => {
                let _ = write_place(&place);
                notices.push(t!("Could not move the conversations to {to}: {e}.", to, e))
            }
        }
    }
    if !place.folder.is_empty() {
        if is_store(&place.folder) {
            if has_files(&data) {
                match gather(&data, &place.folder, || Ok(())) {
                    Ok(n) => (kept, left) = (kept + n.0, left + n.1),
                    Err(_) => notices.push(t!("Some conversations are still in {data}.", data)),
                }
            }
            let _ = CURRENT.set(place.folder);
        } else {
            notices.push(t!(
                "{folder} is not available. New conversations stay in the data folder until it is back.",
                folder = place.folder
            ))
        }
    }
    if kept > 0 {
        notices.push(t!(
            "{kept} files were not moved, because the new folder has other files with their names.",
            kept
        ))
    }
    if left > 0 {
        notices.push(t!(
            "{left} files were moved, but could not be removed from the old folder.",
            left
        ))
    }
    notices.join("\n")
}

fn has_files(store: &str) -> bool {
    let store = Path::new(store);
    FILES.iter().any(|name| store.join(name).is_file())
        || FOLDERS.iter().any(|name| {
            fs::read_dir(store.join(name)).is_ok_and(|mut files| files.next().is_some())
        })
}

/// Copies every file, calls `commit` and then removes the files it has copied. A failure before that
/// removes the copies. Returns how many files stay because another one has their name, and how many
/// copied ones could not be removed.
fn gather(
    from: &str,
    to: &str,
    commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<(usize, usize)> {
    if same_folder(Path::new(from), Path::new(to)) {
        return commit().map(|()| (0, 0));
    }
    let mut made = Vec::new();
    let copied = copy_all(from, to, &mut made).and_then(|copied| commit().map(|()| copied));
    let (done, kept) = copied.inspect_err(|_| {
        for path in &made {
            let _ = fs::remove_file(path);
        }
        remove_empty(to, from)
    })?;
    let left = done.iter().filter(|path| fs::remove_file(path).is_err());
    let left = left.count();
    remove_empty(from, to);
    Ok((kept, left))
}

/// Removes the empty folders of a store that the other one does not use.
fn remove_empty(store: &str, other: &str) {
    for name in FOLDERS {
        let folder = Path::new(store).join(name);
        if !same_folder(&folder, &Path::new(other).join(name)) {
            let _ = fs::remove_dir(folder);
        }
    }
}

/// Whether two paths lead to the same folder.
pub(super) fn same_folder(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    let id = |path: &Path| {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(path).map(|meta| (meta.dev(), meta.ino()))
    };
    #[cfg(windows)]
    let id = |path: &Path| fs::canonicalize(path);
    matches!((id(a), id(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether two paths lead to the same name in the same folder. Another name of a file is not it.
fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(a), Ok(b)) = (fs::canonicalize(a), fs::canonicalize(b)) else {
        return false;
    };
    a.file_name() == b.file_name()
        && a.parent()
            .zip(b.parent())
            .is_some_and(|(a, b)| same_folder(a, b))
}

fn copy_all(from: &str, to: &str, made: &mut Vec<PathBuf>) -> io::Result<(Vec<PathBuf>, usize)> {
    let (mut done, mut kept) = (Vec::new(), 0);
    let (source, target) = (Path::new(from), Path::new(to));
    protect_threads(&format!("{to}/timeline"))?;
    let links = moved_links(from, to)?;
    for folder in FOLDERS {
        let files = match fs::read_dir(source.join(folder)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            files => files?,
        };
        fs::create_dir_all(target.join(folder))?;
        for file in files {
            let path = file?.path();
            let Some(name) = path.file_name().filter(|_| path.is_file()) else {
                continue;
            };
            if is_companion(&name.to_string_lossy()) {
                continue;
            }
            let to = target.join(folder).join(name);
            if same_file(&path, &to) {
                continue;
            }
            let bytes = moved_text(&path, &links)?;
            if copy_file(&path, &to, bytes.as_deref(), made)? {
                done.push(path)
            } else {
                kept += 1
            }
        }
    }
    for name in FILES {
        let (path, to) = (source.join(name), target.join(name));
        if !path.is_file() || same_file(&path, &to) {
            continue;
        }
        let bytes = moved_text(&path, &links)?;
        if !copy_file(&path, &to, bytes.as_deref(), made)?
            && matches!(name, "drafts.json" | "usage.json" | "activity.json")
        {
            let mut rows: Vec<Value> = serde_json::from_slice(&fs::read(&to)?)?;
            let bytes = bytes.map_or_else(|| fs::read(&path), Ok)?;
            for row in serde_json::from_slice::<Vec<Value>>(&bytes)? {
                if !rows.contains(&row) {
                    rows.push(row)
                }
            }
            write_whole(&to.to_string_lossy(), &serde_json::to_string(&rows)?)?
        }
        done.push(path)
    }
    // The flush of one file makes the drive write what the others have handed over.
    if let Some(last) = made.last() {
        flush_file(&fs::File::options().write(true).open(last)?)?
    }
    Ok((done, kept))
}

/// Copies a file, or stores the bytes in its place. False when another file has the name.
fn copy_file(
    from: &Path,
    to: &Path,
    bytes: Option<&[u8]>,
    made: &mut Vec<PathBuf>,
) -> io::Result<bool> {
    if bytes.is_none() && fs::hard_link(from, to).is_ok() {
        made.push(to.to_owned());
        return Ok(true);
    }
    let bytes = match bytes {
        Some(bytes) => bytes,
        None => &fs::read(from)?,
    };
    if to.try_exists()? {
        return Ok(fs::read(to)? == bytes);
    }
    let name = to.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
    let changed = fs::metadata(from)?.modified();
    let flush = |file: &fs::File| {
        file.set_modified(changed.unwrap_or_else(|_| SystemTime::now()))?;
        hand_over(file)
    };
    write_staged(name, bytes, flush, || Ok(true), true)?;
    made.push(to.to_owned());
    Ok(true)
}

/// Gives the content of a file to the drive.
pub(super) fn hand_over(file: &fs::File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: The file is open during the call.
        if unsafe { libc::fsync(file.as_raw_fd()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(windows)]
    file.sync_all()
}

/// The start of every path to a stored file before and after the move.
fn moved_links(from: &str, to: &str) -> io::Result<Vec<(String, String)>> {
    let real = |path: &str| -> io::Result<String> {
        let path = fs::canonicalize(path)?.into_os_string().into_string();
        path.map_err(|_| io::ErrorKind::InvalidFilename.into())
    };
    let slashes = |path: &str| path.replace('\\', "/");
    let (old, new) = (real(from)?, real(to)?);
    let sep = std::path::MAIN_SEPARATOR;
    let mut links = Vec::new();
    for folder in ["attachments", "media"] {
        for (old, new, sep) in [
            (old.clone(), new.clone(), sep),
            (plain(&old).into(), plain(&new).into(), sep),
            (slashes(from), slashes(to), '/'),
            (slashes(&plain(&old)), slashes(&plain(&new)), '/'),
        ] {
            let link = |path: &str| format!("{path}{sep}{folder}{sep}");
            links.push((link(&old), link(&new)))
        }
    }
    Ok(links)
}

/// The text of a conversation with new paths to the stored files it names. None keeps the file.
fn moved_text(path: &Path, links: &[(String, String)]) -> io::Result<Option<Vec<u8>>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let packed = name.ends_with(".json.zst");
    if !packed && !name.ends_with(".json") {
        return Ok(None);
    }
    let text = stored(path).unwrap_or_default();
    let text = std::str::from_utf8(&text).unwrap_or_default();
    if !text.contains("attachments") && !text.contains("media") {
        return Ok(None);
    }
    if let Ok(mut value) = serde_json::from_str(text)
        && move_links(&mut value, links)
    {
        let text = serde_json::to_vec(&value)?;
        return if packed {
            compress(&text).map(Some)
        } else {
            Ok(Some(text))
        };
    }
    Ok(None)
}

fn move_links(value: &mut Value, links: &[(String, String)]) -> bool {
    match value {
        Value::String(text) => {
            let Some(moved) = replace_links(text, links) else {
                return false;
            };
            *text = moved;
            true
        }
        Value::Array(rows) => rows
            .iter_mut()
            .fold(false, |any, v| move_links(v, links) | any),
        Value::Object(fields) => {
            let values = fields.values_mut();
            values.fold(false, |any, v| move_links(v, links) | any)
        }
        _ => false,
    }
}

fn replace_links(text: &str, links: &[(String, String)]) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((at, (old, new))) = links
        .iter()
        .filter_map(|link| Some((rest.find(&link.0)?, link)))
        .min_by_key(|(at, _)| *at)
    {
        out.push_str(&rest[..at]);
        let inside = |c: char| c.is_alphanumeric() || "/\\._-~".contains(c);
        let part = out.ends_with(inside) && !out.ends_with("://");
        out.push_str(if part { old } else { new });
        rest = &rest[at + old.len()..];
    }
    (!out.is_empty() && out != text[..text.len() - rest.len()]).then(|| out + rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    #[test]
    fn a_move_keeps_every_conversation_and_its_files() -> io::Result<()> {
        let temp = TempDir::new()?;
        let (from, to) = (&format!("{}/a", temp.0), &format!("{}/b c", temp.0));
        let dir = &format!("{from}/timeline");
        fs::create_dir_all(format!("{from}/attachments"))?;
        let picture = fs::canonicalize(from)?.join("attachments").join("5.png");
        fs::write(&picture, "picture")?;
        for id in [1, 2, 3] {
            let mut t = Thread::new(id, "Test", Setup::default());
            let text = format!("See\n{} and /x{from}/attachments/5.png", picture.display());
            t.push(EntryKind::Prompt, Agent::Claude, text);
            save(dir, &t)?;
        }
        archive(dir, 2)?;
        pack_archive(dir);
        let old = SystemTime::now() - std::time::Duration::from_secs(9000);
        let file = fs::OpenOptions::new()
            .write(true)
            .open(format!("{dir}/1.json"))?;
        file.set_modified(old)?;
        fs::write(format!("{from}/drafts.json"), r#"[{"thread":1}]"#)?;
        // The new folder has another thread with the same id and an own draft.
        let new = &format!("{to}/timeline");
        let other = {
            let mut t = Thread::new(3, "Other", Setup::default());
            t.push(EntryKind::Prompt, Agent::Claude, "Other");
            t
        };
        save(new, &other)?;
        fs::write(format!("{to}/drafts.json"), r#"[{"thread":3}]"#)?;

        assert!(gather(from, to, || Err(io::ErrorKind::Other.into())).is_err());
        assert_eq!((load(dir).len(), load(new).len()), (2, 1));
        assert!(!Path::new(&format!("{to}/attachments")).exists());

        assert_eq!(gather(from, to, || Ok(()))?, (1, 0));
        assert_eq!((load(dir).len(), load(new).len()), (1, 2));
        assert_eq!(archived(new).0[0].id, 2);
        assert_eq!(fs::metadata(format!("{new}/1.json"))?.modified()?, old);
        assert_eq!(load_drafts(new)?.len(), 2);
        restore_archived(new, 2)?;
        for id in [1, 2] {
            let text = String::from_utf8(fs::read(format!("{new}/{id}.json"))?).expect("text");
            let t: Thread = serde_json::from_str(&text)?;
            let link = t.entries[0].text.lines().nth(1).expect("a path");
            let (link, rest) = link.split_once(" and ").expect("two paths");
            assert_eq!(fs::read_to_string(link)?, "picture");
            assert_eq!(rest, format!("/x{from}/attachments/5.png"));
        }
        assert!(!picture.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_move_to_the_same_files_removes_nothing() -> io::Result<()> {
        use std::os::unix::fs::symlink;
        let temp = TempDir::new()?;
        let [real, link, part] = ["real", "link", "part"].map(|name| format!("{}/{name}", temp.0));
        fs::create_dir_all(format!("{real}/timeline"))?;
        fs::create_dir(format!("{real}/media"))?;
        let files = ["timeline/1.json", "drafts.json"].map(|name| format!("{real}/{name}"));
        for file in &files {
            fs::write(file, "[]")?
        }
        // One store is a link to the whole folder, the other has links to its parts.
        symlink(&real, &link)?;
        fs::create_dir(&part)?;
        for name in ["timeline", "media", "drafts.json"] {
            symlink(format!("{real}/{name}"), format!("{part}/{name}"))?
        }
        for (from, to) in [
            (&real, &link),
            (&link, &real),
            (&real, &format!("{link}/../real/")),
            (&real, &part),
            (&part, &real),
        ] {
            assert_eq!(gather(from, to, || Ok(()))?, (0, 0));
            assert!(files.iter().all(|file| Path::new(file).is_file()));
            assert!(Path::new(&format!("{real}/media")).is_dir());
        }
        Ok(())
    }
}
