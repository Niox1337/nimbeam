use super::{index::conversations, is_companion, place::FILES};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

pub struct ThreadSize {
    pub id: u64,
    /// The title and folder, which only an archived thread has here.
    pub title: String,
    pub folder: String,
    pub archived: bool,
    /// The conversation with the pictures and media only it names.
    pub bytes: u64,
}

/// What the store takes on the disk.
#[derive(Default)]
pub struct Sizes {
    /// The largest first.
    pub threads: Vec<ThreadSize>,
    pub conversations: u64,
    pub files: u64,
}

/// Measures the store of the conversations in `dir`.
pub fn measure_store(dir: &str) -> Sizes {
    let store = Path::new(dir).parent().unwrap_or(Path::new(dir));
    let mut sizes = Sizes::default();
    let mut files = HashMap::new();
    for folder in ["attachments", "media"] {
        let list = fs::read_dir(store.join(folder)).into_iter().flatten();
        for file in list.flatten() {
            if let Ok(meta) = file.metadata()
                && meta.is_file()
                && let Ok(name) = file.file_name().into_string()
                && !is_companion(&name)
            {
                sizes.files += meta.len();
                files.insert(name, meta.len());
            }
        }
    }
    let entries = conversations(store).0;
    let mut seen = HashSet::new();
    for name in entries.values().flat_map(|known| &known.files) {
        if !seen.insert(name) {
            files.remove(name);
        }
    }
    for name in FILES {
        sizes.conversations += fs::metadata(store.join(name)).map_or(0, |m| m.len());
    }
    for (key, known) in entries {
        sizes.conversations += known.bytes;
        let Some((folder, name)) = key.split_once('/') else {
            continue;
        };
        let name = name.strip_suffix(".zst").unwrap_or(name);
        if let Some(Ok(id)) = name.strip_suffix(".json").map(str::parse) {
            let named = known.files.iter().filter_map(|name| files.get(name));
            sizes.threads.push(ThreadSize {
                id,
                title: known.title,
                folder: known.folder,
                archived: folder == "archive",
                bytes: known.bytes + named.sum::<u64>(),
            })
        }
    }
    sizes.threads.sort_by_key(|t| std::cmp::Reverse(t.bytes));
    sizes
}
