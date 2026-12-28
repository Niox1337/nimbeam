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
    /// The mode of the run, or nothing where the one of the thread counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    /// An empty model or effort leaves the choice to the settings.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
    /// The kind of work, by which Orchestra chooses the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Aspect>,
    /// The user has named the agent or the model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named: bool,
    pub prompt: String,
    pub cue: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<Back>,
    /// What the links before this part tell it, each with the part it comes from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<(usize, String)>,
    /// The most subagents the links before this part allow it at the same time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagents: Option<u64>,
    /// The part that goes on in the session of this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heir: Option<usize>,
    /// The part goes on in the session of the chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chat: bool,
    /// The session the part runs in, once it has one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
    /// The part that has sent the work back here, whose files this one goes on with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<usize>,
    /// The folder of the part holds what it starts from.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub placed: bool,
    /// The part has failed with another model, whose work may be in its folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retried: bool,
    #[serde(default)]
    pub status: PartStatus,
    #[serde(default)]
    pub activity: String,
    #[serde(default)]
    pub result: String,
}
