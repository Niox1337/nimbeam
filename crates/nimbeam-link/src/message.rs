use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub const VERSION: u32 = 2;
/// The port the computer listens on unless another program has it.
pub const PORT: u16 = 47823;

/// What a phone tells the computer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The first message of a connection.
    Hello {
        version: u32,
        name: String,
        kind: String,
    },
    /// Shows one thread, or none. `rows` is how much of its end the phone wants.
    Watch {
        thread: Option<u64>,
        rows: usize,
    },
    /// Shows a part of the computer beside the threads, or none.
    Show {
        sheet: Option<Sheet>,
    },
    /// Asks for something once. The answer has the same `id`.
    Query {
        id: String,
        query: Query,
    },
    /// A piece of a picture for a later prompt, in Base64 and in order. `file` names the picture.
    Upload {
        file: String,
        data: String,
        last: bool,
    },
    /// `id` is new for every action of the phone.
    Act {
        id: String,
        action: Action,
    },
    /// Asks what became of an action whose result never arrived.
    Check {
        id: String,
    },
    Ping,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    /// Answers the request `ask` as it was shown under the mark `seen`.
    Answer {
        ask: String,
        seen: String,
        reply: Reply,
    },
    /// Stops the run of a thread, and no later one.
    Stop {
        thread: u64,
        run: String,
    },
    /// Sends a prompt, after the run if there is one.
    Send {
        thread: u64,
        text: String,
        #[serde(default)]
        files: Vec<String>,
    },
    /// Starts a thread. The computer answers with its number.
    Start {
        text: String,
        #[serde(default)]
        files: Vec<String>,
        setup: Setup,
        /// Whether it works in a copy of the repository.
        copy: bool,
    },
    Project {
        folder: String,
        change: ProjectChange,
    },
    /// Offers a folder of the computer for new threads.
    Open {
        folder: String,
    },
    /// Offers one of the spare agents for new threads.
    Use {
        agent: String,
    },
    /// Changes what the next prompts of a thread run with.
    Choose {
        thread: u64,
        setup: Setup,
    },
    Queue {
        thread: u64,
        ticket: u64,
        change: Change,
    },
    Rename {
        thread: u64,
        title: String,
    },
    Pin {
        thread: u64,
        on: bool,
    },
    Archive {
        thread: u64,
    },
    /// Copies a thread. The computer answers with the number of the copy.
    Fork {
        thread: u64,
    },
    /// Commits files as they were shown under the mark `seen`.
    Commit {
        thread: u64,
        seen: String,
        paths: Vec<String>,
        message: String,
    },
    /// Takes back one place of a file, as it was shown under the mark `seen`.
    Discard {
        thread: u64,
        seen: String,
        path: String,
        place: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectChange {
    Description {
        before: String,
        text: String,
    },
    Add(String),
    Tick(RoadmapItem),
    Rename {
        row: RoadmapItem,
        text: String,
    },
    Remove(RoadmapItem),
    /// Offers a project outside the recent folders for a new task.
    Select,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoadmapItem {
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub folder: String,
    pub name: String,
    pub remote: bool,
    pub description: String,
    pub roadmap: Vec<RoadmapItem>,
    pub chats: Vec<Chat>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chat {
    pub thread: u64,
    pub title: String,
}

/// What happens to a prompt that waits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Text(String),
    Remove,
    /// Goes to the agent, into the current run if there is one.
    Now,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sheet {
    Projects,
    Usage,
    /// The changed files in the folder of a thread.
    Changes(u64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Query {
    /// Threads by their title and what was said in them.
    Threads(String),
    /// The command, the output and the changes of a step.
    Step { thread: u64, step: u64 },
    /// The lines of a changed file, as it was listed under the mark `seen`.
    File {
        thread: u64,
        seen: String,
        path: String,
    },
    /// The folders in a folder of the computer, or in that of its user when it has no name.
    Folders(String),
    /// The texts of the interface in the language of the computer.
    Texts,
}

/// What a thread runs with. Every name in it comes from an `Offer`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub folder: String,
    pub agent: String,
    /// An empty model or effort leaves the choice to the agent.
    pub model: String,
    pub effort: String,
    pub mode: Mode,
    pub orchestra: bool,
    pub workflow: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    ReadOnly,
    #[default]
    Ask,
    Auto,
    /// Only shown. A phone never turns it on.
    Bypass,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub enum Reply {
    Allow,
    Deny,
    /// One of the agent's own answers.
    Permit {
        at: usize,
    },
    /// The filled in form, one item for each of its questions.
    Send {
        items: Vec<Filled>,
    },
    Decline,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Filled {
    pub selected: Vec<usize>,
    pub own: String,
}

/// What the computer tells a phone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Update {
    Welcome {
        version: u32,
        computer: String,
        /// Every address under which the computer may be found from now on.
        addresses: Vec<String>,
        #[serde(default)]
        projects: bool,
    },
    Threads {
        now_ms: u64,
        rows: Vec<Row>,
    },
    /// What a new thread can be started with.
    Offer(Offer),
    /// The watched thread. Its first `keep` blocks stay, the others are replaced.
    Page {
        thread: u64,
        keep: usize,
        blocks: Vec<Block>,
        /// Whether there is more before the first block.
        more: bool,
        /// The prompts that wait for the end of the run.
        queue: Vec<Waiting>,
        ask: Option<Box<Card>>,
        setup: Setup,
        /// How much of its memory the agent has used, in percent.
        context: Option<u8>,
        /// What the user may want to say next.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        suggestion: String,
    },
    Projects {
        projects: Vec<ProjectInfo>,
    },
    Usage {
        meters: Vec<Meter>,
    },
    Changes(Changes),
    Found {
        id: String,
        found: Found,
    },
    /// The thread is no longer there.
    Missing {
        thread: u64,
    },
    Result {
        id: String,
        outcome: Outcome,
    },
    /// The computer no longer knows this phone.
    Removed,
    Pong,
}

/// What became of an action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    /// The thread that came of the action.
    Opened(u64),
    /// The request was answered or withdrawn, or the run is over.
    Gone,
    /// The request is no longer the one the phone showed.
    Changed,
    Refused(String),
    /// The action never arrived.
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Asks,
    Working,
    Failed,
    /// Something the user has not seen yet.
    Unread,
    #[default]
    Idle,
}

/// A thread in the list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: u64,
    pub title: String,
    pub project: String,
    pub agent: String,
    /// The name of the logo.
    pub logo: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub activity: String,
    /// What the agent does or asks.
    pub note: String,
    /// Names the current run, and is empty between two runs.
    pub run: String,
    /// When the run began, or when the thread last changed.
    pub at_ms: u64,
    pub pinned: bool,
    /// The request of the thread, to answer it from the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Box<Card>>,
}

/// A prompt that waits for the end of the run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub ticket: u64,
    pub text: String,
    /// The names of its files.
    pub files: Vec<String>,
    /// Whether it can go to the agent now.
    pub now: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub projects: Vec<Project>,
    /// The agents with their accounts, the usual one first.
    pub agents: Vec<Agent>,
    pub workflows: Vec<String>,
    /// The agents that are installed and not in use, without what they can do. A computer that
    /// does not list any cannot be asked for its folders either.
    #[serde(default)]
    pub spare: Option<Vec<Agent>>,
    /// Names the language of the computer and its texts. Nothing stands for English.
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub colors: Colors,
}

impl Offer {
    /// The agents that can work in a folder.
    pub fn agents_in(&self, folder: &str) -> impl Iterator<Item = &Agent> {
        let project = self.projects.iter().find(|p| p.folder == folder);
        let absent = project.map_or(&[][..], |p| &p.absent);
        self.agents.iter().filter(|a| !absent.contains(&a.id))
    }
    pub fn auto_edit(&self, setup: &Setup) -> bool {
        self.agents
            .iter()
            .any(|a| a.id == setup.agent && a.auto_edit)
    }
}

/// The colours of the computer by name, where they differ from those of Nimbeam.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    /// Whether they are always the dark ones. Nothing follows the device.
    pub always_dark: Option<bool>,
    pub light: HashMap<String, String>,
    pub dark: HashMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub folder: String,
    pub name: String,
    /// Whether a thread can work in a copy of it.
    pub copies: bool,
    /// What new threads in it start with.
    pub setup: Setup,
    /// Whether its account is set for good.
    #[serde(default)]
    pub pinned: bool,
    /// The ids of the agents that its computer does not have.
    #[serde(default)]
    pub absent: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    /// Names the agent and its account.
    pub id: String,
    pub name: String,
    pub logo: String,
    pub models: Vec<Model>,
    /// The efforts of a model that has none of its own.
    pub efforts: Vec<Named>,
    pub modes: Vec<Mode>,
    #[serde(default)]
    pub auto_edit: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<Named>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

/// The limits of an account, or what it has cost.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    pub agent: String,
    pub logo: String,
    pub limits: Vec<Limit>,
    /// The cost or the balance, or why there is nothing to show.
    pub note: String,
    pub reading: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub name: String,
    /// In percent.
    pub used: u8,
    /// When it starts again, in words.
    pub reset: String,
    /// What steady use would have taken by now, in percent.
    pub pace: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Changes {
    pub thread: u64,
    /// Whether the folder has been read.
    pub ready: bool,
    /// A mark of all the changes.
    pub seen: String,
    pub branch: String,
    pub files: Vec<File>,
    /// Why nothing can be committed or taken back now.
    pub blocked: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub added: u64,
    pub removed: u64,
}

/// The answer to a `Query`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    Threads(Vec<Hit>),
    Step(Vec<Block>),
    File(Vec<Place>),
    Folders(Folders),
    /// Each English text with its translation.
    Texts(BTreeMap<String, String>),
    /// Why there is no answer.
    Nothing(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Folders {
    /// The folder they are in, or nothing above the disks.
    pub path: String,
    /// The folder around it.
    pub up: Option<String>,
    /// Each with its whole path.
    pub list: Vec<Named>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub thread: u64,
    pub title: String,
    pub project: String,
    pub logo: String,
    /// The words around what was found.
    pub excerpt: String,
}

/// A place of a file with changes in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub id: String,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// Its number in the new file, or in the old one for a removed line.
    pub number: u64,
    /// One of ` `, `+` and `-`.
    pub sign: String,
    pub text: String,
    /// The text in its colours, or nothing when it has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Span>,
}

/// A request that waits for an answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub ask: String,
    /// A mark of all that the card shows.
    pub seen: String,
    pub agent: String,
    pub logo: String,
    pub title: String,
    pub detail: Vec<Block>,
    pub changed: bool,
    pub choices: Vec<Choice>,
    pub form: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub name: String,
    pub reply: Reply,
    /// Whether it is the answer that goes on.
    pub main: bool,
}

/// A question of a form.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub header: String,
    pub text: String,
    pub multiple: bool,
    /// Whether the user may write an answer of their own.
    pub custom: bool,
    /// Whether the answer may have several lines.
    #[serde(default)]
    pub lines: bool,
    /// The answer to begin with.
    #[serde(default)]
    pub own: String,
    /// `integer`, `number` or anything else for text.
    pub kind: String,
    #[serde(default)]
    pub optional: bool,
    pub options: Vec<Pick>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    pub label: String,
    pub description: String,
    pub preview: String,
}

