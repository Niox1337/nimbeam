//! The log of the app. Nothing is written before `open_log`, so the helper programs keep none.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

pub const LOG_FILE: &str = "nimbeam.log";
const OLD_FILE: &str = "nimbeam.old.log";
const LOG_BYTES: u64 = 1_048_576;

struct Log {
    dir: PathBuf,
    file: File,
    size: u64,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

impl Log {
    fn open(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let path = dir.join(LOG_FILE);
        if fs::metadata(&path).is_ok_and(|m| m.len() >= LOG_BYTES) {
            fs::rename(&path, dir.join(OLD_FILE))?
        }
        let mut options = File::options();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(path)?;
        let size = file.metadata()?.len();
        Ok(Self { dir, file, size })
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        if self.size >= LOG_BYTES {
            *self = Self::open(self.dir.clone())?
        }
        self.size += line.len() as u64;
        self.file.write_all(line.as_bytes())
    }
}

/// Starts the log in this folder. A full file becomes the old one.
pub fn open_log(dir: &str) {
    *LOG.lock().unwrap_or_else(PoisonError::into_inner) = Log::open(dir.into()).ok()
}

/// Adds a line with the time in UTC, without keys and the name of the home folder.
pub fn log(text: &str) {
    if let Some(log) = &mut *LOG.lock().unwrap_or_else(PoisonError::into_inner) {
        let home = crate::runtime::locate::home_dir();
        let text = clean(text.trim_end(), home.as_deref());
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH);
        let time = utc(seconds.map_or(0, |d| d.as_secs()));
        let _ = log.write(&format!("{time} {text}\n"));
    }
}

fn clean(text: &str, home: Option<&str>) -> String {
    let mut rest = match home.filter(|h| h.len() > 1) {
        Some(home) => text.replace(home, "~"),
        None => text.into(),
    };
    let mut out = String::with_capacity(rest.len());
    let marks = ["sk-", "ghp_", "Bearer ", "token=", "key="];
    while let Some((at, mark)) = marks
        .iter()
        .filter_map(|m| Some((rest.find(m)?, m)))
        .min_by_key(|(at, _)| *at)
    {
        let start = at + mark.len();
        out.push_str(&rest[..start]);
        let part = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let tail = rest[start..].trim_start_matches(part);
        if rest.len() - start - tail.len() >= 8 {
            out.push_str("***");
            rest = tail.into()
        } else {
            rest = rest[start..].into()
        }
    }
    out + &rest
}

fn utc(seconds: u64) -> String {
    let (days, rest) = (seconds / 86400 + 719_468, seconds % 86400);
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = era * 400 + year + u64::from(month < 3);
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year}-{month:02}-{date:02} {hour:02}:{minute:02}:{second:02}Z")
}

#[test]
fn the_log_hides_keys_and_the_home_folder() {
    let text = "/Users/ann/bin: key sk-abc12345678, Authorization: Bearer eyJhbGci.x-y_z end sk-1";
    assert_eq!(
        clean(text, Some("/Users/ann")),
        "~/bin: key sk-***, Authorization: Bearer *** end sk-1"
    );
    assert_eq!(utc(1_798_761_599), "2026-12-31 23:59:59Z");
    assert_eq!(utc(1_835_395_200), "2028-02-29 00:00:00Z");
}
