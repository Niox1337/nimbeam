use crate::*;
use nimbeam_locale::t;
use std::{
    collections::BTreeMap,
    sync::{PoisonError, RwLock},
};

/// A program the user has added. It speaks the Agent Client Protocol.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct CustomAgent {
    /// Saved threads name the agent by this number. It differs from those of all accounts.
    pub id: u64,
    pub name: String,
    /// The command line that starts the program.
    pub command: String,
    /// A picture, relative to the data folder. Without one a general mark is shown.
    pub icon: String,
}

struct Entry {
    agent: CustomAgent,
    label: &'static str,
    program: &'static str,
    arguments: Vec<String>,
}

/// The added programs by number. A removed one keeps its name until the end of the process.
static KNOWN: RwLock<BTreeMap<u64, Entry>> = RwLock::new(BTreeMap::new());

impl CustomAgent {
    pub fn agent(&self) -> Agent {
        Agent::Custom(self.id)
    }

    /// Whether the name can stand for this agent alone among the others.
    pub fn name_problem(&self, all: &[Self]) -> &'static str {
        let same = |name: &str| name.to_lowercase() == self.name.to_lowercase();
        if self.name.trim() != self.name
            || !(1..=40).contains(&self.name.chars().count())
            || self
                .name
                .contains(|c: char| c.is_control() || "\"\\,".contains(c))
        {
            t!("Use up to 40 letters, digits or spaces")
        } else if ENSEMBLE
            .iter()
            .any(|a| same(a.label()) || same(a.program()))
            || all.iter().any(|a| a.id != self.id && same(&a.name))
        {
            t!("This name is taken")
        } else {
            ""
        }
    }

    /// The program with its arguments. A leading `~/` means the home folder.
    fn words(&self) -> Option<Vec<String>> {
        let mut words = split_command(&self.command)?;
        for word in &mut words {
            if let Some(rest) = word.strip_prefix("~/")
                && let Some(home) = crate::runtime::locate::home_dir()
            {
                *word = format!("{home}/{rest}")
            }
        }
        Some(words)
    }
}

/// Whether every agent has a number, a name and a command of its own.
pub(crate) fn sound(agents: &[CustomAgent], accounts: &[Account]) -> bool {
    agents.iter().enumerate().all(|(i, agent)| {
        (1..u64::MAX / 256).contains(&agent.id)
            && !agents[..i].iter().any(|other| other.id == agent.id)
            && !accounts.iter().any(|account| account.id == agent.id)
            && agent.name_problem(agents).is_empty()
            && split_command(&agent.command).is_some()
    })
}

/// Makes the programs known to `Agent::profile`.
pub fn know_custom_agents(agents: &[CustomAgent]) {
    let mut known = KNOWN.write().unwrap_or_else(PoisonError::into_inner);
    for agent in agents {
        if known.get(&agent.id).is_some_and(|e| e.agent == *agent) {
            continue;
        }
        let Some(mut words) = agent.words() else {
            continue;
        };
        let entry = Entry {
            agent: agent.clone(),
            label: agent.name.clone().leak(),
            program: words.remove(0).leak(),
            arguments: words,
        };
        known.insert(agent.id, entry);
    }
}

fn look_up<T>(agent: Agent, read: impl FnOnce(&Entry) -> T) -> Option<T> {
    let Agent::Custom(id) = agent else {
        return None;
    };
    let known = KNOWN.read().unwrap_or_else(PoisonError::into_inner);
    known.get(&id).map(read)
}

pub(crate) fn custom_agent(agent: Agent) -> Option<CustomAgent> {
    look_up(agent, |e| e.agent.clone())
}

pub(crate) fn custom_arguments(agent: Agent) -> Vec<String> {
    look_up(agent, |e| e.arguments.clone()).unwrap_or_default()
}

pub(crate) fn custom_named(matches: impl Fn(&str) -> bool) -> Option<Agent> {
    let known = KNOWN.read().unwrap_or_else(PoisonError::into_inner);
    let entry = known.values().find(|e| matches(e.label))?;
    Some(entry.agent.agent())
}

pub(crate) fn custom_profile(agent: Agent) -> Profile {
    let (label, program) =
        look_up(agent, |e| (e.label, e.program)).unwrap_or((t!("Removed agent"), ""));
    Profile {
        label,
        program,
        install: "",
        installer: ["", ""],
        apps: &[],
        edit_modes: &[],
        read_modes: &[],
        sign_in: &[],
        sign_in_word: "",
        signed_in: &[],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: |job| custom_arguments(job.seat.agent),
        opening: acp_opening,
        reply: acp_reply,
        decode: decode_acp,
    }
}

/// The name of an added agent in a file, which is `custom` and its number.
pub(crate) mod custom_name {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub(crate) fn number(name: &str) -> Option<u64> {
        let (head, id) = name.split_at_checked("custom".len())?;
        let digits = id.bytes().all(|c| c.is_ascii_digit());
        (head.eq_ignore_ascii_case("custom") && digits).then(|| id.parse().ok())?
    }

    pub fn serialize<S: Serializer>(id: &u64, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&format!("custom{id}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<u64, D::Error> {
        let name = String::deserialize(from)?;
        number(&name).ok_or_else(|| D::Error::custom("unknown agent"))
    }
}
