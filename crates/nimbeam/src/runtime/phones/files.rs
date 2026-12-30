use super::*;
use std::{fs, io};

const SIZE: usize = 12 * 1024 * 1024;
const COUNT: usize = 8;

#[derive(Default)]
pub(super) struct Uploads {
    pictures: HashMap<String, Picture>,
    pub expiry: Option<u64>,
}

#[derive(Default)]
struct Picture {
    data: Vec<u8>,
    bits: u32,
    left: u8,
    complete: bool,
}

impl Picture {
    fn append(&mut self, data: &str, last: bool) -> bool {
        let chunk = data.trim_end_matches('=');
        if data.len() - chunk.len() > 2 {
            return false;
        }
        for c in chunk.bytes() {
            let n = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return false,
            };
            self.bits = self.bits << 6 | u32::from(n);
            self.left += 6;
            if self.left >= 8 {
                if self.data.len() == SIZE {
                    return false;
                }
                self.left -= 8;
                self.data.push((self.bits >> self.left) as u8)
            }
        }
        if last || data.len() != chunk.len() {
            if self.left == 6
                || self.bits & ((1 << self.left) - 1) != 0
                || data.len() != chunk.len()
                    && usize::from(self.left) != 2 * (data.len() - chunk.len())
            {
                return false;
            }
            self.left = 0
        }
        self.complete = last;
        !last || extension(&self.data).is_some()
    }
}

fn extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else {
        None
    }
}

impl Uploads {
    pub fn add(&mut self, file: String, data: &str, last: bool) {
        if file.is_empty()
            || file.len() > MESSAGE
            || self.pictures.len() >= COUNT && !self.pictures.contains_key(&file)
        {
            return;
        }
        let picture = self.pictures.entry(file.clone()).or_default();
        if picture.complete || !picture.append(data, last) {
            self.pictures.remove(&file);
        }
    }

    pub fn take(&mut self, files: &[String]) -> Result<Vec<Vec<u8>>, Outcome> {
        let mut unique = HashSet::new();
        if files.len() > COUNT
            || files
                .iter()
                .any(|f| !unique.insert(f) || !self.pictures.get(f).is_some_and(|p| p.complete))
        {
            return Err(refused(mark!("Upload the pictures again.")));
        }
        Ok(files
            .iter()
            .filter_map(|f| self.pictures.remove(f).map(|p| p.data))
            .collect())
    }
}

pub(super) fn save(dir: &str, data: &[u8]) -> io::Result<String> {
    let ext = extension(data).ok_or(io::ErrorKind::InvalidData)?;
    let name = u64::from_ne_bytes(nimbeam_link::random()?);
    if ext == "png" {
        return crate::store_image(dir, data, name);
    }
    let folder = format!("{dir}/../attachments");
    fs::create_dir_all(dir)?;
    fs::create_dir_all(&folder)?;
    let path = fs::canonicalize(folder)?.join(format!("{name}.{ext}"));
    let path = path.to_str().ok_or(io::ErrorKind::InvalidData)?;
    crate::atomic_file(path, data, false)?;
    Ok(path.into())
}
