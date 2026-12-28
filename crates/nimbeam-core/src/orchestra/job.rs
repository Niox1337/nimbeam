use crate::*;
use std::collections::HashMap;

/// One running agent, the thread it plays for, and its part when it plays from a score.
#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash, Default)]
pub struct Seat {
    pub thread: u64,
    pub part: Option<usize>,
    pub agent: Agent,
    pub account: u64,
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash)]
pub enum Outcome {
    Done,
    Failed,
    Stopped,
}

/// An ask and the agent that waits for its answer.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Question {
    pub seat: Seat,
    pub ask: Ask,
    pub confirming: bool,
    pub changed_ns: Option<u64>,
}

/// Something a user who looks elsewhere wants to know about a thread.
#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize)]
pub enum News {
    Asks,
    Ready,
    Finished,
    Failed,
    Unread,
}

/// An answer the engine has yet to deliver. `line` is what the agent reads.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Delivery {
    pub seat: Seat,
    pub line: String,
}

/// A turn waiting for the engine to start it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub seat: Seat,
    pub prompt: String,
    pub session: String,
    pub folder: String,
    pub mode: Mode,
    pub checkpoint_due: u64,
    pub checked: bool,
    /// The model and effort to run with. An empty one leaves the choice to the agent.
    pub model: String,
    pub effort: String,
    pub(crate) attachment: Option<Prompt>,
    pub(crate) image: bool,
    pub(crate) steering: bool,
    pub(crate) steer_id: String,
    pub(crate) acp_request: u64,
    pub preparing: Option<ImagePrompt>,
    pub acp: AcpOptions,
    pub(crate) commands: TurnCommands,
    pub compact: bool,
    pub from_cue: bool,
    /// The request with the full catch-up for a session that cannot resume.
    pub fresh_prompt: String,
    /// The agent replays the stored conversation.
    pub loading: bool,
    /// What is sent once the agent has accepted the sign-in.
    pub after_sign_in: Option<Event>,
    /// Tool calls assembled from ACP updates, by toolCallId.
    pub calls: HashMap<String, serde_json::Value>,
    /// The latest Pi assistant failure, cleared by a successful retry.
    pub pi_error: String,
    /// Whether Pi uses a signed-in plan, whose cost is only an estimate.
    pub(crate) pi_plan: bool,
    /// Pi's estimate of the context after its latest compaction.
    pub(crate) pi_tokens: Option<u64>,
    /// The file edits the agent has announced so far.
    pub edits_seen: Vec<Edit>,
    pub(crate) children: HashMap<String, String>,
    /// Text the agent has streamed since its last message.
    pub said: String,
    pub(crate) services: Option<ServiceLink>,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            seat: Default::default(),
            prompt: Default::default(),
            session: Default::default(),
            folder: Default::default(),
            mode: Default::default(),
            checkpoint_due: Default::default(),
            checked: Default::default(),
            model: Default::default(),
            effort: Default::default(),
            attachment: Default::default(),
            image: Default::default(),
            steering: Default::default(),
            steer_id: Default::default(),
            acp_request: 1,
            preparing: Default::default(),
            acp: Default::default(),
            commands: Default::default(),
            compact: Default::default(),
            from_cue: Default::default(),
            fresh_prompt: Default::default(),
            loading: Default::default(),
            after_sign_in: Default::default(),
            calls: Default::default(),
            pi_error: Default::default(),
            pi_plan: Default::default(),
            pi_tokens: Default::default(),
            edits_seen: Default::default(),
            children: Default::default(),
            said: Default::default(),
            services: Default::default(),
        }
    }
}

/// A file edit an agent announced under `id`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Edit {
    pub id: String,
    pub(crate) thread: String,
    pub(crate) turn: String,
    pub detail: String,
}

impl Seat {
    pub fn member(self) -> Member {
        Member {
            agent: self.agent,
            account: self.account,
        }
    }
}
