use crate::config::{document, merge_config, read_config};
use crate::*;
use nimbeam_locale::t;
use serde_json::Value;
use std::{
    borrow::Cow,
    fs,
    io::{self, Read},
    path::Path,
};

pub(crate) const CONFIG_BYTES: u64 = 1048576;

#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash)]
pub enum ConfigAction {
    Read,
    Save,
    Restore,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Config {
    pub path: String,
    pub(crate) backup: String,
    pub settings: Settings,
    pub notice: String,
    pub blocked: bool,
    pub changed: bool,
    pub failed: bool,
    pub(crate) source: Option<Vec<u8>>,
    pub(crate) good: serde_json::Value,
}

fn config_bytes(path: &str) -> io::Result<Option<Vec<u8>>> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000);
    }
    let file = match opts.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > CONFIG_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(CONFIG_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > CONFIG_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(bytes))
}

fn replace_config(path: &str, expected: Option<&[u8]>, bytes: &[u8]) -> io::Result<bool> {
    atomic_write(
        path,
        bytes,
        || Ok(config_bytes(path)?.as_deref() == expected),
        expected.is_none(),
    )
}

impl Config {
    fn refresh(
        &mut self,
        base: &Settings,
        local: &Settings,
        action: ConfigAction,
    ) -> io::Result<()> {
        use ConfigAction::*;
        for _ in 0..3 {
            let mut source = config_bytes(&self.path)?;
            if action == Read && source == self.source && source.is_some() && !self.failed {
                return Ok(());
            }
            if source.is_none()
                && action != Restore
                && (self.blocked || action == Read && self.source.is_some())
            {
                return Ok(());
            }
            let mut notice = String::new();
            let mut raw = Cow::Borrowed(&self.good);
            let mut current = Cow::Borrowed(&self.settings);
            if let Some(bytes) = &source
                && (source != self.source || self.blocked)
            {
                match serde_json::from_slice::<Value>(bytes) {
                    Ok(value) if value.is_object() => {
                        current = Cow::Owned(read_config(&value, &mut notice)?);
                        raw = Cow::Owned(value);
                    }
                    result if action != Restore => {
                        let line = result.err().map_or(1, |e| e.line());
                        self.notice = format!(
                            "config.json: {}",
                            t!("line {line} is invalid. Using last good settings.", line)
                        );
                        self.blocked = true;
                        self.source = source;
                        self.changed = true;
                        return Ok(());
                    }
                    _ => {}
                }
            }
            if action != Read || source.is_none() {
                let disk = document(current.as_ref())?;
                let merged = merge_config(
                    &document(base)?,
                    &document(local)?,
                    &disk,
                    &raw,
                    "",
                    &mut notice,
                );
                let mut bytes = serde_json::to_vec_pretty(&merged)?;
                bytes.push(b'\n');
                if bytes.len() as u64 > CONFIG_BYTES {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                current = Cow::Owned(read_config(&merged, &mut notice)?);
                if !replace_config(&self.path, source.as_deref(), &bytes)? {
                    continue;
                }
                source = Some(bytes);
                raw = Cow::Owned(merged);
            }
            if let Some(bytes) = &source {
                let saved = config_bytes(&self.backup).is_ok_and(|old| {
                    old == source
                        || replace_config(&self.backup, old.as_deref(), bytes).unwrap_or(false)
                });
                if !saved {
                    notice = format!("config.json: {}", t!("could not save the recovery copy."));
                }
            }
            self.changed =
                self.blocked || self.failed || notice != self.notice || current.as_ref() != local;
            if let Cow::Owned(value) = raw {
                self.good = value;
            }
            if let Cow::Owned(settings) = current {
                self.settings = settings;
            }
            self.source = source;
            self.notice = notice;
            self.blocked = false;
            return Ok(());
        }
        Err(io::Error::new(io::ErrorKind::WouldBlock, self.path.clone()))
    }

    pub fn sync(&mut self, base: &Settings, local: &Settings, action: ConfigAction) {
        self.changed = false;
        self.failed = self.refresh(base, local, action).is_err();
        if self.failed {
            let text = if action == ConfigAction::Read {
                t!("could not read settings.")
            } else {
                t!("could not save settings.")
            };
            self.notice = format!("config.json: {text}");
            self.changed = true;
        }
    }
}

pub fn config_path(data: &str) -> String {
    let mut path = Path::new(data).join("config.json");
    for _ in 0..8 {
        let Ok(target) = fs::read_link(&path) else {
            break;
        };
        if target.to_str().is_none() {
            break;
        }
        path = path.parent().unwrap_or(Path::new(data)).join(target);
    }
    path.to_string_lossy().into_owned()
}

/// Puts the language of the settings into use before the settings are loaded, or the one of the
/// system.
pub fn start_language(data: &str, system: &str) {
    let files = [config_path(data), format!("{data}/config.json.last-good")];
    let settings = files.iter().find_map(|path| {
        let bytes = config_bytes(path).ok()??;
        serde_json::from_slice::<Value>(&bytes).ok()
    });
    let settings = settings.unwrap_or_default();
    let id = settings["prefs"]["language"].as_str().unwrap_or_default();
    let id = if id.is_empty() { system } else { id };
    let _ = use_language(data, id);
}

pub fn load_config(data: &str, threads: &[Thread]) -> Config {
    let used = Settings {
        agents: ENSEMBLE
            .into_iter()
            .filter(|&agent| prompts_to(threads, Member { agent, account: 0 }) > 0)
            .collect(),
        ..Default::default()
    };
    let mut c = Config {
        path: config_path(data),
        backup: format!("{data}/config.json.last-good"),
        settings: used.clone(),
        ..Default::default()
    };
    c.sync(&used, &used, ConfigAction::Read);
    if (c.blocked || c.failed)
        && let Ok(Some(bytes)) = config_bytes(&c.backup)
        && let Ok(raw @ Value::Object(_)) = serde_json::from_slice(&bytes)
        && let Ok(settings) = read_config(&raw, &mut String::new())
    {
        c.settings = settings;
        c.good = raw;
    }
    c
}
