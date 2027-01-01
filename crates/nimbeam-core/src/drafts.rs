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
    /// The user has not chosen the mode, so it follows the settings.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub usual_mode: bool,
    pub setup: Option<Setup>,
    pub own: bool,
    pub revision: Option<Revision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editing_cue: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<Comment>,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "read_edits")]
    pub edits: Vec<SavedEdit>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub commits: std::collections::BTreeMap<String, CommitDraft>,
}

impl SavedPrompt {
    pub fn is_empty(&self) -> bool {
        self.prompt.text.is_empty()
            && self.prompt.files.is_empty()
            && self.revision.is_none()
            && self.comments.is_empty()
            && self.edits.is_empty()
            && self.commits.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedEdit {
    pub repo: String,
    pub path: String,
    pub id: String,
    pub edit: HunkEdit,
    pub field: String,
}

fn read_edits<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<SavedEdit>, D::Error> {
    let serde_json::Value::Array(items) = serde::Deserialize::deserialize(d)? else {
        return Ok(Vec::new());
    };
    Ok(items
        .into_iter()
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CommitDraft {
    pub message: String,
    pub excluded: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReviewLine {
    pub thread: u64,
    pub path: String,
    pub number: u64,
    pub removed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub context: bool,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Comment {
    pub line: ReviewLine,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Revision {
    pub ticket: u64,
    pub draft: Prompt,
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