/// A part of a conversation that is drawn from side to side.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub kind: Kind,
    pub cells: Vec<Vec<Span>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub quotes: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub inset: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Text,
    Prompt,
    Fault,
    /// A step of the agent.
    Step {
        running: bool,
        failed: bool,
        /// Names it in a `Query`, when there is more to see.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<u64>,
    },
    Heading(u8),
    /// An item of a list with its mark in the first cell.
    Item,
    Rule,
    Table {
        head: bool,
    },
    /// A line of code. `first` starts another piece of code.
    Code {
        first: bool,
    },
    /// A line of a changed file.
    Diff {
        added: bool,
        removed: bool,
    },
    /// The name of a picture, a video or a sound.
    Media,
    /// A part of a score with its state.
    Part(Status),
}

/// A piece of a line in one look.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    /// The name of its colour in a theme, or nothing for that of text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tone: String,
    /// Any of the letters `b`, `i`, `s` and `c` for bold, italic, struck and code.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub look: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
}

impl Span {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

impl Block {
    pub fn line(kind: Kind, text: impl Into<String>) -> Self {
        Self {
            kind,
            cells: vec![vec![Span::plain(text)]],
            ..Self::default()
        }
    }
}

#[test]
fn projects_are_optional_on_version_two() {
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Old {
        Welcome {
            version: u32,
            computer: String,
            addresses: Vec<String>,
        },
    }
    let old = r#"{"type":"welcome","version":2,"computer":"Desk","addresses":[]}"#;
    let mut hello = serde_json::from_str::<Update>(old).unwrap();
    let Update::Welcome { projects, .. } = &mut hello else {
        panic!()
    };
    assert!(!*projects);
    *projects = true;
    let Old::Welcome {
        version,
        computer,
        addresses,
    } = serde_json::from_value(serde_json::to_value(hello).unwrap()).unwrap();
    assert_eq!(
        (version, computer.as_str(), addresses.len()),
        (VERSION, "Desk", 0)
    );
    let show = r#"{"type":"show","sheet":"usage"}"#;
    assert_eq!(
        serde_json::from_str::<Request>(show).unwrap(),
        Request::Show {
            sheet: Some(Sheet::Usage)
        }
    );
}
