use crate::*;

#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum PartStatus {
    #[default]
    Waiting,
    Playing,
    Done,
    Failed,
    Stopped,
}

/// One task of a score. `cue` lists the parts that must finish before this one starts.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Part {
    pub title: String,
    pub agent: Agent,
    #[serde(default)]
    pub account: Option<u64>,
    pub prompt: String,
    pub cue: Vec<usize>,
    #[serde(default)]
    pub status: PartStatus,
    #[serde(default)]
    pub activity: String,
    #[serde(default)]
    pub result: String,
}
