use crate::*;

/// A tool call that waits for the user. `input` and `rules` are the agent's own JSON.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Ask {
    pub id: String,
    pub tool: String,
    /// Everything the user has to see before answering.
    pub detail: String,
    pub input: String,
    /// Rules that allow the same call from now on, or empty when the agent offers none.
    pub rules: String,
    /// What `rules` would allow, for the user to read.
    pub scope: String,
    pub confirmation: String,
    pub form: bool,
    /// Nimbeam asks this itself, so the agent gets no reply.
    pub service: bool,
    pub questions: Vec<Enquiry>,
    pub child: String,
    pub patch: Option<Edit>,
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
    CurrentMode(ReportedMode),
    PlanReady,
    Models(Models),
    Commands(CommandList),
    Plan(Vec<PlanStep>),
    Waiting(WaitChange),
    Delta(String),
    Message(String),
    Step(String),
    Tool(Tool),
    Fault(String),
    Ask(Ask),
    Patch(Edit),
    /// A line the agent needs back before it goes on.
    Send(String),
    /// The agent no longer waits for the ask with this id.
    Withdrawn(String),
    Finished,
    Ignored,
}
