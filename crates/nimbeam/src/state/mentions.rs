use super::*;
#[derive(Default)]
pub struct Mentions {
    pub start: Option<usize>,
    pub selected: usize,
    pub matches: Vec<usize>,
    pub files: Vec<String>,
    pub commands: Vec<Slash>,
    pub folder: String,
    pub loading: bool,
}
impl Mentions {
    pub fn close(&mut self) {
        self.start = None;
        self.selected = 0;
        self.matches.clear();
        self.files.clear();
        self.commands.clear();
        self.folder.clear()
    }
    pub fn count(&self) -> usize {
        self.matches.len() + self.commands.len()
    }
    pub fn step(&mut self, down: bool) {
        let n = self.count();
        if n > 0 {
            self.selected = cycle(self.selected, n, down)
        }
    }
}
fn range_start(text: &str, start: usize, end: usize) -> usize {
    let mut dash = false;
    if let Some(bytes) = text.as_bytes().get(start..end) {
        for (i, &b) in bytes.iter().enumerate().rev() {
            match b {
                b'#' => return start + i,
                b'-' if !dash => dash = true,
                b'0'..=b'9' => {}
                _ => break,
            }
        }
    }
    end
}
pub fn mention_name(path: &str) -> String {
    if path.contains([' ', '"']) {
        format!("@\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        format!("@{path}")
    }
}
pub fn reference_lines(c: &mut Composer, f: &FilePanel) {
    let a = f.doc.sel.start();
    let b = f.doc.sel.end();
    if a == b {
        return;
    }
    let last = if b.col == 0 && b.row > a.row {
        b.row
    } else {
        b.row.saturating_add(1)
    };
    let path = f
        .path
        .strip_prefix(&format!("{}/", f.folder))
        .unwrap_or(&f.path);
    let prefix = if c
        .selection
        .start
        .checked_sub(1)
        .and_then(|at| c.field.as_bytes().get(at))
        .is_some_and(|b| !b.is_ascii_whitespace())
    {
        " "
    } else {
        ""
    };
    c.insert(&format!(
        "{prefix}{}#{}-{last} ",
        mention_name(path),
        a.row.saturating_add(1)
    ))
}
impl Composer {
    pub fn match_files(&mut self) {
        let m = &mut self.mentions;
        m.commands.clear();
        let end = self.selection.end;
        let Some(prefix) = self.field.get(..end) else {
            m.close();
            return;
        };
        let Some(start) = prefix.rfind('@') else {
            m.close();
            return;
        };
        let from = start + 1;
        if !self.selection.is_empty()
            || prefix.as_bytes()[from..]
                .iter()
                .any(u8::is_ascii_whitespace)
        {
            m.close();
            return;
        }
        let query = fuzzy::normalize(&prefix[from..range_start(prefix, from, end)]);
        m.start = Some(start);
        m.matches.clear();
        m.selected = 0;
        let mut scratch = fuzzy::Scratch::default();
        let mut found: Vec<(u32, usize)> = Vec::new();
        for (k, path) in m.files.iter().enumerate() {
            if let Some(points) = fuzzy::score(&query, path, &mut scratch) {
                found.push((points, k))
            }
        }
        found.sort_by_key(|&(points, k)| (std::cmp::Reverse(points), k));
        m.matches.extend(found.into_iter().map(|(_, k)| k))
    }
    pub fn insert_mention(&mut self, at: usize) {
        let end = self.selection.end;
        if let Some(item) = self.mentions.commands.get(at) {
            self.replace(0..end, &format!("/{} ", item.name));
            return;
        }
        let Some(start) = self.mentions.start else {
            return;
        };
        let Some(path) = self
            .mentions
            .matches
            .get(at)
            .and_then(|&k| self.mentions.files.get(k))
        else {
            return;
        };
        let Some(suffix) = self
            .field
            .get(range_start(&self.field, start.saturating_add(1), end)..end)
        else {
            return;
        };
        self.replace(start..end, &format!("{}{suffix} ", mention_name(path)))
    }
}
pub struct Listing {
    pub folder: String,
    pub files: Option<Vec<String>>,
}
fn git_files(folder: &str) -> Option<Vec<String>> {
    use std::{
        io::Read,
        process::{Command, Stdio},
        sync::mpsc,
        time::Duration,
    };
    let mut command = Command::new("git");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    let mut child = command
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
pub fn list_files(folder: String) -> Listing {
    let files = git_files(&folder).or_else(|| walk_files(&folder));
    Listing { folder, files }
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
pub fn listings(
    s: &mut State,
    found: Option<Listing>,
    tx: std::sync::mpsc::Sender<Listing>,
    wake: impl FnOnce() + Send + 'static,
) {
    if let Some(found) = found {
        let m = &mut s.composer.mentions;
        m.loading = false;
        if m.start.is_some() && found.folder == s.setup.folder {
            if let Some(files) = found.files {
                m.files = files;
                m.folder = found.folder;
                s.composer.match_files()
            } else {
                s.notice = "Could not read the folder.".into();
                m.close()
            }
        }
    }
    let m = &mut s.composer.mentions;
    if m.loading || m.start.is_none() || m.folder == s.setup.folder {
        return;
    }
    let folder = s.setup.folder.clone();
    m.loading = std::thread::Builder::new()
        .spawn(move || {
            if tx.send(list_files(folder)).is_ok() {
                wake()
            }
        })
        .is_ok();
    if !m.loading {
        s.notice = "Could not search for files.".into();
        m.close()
    }
}
