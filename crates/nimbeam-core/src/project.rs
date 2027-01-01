use crate::{Agent, Member, Mode, Settings};
use serde::{Deserialize, Serialize};

/// What the user has set up for one folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Project {
    pub folder: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// An empty name shows the name of the folder.
    pub name: String,
    pub description: String,
    pub roadmap: Vec<RoadmapRow>,
    pub start: Vec<String>,
    pub icon: String,
    pub instructions: String,
    pub commands: Vec<ProjectCommand>,
    /// Runs in a new copy of the repository before the first prompt is sent.
    pub setup: String,
    /// What new threads start with. Nothing leaves the usual choice.
    pub agent: Option<Agent>,
    /// The only account of that agent for this folder. Nothing leaves the usual choice.
    pub account: Option<u64>,
    pub mode: Option<Mode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RoadmapRow {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

/// A command line the user runs from the window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ProjectCommand {
    pub name: String,
    pub command: String,
}

/// How the last run of a command has ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CommandResult {
    pub command: String,
    pub code: i32,
    pub at_ms: u64,
    /// The state of the folder that the result holds for. It is empty when it is not known.
    pub files: String,
}

/// A prompt the user has saved under a name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Template {
    pub name: String,
    pub text: String,
}

/// An MCP server for every agent that supports them. It has either a command or an address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Server {
    pub name: String,
    pub command: String,
    pub url: String,
    /// The names of environment variables the command receives. Values are never stored.
    pub env: Vec<String>,
    /// The environment variable with the bearer token for the address.
    pub token: String,
    pub off: bool,
}

impl Project {
    /// The agent with the only account that works in this folder.
    pub fn member(&self) -> Option<Member> {
        let (agent, account) = (self.agent?, self.account?);
        Some(Member { agent, account })
    }

    /// Whether nothing but the folder is set.
    pub fn is_empty(&self) -> bool {
        *self
            == Self {
                folder: self.folder.clone(),
                ..Self::default()
            }
    }
}

impl Settings {
    pub fn visible_projects(&self) -> impl Iterator<Item = &Project> {
        self.projects.iter().filter(|p| !p.hidden)
    }

    pub fn project_hidden(&self, folder: &str) -> bool {
        self.projects.iter().any(|p| p.folder == folder && p.hidden)
    }

    pub fn project(&self, folder: &str) -> Option<&Project> {
        self.visible_projects().find(|p| p.folder == folder)
    }

    pub fn mode_for(&self, folder: &str) -> Mode {
        self.project(folder)
            .and_then(|p| p.mode)
            .unwrap_or(self.prefs.mode)
            .allowed(self.prefs.allow_bypass)
    }

    /// Whether the folder has only this account for its agent.
    pub fn pinned(&self, folder: &str, m: Member) -> bool {
        self.project(folder).and_then(Project::member) == Some(m)
    }

    /// Replaces the project of the same folder. An empty one is removed.
    pub fn set_project(&mut self, project: Project) {
        let at = self
            .projects
            .iter()
            .position(|p| p.folder == project.folder);
        match (at, project.is_empty()) {
            (Some(i), true) => drop(self.projects.remove(i)),
            (Some(i), false) => self.projects[i] = project,
            (None, true) => {}
            (None, false) => self.projects.push(project),
        }
    }

    /// What every agent is told in a folder, the general part first.
    pub fn instructions_for(&self, folder: &str) -> String {
        let own = self.project(folder).map_or("", |p| p.instructions.trim());
        [self.instructions.trim(), own]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
