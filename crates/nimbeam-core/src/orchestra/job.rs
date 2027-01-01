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
    /// Never the same for two requests while the application runs.
    pub serial: u64,
}

impl Question {
    /// Whether the user may close the question without an answer.
    pub fn cancels(&self) -> bool {
        let ask = &self.ask;
        self.seat.agent == Agent::Pi && !ask.service && !ask.form && !ask.questions.is_empty()
    }
}

/// Something a user who looks elsewhere wants to know about a thread.
#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize)]
pub enum News {
    Asks,
    Ready,
    Finished,
    Failed,
    Unread,
    /// The agent keeps getting the same result.
    Repeats,
    /// The work has stopped at the time limit.
    Limit,
}

/// An answer the engine has yet to deliver. `line` is what the agent reads.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Delivery {
    pub seat: Seat,
    pub line: String,
}

/// Whether the saved thread tells that this job runs. An agent only starts when it does.
#[derive(Clone, Debug, PartialEq, Eq, Copy, Default)]
pub(crate) enum Mark {
    #[default]
    None,
    Waiting,
    Saved,
    Failed,
}

/// A turn waiting for the engine to start it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub seat: Seat,
    pub prompt: String,
    pub session: String,
    /// The session belongs to another thread and is only read to start a new one.
    pub fork: bool,
    /// The agent no longer has the session.
    pub(crate) lost: bool,
    /// The agent has received the prompt.
    pub(crate) handed: bool,
    pub folder: String,
    pub mode: Mode,
    pub checkpoint_due: u64,
    pub checked: bool,
    pub(crate) mark: Mark,
    /// The model and effort to run with. An empty one leaves the choice to the agent.
    pub model: String,
    pub effort: String,
    /// The model Claude named at the start of the run, or the turn Codex works on.
    pub(crate) running: String,
    /// The most subagents the agent may use at the same time, or nothing where the agent decides.
    pub subagents: Option<u64>,
    pub(crate) attachment: Option<Prompt>,
    pub(crate) image: bool,
    pub(crate) steering: bool,
    pub(crate) steer_id: String,
    pub(crate) acp_request: u64,
    /// What the ACP agent has told about itself.
    pub(crate) hello: serde_json::Value,
    pub preparing: Option<ImagePrompt>,
    pub acp: AcpOptions,
    pub(crate) commands: TurnCommands,
    pub compact: bool,
    /// The run only writes a title and leaves no session where the agent allows that.
    pub(crate) titling: bool,
    /// The run sends no prompt and only reads which models the agent offers.
    pub(crate) listing: bool,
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
    /// What Pi extensions have said before the agent began, each with its kind.
    pub(crate) pi_notes: Vec<(String, String)>,
    pub(crate) pi_begun: bool,
    /// How many of them it has shown.
    pub(crate) pi_noted: usize,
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
    /// What the settings tell every agent in this folder.
    pub(crate) instructions: String,
    /// Whether the session already has these instructions.
    pub(crate) told: bool,
    /// The MCP servers of the user this run may use.
    pub(crate) servers: Vec<Server>,
    /// The servers left out of the second attempt to open an ACP session.
    pub(crate) refused: Vec<Server>,
    /// The variables these servers name, with their values.
    pub(crate) values: Vec<(String, String)>,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            seat: Default::default(),
            prompt: Default::default(),
            session: Default::default(),
            fork: Default::default(),
            lost: Default::default(),
            handed: Default::default(),
            folder: Default::default(),
            mode: Default::default(),
            checkpoint_due: Default::default(),
            checked: Default::default(),
            mark: Default::default(),
            model: Default::default(),
            effort: Default::default(),
            running: Default::default(),
            subagents: Default::default(),
            attachment: Default::default(),
            image: Default::default(),
            steering: Default::default(),
            steer_id: Default::default(),
            acp_request: 1,
            hello: Default::default(),
            preparing: Default::default(),
            acp: Default::default(),
            commands: Default::default(),
            compact: Default::default(),
            from_cue: Default::default(),
            titling: Default::default(),
            listing: Default::default(),
            fresh_prompt: Default::default(),
            loading: Default::default(),
            after_sign_in: Default::default(),
            calls: Default::default(),
            pi_error: Default::default(),
            pi_notes: Default::default(),
            pi_begun: Default::default(),
            pi_noted: Default::default(),
            pi_plan: Default::default(),
            pi_tokens: Default::default(),
            edits_seen: Default::default(),
            children: Default::default(),
            said: Default::default(),
            services: Default::default(),
            instructions: Default::default(),
            told: Default::default(),
            servers: Default::default(),
            refused: Default::default(),
            values: Default::default(),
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
