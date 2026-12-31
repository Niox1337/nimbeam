use super::list::summary;
use super::unused::{is_media, is_pasted, names_in};
use crate::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
    sync::{Mutex, PoisonError},
    time::UNIX_EPOCH,
};

/// Which names of files the index holds. Another number makes it read every conversation again.
const NAMES: u8 = 1;

/// What a saved conversation holds, as long as its file keeps its size and time.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
pub(super) struct Known {
    pub bytes: u64,
    changed: u64,
    names: u8,
    /// The title and folder of an archived thread.
    pub title: String,
    pub folder: String,
    /// The names of its pasted pictures and media.
    pub files: BTreeSet<String>,
}

/// What every conversation holds by its folder and file name, and whether all could be read. Only
/// files that changed since the last call are read.
pub(super) fn conversations(store: &Path) -> (BTreeMap<String, Known>, bool) {
    static GATE: Mutex<()> = Mutex::new(());
    let _gate = GATE.lock().unwrap_or_else(PoisonError::into_inner);
    let path = store.join("index.json");
    let before = fs::read(&path).ok();
    let before = before.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let before: BTreeMap<String, Known> = before.unwrap_or_default();
    let (mut now, mut whole, mut text) = (BTreeMap::new(), true, Vec::new());
    for folder in ["timeline", "archive"] {
        let files = match fs::read_dir(store.join(folder)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                whole = false;
                continue;
            }
            Ok(files) => files,
        };
        for file in files {
            let Some((name, path)) = file
                .ok()
                .and_then(|f| Some((f.file_name().into_string().ok()?, f.path())))
            else {
                whole = false;
                continue;
            };
            if path.is_dir() || is_companion(&name) {
                continue;
            }
            let key = format!("{folder}/{name}");
            match read_known(&path, folder == "archive", before.get(&key), &mut text) {
                Ok(known) => {
                    now.insert(key, known);
                }
                Err(_) => whole = false,
            }
        }
    }
    if now != before
        && let Ok(text) = serde_json::to_string(&now)
    {
        let _ = write_whole(&path.to_string_lossy(), &text);
    }
    (now, whole)
}

fn read_known(
    path: &Path,
    archived: bool,
    before: Option<&Known>,
    text: &mut Vec<u8>,
) -> io::Result<Known> {
    let meta = fs::metadata(path)?;
    let changed = meta.modified()?.duration_since(UNIX_EPOCH);
    let changed = changed.map_or(0, |at| at.as_nanos() as u64);
    if let Some(known) =
        before.filter(|k| k.bytes == meta.len() && k.changed == changed && k.names == NAMES)
    {
        return Ok(known.clone());
    }
    read_stored(path, text)?;
    let files = names_in(text).filter(|name| is_pasted(name) || is_media(name));
    let mut known = Known {
        bytes: meta.len(),
        changed,
        names: NAMES,
        files: files.map(String::from).collect(),
        ..Default::default()
    };
    if archived && let Ok(t) = summary(text) {
        known.folder = t.home().into();
        known.title = t.title
    }
    Ok(known)
}
