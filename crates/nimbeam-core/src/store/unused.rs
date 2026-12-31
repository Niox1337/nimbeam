use super::{index::conversations, lock::LOCK};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

const DAY: Duration = Duration::from_secs(86400);

/// The files of a folder that are older than `age`.
fn old_files(folder: &Path, age: Duration) -> impl Iterator<Item = (String, PathBuf)> + use<> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    files.filter_map(move |file| {
        let meta = file.metadata().ok().filter(|m| m.is_file())?;
        let old = meta.modified().ok()?.elapsed().ok()? > age;
        old.then(|| Some((file.file_name().into_string().ok()?, file.path())))?
    })
}

/// Whether `name` is `head` and an extension, with every character of `head` in `set`.
fn named(name: &str, set: fn(&u8) -> bool) -> bool {
    name.split_once('.').is_some_and(|(head, end)| {
        !head.is_empty()
            && head.bytes().all(|c| set(&c))
            && end.bytes().all(|c| c.is_ascii_alphanumeric())
    })
}

/// The names of the files that a text has after a slash, up to the first special character.
pub(super) fn names_in(text: &[u8]) -> impl Iterator<Item = &str> {
    let parts = text.split(|c| matches!(c, b'/' | b'\\'));
    parts.filter_map(|part| {
        let name = |c: &u8| c.is_ascii_alphanumeric() || *c == b'.';
        let end = part.iter().position(|c| !name(c)).unwrap_or(part.len());
        std::str::from_utf8(&part[..end]).ok()
    })
}

pub(super) fn is_pasted(name: &str) -> bool {
    named(name, u8::is_ascii_digit) && (name.ends_with(".png") || name.ends_with(".jpg"))
}

pub(super) fn is_media(name: &str) -> bool {
    name.find('.') == Some(16) && named(name, u8::is_ascii_hexdigit)
}

/// Removes pasted pictures and media of replies that no conversation, draft or setting names.
/// Every file stays when one of the texts cannot be read. The settings are in `data`.
pub fn remove_unused(store: &str, data: &str) -> io::Result<()> {
    let store = Path::new(store);
    let pasted = old_files(&store.join("attachments"), DAY).filter(|(name, _)| is_pasted(name));
    let media = old_files(&store.join("media"), DAY).filter(|(name, _)| is_media(name));
    let mut unused: HashMap<String, PathBuf> = pasted.chain(media).collect();
    if unused.is_empty() {
        return Ok(());
    }
    for folder in [store, Path::new(data)] {
        for file in fs::read_dir(folder)? {
            let path = file?.path();
            if path.is_dir() || path.ends_with(LOCK) {
                continue;
            }
            for name in names_in(&fs::read(&path)?) {
                unused.remove(name);
            }
        }
    }
    if unused.is_empty() {
        return Ok(());
    }
    let (conversations, whole) = conversations(store);
    if !whole {
        return Err(io::ErrorKind::InvalidData.into());
    }
    for name in conversations.values().flat_map(|known| &known.files) {
        unused.remove(name);
    }
    unused.values().try_for_each(fs::remove_file)
}

/// Removes copies of attached files that a connection left on this computer.
pub(crate) fn remove_old_uploads(data: &Path) {
    let copy = |name: &str| {
        let mut parts = name.splitn(3, '-').map(|p| p.parse::<u64>().is_ok());
        parts.next() == Some(true) && parts.next() == Some(true) && parts.next().is_some()
    };
    for (name, path) in old_files(&data.join("attachments"), DAY * 30) {
        if copy(&name) {
            let _ = fs::remove_file(path);
        }
    }
}

#[test]
fn only_old_files_that_nothing_names_go() -> io::Result<()> {
    let temp = crate::test_dir::TempDir::new()?;
    let data = Path::new(&temp.0);
    for folder in ["attachments", "media", "timeline", "archive"] {
        fs::create_dir(data.join(folder))?;
    }
    let old = std::time::SystemTime::now() - DAY * 40;
    let files = [
        ("attachments/1.png", false),
        ("attachments/2.png", true),
        ("attachments/3.png", true),
        ("attachments/mine.png", true),
        ("attachments/6.jpg", true),
        ("attachments/7.jpg", false),
        ("attachments/5-0-a b.txt", false),
        ("media/0123456789abcdef.mp4", true),
        ("media/fedcba9876543210.png", false),
    ];
    for (name, _) in files {
        let file = fs::File::create(data.join(name))?;
        file.set_modified(old)?
    }
    fs::write(data.join("attachments/4.png"), "")?;
    fs::write(data.join("drafts.json"), r#"["C:\\d\\attachments\\2.png"]"#)?;
    fs::write(data.join("timeline/1.json"), "x")?;
    let archived =
        "![a](</d/media/0123456789abcdef.mp4>) /d/attachments/3.png /d/attachments/6.jpg";
    let archived = zstd::encode_all(archived.as_bytes(), 0)?;
    fs::write(data.join("archive/2.json.zst"), archived)?;
    // An index without the number of its names does not know the photo.
    let mut index = serde_json::to_value(conversations(data).0)?;
    let known = &mut index["archive/2.json.zst"];
    known["names"] = 0.into();
    known["files"] = serde_json::json!(["0123456789abcdef.mp4", "3.png"]);
    fs::write(data.join("index.json"), index.to_string())?;
    remove_unused(&temp.0, &temp.0)?;
    remove_old_uploads(data);
    for (name, stays) in files {
        assert_eq!(data.join(name).exists(), stays, "{name}")
    }
    assert!(data.join("attachments/4.png").exists());
    Ok(())
}
