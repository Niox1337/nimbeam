use crate::*;
use std::{fs, io};

/// A missing thread id belongs to the new thread.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct SavedPrompt {
    pub thread: Option<u64>,
    pub prompt: Prompt,
    pub folder: String,
    pub mode: Option<Mode>,
    pub setup: Option<Setup>,
    pub own: bool,
    pub edit: Option<u64>,
    pub revision: Option<Revision>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Revision {
    pub ticket: u64,
    pub draft: Prompt,
    #[serde(default)]
    pub edit: Option<u64>,
}

pub fn load_drafts(dir: &str) -> io::Result<Vec<SavedPrompt>> {
    match fs::read(format!("{dir}/../drafts.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn save_drafts(dir: &str, drafts: &[SavedPrompt]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    write_whole(
        &format!("{dir}/../drafts.json"),
        &serde_json::to_string(drafts)?,
    )
}
