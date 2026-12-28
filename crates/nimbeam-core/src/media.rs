use crate::{host_of, is_remote, own_path, percent_decode, remote_folder, store_dir, text_at};
use serde_json::Value;
use std::{
    fs,
    hash::{DefaultHasher, Hasher},
    path::Path,
};

const LIMIT: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Picture,
    Video,
    Audio,
}

/// The kind of media a link leads to by its name. Web pages are none.
pub fn media(link: &str) -> Option<Media> {
    if link.starts_with("data:image/") {
        return Some(Media::Picture);
    }
    if link.contains("://") && !link.starts_with("file:///") {
        return None;
    }
    let end = Path::new(link).extension()?.to_str()?.to_ascii_lowercase();
    Some(match end.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico" | "svg"
        | "heic" | "avif" => Media::Picture,
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" => Media::Video,
        "mp3" | "m4a" | "aac" | "wav" | "flac" | "ogg" | "opus" | "aiff" => Media::Audio,
        _ => return None,
    })
}

fn media_dir() -> String {
    format!("{}/media", store_dir()).replace('\\', "/")
}

/// The file a link of a reply leads to, from the folder of its thread. A server in the network is
/// never asked for a file.
pub fn media_path(folder: &str, link: &str) -> Option<String> {
    media(link).filter(|_| !link.starts_with("data:"))?;
    let path = percent_decode(link.strip_prefix("file://").unwrap_or(link));
    let mut path = path.as_str();
    let drive = |p: &str| p.as_bytes().get(1) == Some(&b':');
    if path.starts_with('/') && drive(&path[1..]) {
        path = &path[1..]
    }
    let slash = |c: char| c == '/' || c == '\\';
    if path.chars().take_while(|&c| slash(c)).count() > 1 || path.contains('\0') {
        return None;
    }
    if path.starts_with(&media_dir()) && !path.contains("..") {
        return Some(path.into());
    }
    let full = path.starts_with(slash) || drive(path);
    if !is_remote(folder) {
        let path = Path::new(folder).join(path);
        return path.into_os_string().into_string().ok();
    }
    let target = host_of(folder)?;
    let own = own_path(folder);
    let path = if full {
        path.into()
    } else {
        format!("{}/{path}", own.trim_end_matches(slash))
    };
    Some(remote_folder(&target, &path))
}

pub fn read_media(path: &str) -> Option<Vec<u8>> {
    if !is_remote(path) {
        return crate::bounded(Path::new(path), LIMIT, false);
    }
    let path = Path::new(path);
    let known = winc_backend::fs::metadata(path).ok()?;
    (known.is_file() && known.len <= LIMIT)
        .then(|| winc_backend::fs::read(path).ok())
        .flatten()
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut n) = (0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8)
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Stores media of a message in the data folder and returns the link to it.
fn store(mime: &str, data: &str) -> Option<String> {
    let end = match mime.split(';').next()? {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/aac" | "audio/m4a" => "m4a",
        "audio/ogg" | "audio/opus" => "ogg",
        "audio/flac" => "flac",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        _ => return None,
    };
    save(end, &from_base64(data)?)
}

fn save(end: &str, bytes: &[u8]) -> Option<String> {
    let mut hash = DefaultHasher::new();
    hash.write(bytes);
    let dir = media_dir();
    let path = format!("{dir}/{:016x}.{end}", hash.finish());
    if fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64) {
        return Some(path);
    }
    fs::create_dir_all(&dir).ok()?;
    fs::write(&path, bytes).ok()?;
    Some(path)
}

/// The file on this computer that another program can open for a link.
pub fn media_file(folder: &str, link: &str) -> Option<String> {
    if let Some(data) = link.strip_prefix("data:") {
        let (mime, data) = data.split_once(";base64,")?;
        return store(mime, data);
    }
    let path = media_path(folder, link)?;
    if !is_remote(&path) {
        return Path::new(&path).is_file().then_some(path);
    }
    let end = Path::new(&path).extension()?.to_str()?;
    save(&end.to_ascii_lowercase(), &read_media(&path)?)
}

fn shown(path: &str, name: &str) -> String {
    let name = name.replace(['[', ']', '\n', '\\'], " ");
    format!("![{name}](<{path}>)")
}

/// The Markdown for a block of a message that is not text.
pub(crate) fn media_text(block: &Value) -> Option<String> {
    let block = if text_at(block, "type") == "content" {
        &block["content"]
    } else {
        block
    };
    let first = |of: &Value, names: [&str; 2]| -> String {
        let found = names.iter().map(|name| text_at(of, name));
        found
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("")
            .into()
    };
    let kind = text_at(block, "type");
    match kind {
        "image" | "audio" | "video" | "inputImage" => {
            let from = if block["source"].is_object() {
                &block["source"]
            } else {
                block
            };
            let url = text_at(block, "imageUrl");
            let (mime, data) = match url.strip_prefix("data:").and_then(|u| u.split_once(',')) {
                Some((mime, data)) => (mime.to_owned(), data),
                None => (
                    first(from, ["mimeType", "media_type"]),
                    text_at(from, "data"),
                ),
            };
            let name = if kind == "inputImage" { "image" } else { kind };
            Some(shown(&store(&mime, data)?, name))
        }
        "resource" => {
            let from = &block["resource"];
            let path = store(text_at(from, "mimeType"), text_at(from, "blob"))?;
            Some(shown(&path, text_at(from, "uri")))
        }
        "resource_link" => {
            let uri = text_at(block, "uri");
            let name = first(block, ["title", "name"]);
            if uri.is_empty() || uri.contains(['<', '>', '\n']) {
                None
            } else if media(uri).is_some() {
                Some(shown(uri, &name))
            } else {
                let name = if name.is_empty() { uri } else { &name };
                Some(format!("[{}](<{uri}>)", name.replace(['[', ']'], " ")))
            }
        }
        _ => None,
    }
}

/// The links to stored media at the end of the output of a tool.
pub fn stored_media(output: &str) -> impl Iterator<Item = &str> {
    let lines = output.lines().filter_map(|line| {
        let (_, link) = line.strip_prefix("![")?.split_once("](<")?;
        link.strip_suffix(">)")
    });
    let dir = media_dir();
    lines.filter(move |link| link.starts_with(&dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_never_reach_a_server() {
        for link in [
            "//server/share/a.png",
            "\\\\server\\share\\a.png",
            "\\/server/a.png",
            "file:////server/a.png",
            "file://server/share/a.png",
            "%5C%5Cserver%5Cshare%5Ca.png",
            "https://example.com/a.png",
        ] {
            assert_eq!(media_path("/work", link), None, "{link}")
        }
        let path = media_path("/work", "out/a%20b.png").expect("a path");
        assert_eq!(Path::new(&path), Path::new("/work").join("out/a b.png"));
        assert_eq!(from_base64("aGVsbG8="), Some(b"hello".to_vec()));
    }
}
