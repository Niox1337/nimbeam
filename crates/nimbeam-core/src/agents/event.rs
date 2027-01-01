use crate::*;

/// A tool call that waits for the user. `input` and `rules` are the agent's own JSON.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Ask {
    pub id: String,
    pub tool: String,
    /// Everything the user has to see before answering.
    pub detail: String,
    /// Where the command in `detail` ends when notes follow it, or 0.
    pub command_end: usize,
    /// The lines of `detail` that start with a sign are lines of changed files.
    pub changes: bool,
    pub input: String,
    /// Rules that allow the same call from now on, or empty when the agent offers none.
    pub rules: String,
    /// The agent offers no rules, so Nimbeam itself allows the tool for the rest of the thread.
    pub by_tool: bool,
    /// What the call wants to do, where the Auto mode of Nimbeam may answer it.
    pub wish: Option<Wish>,
    /// What `rules` would allow, for the user to read.
    pub scope: String,
    pub confirmation: String,
    /// The agent's own answers, when they go beyond allow once, always allow and reject once.
    pub permits: Vec<Permit>,
    pub form: bool,
    /// Nimbeam asks this itself, so the agent gets no reply.
    pub service: bool,
    /// Allowing it also counts for what comes later.
    pub lasting: bool,
    /// After how many milliseconds the agent goes on without an answer, or 0.
    pub timeout: u64,
    pub questions: Vec<Enquiry>,
    pub child: String,
    pub patch: Option<Edit>,
}

/// An answer to a permission request in the words of the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permit {
    pub name: String,
    pub kind: String,
    pub(crate) id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash)]
pub enum Answer {
    Allow,
    Always,
    Deny,
}

/// What an agent reported on one line of its output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Steering(Steering),
    Meter(Reading),
    Session(String),
    /// The session has received these instructions.
    Told(String),
    CurrentMode(ReportedMode),
    PlanReady,
    Models(Models),
    Commands(CommandList),
    Plan(Vec<PlanStep>),
    Waiting(WaitChange),
    Delta(String),
    Message(String),
    Step(String),
    /// MCP servers of the agent and whether each is connected.
    Servers(Vec<(String, bool)>),
    /// Another model answers than the one the run started with.
    Rerouted {
        from: String,
        to: String,
    },
    Tool(Tool),
    Fault(String),
    Ask(Ask),
    Patch(Edit),
    /// A line the agent needs back before it goes on.
    Send(String),
    /// The agent no longer waits for the ask with this id.
    Withdrawn(String),
    /// A line or widget of an extension by its key, or its end without a text.
    Board {
        key: String,
        text: Option<String>,
    },
    /// A prompt that an extension puts into the prompt box.
    Draft(String),
    Finished,
    Ignored,
}
