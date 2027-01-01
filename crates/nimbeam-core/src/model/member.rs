use crate::*;

/// An agent under one of the user's accounts. Account 0 is the one its program uses on its own.
#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash, Default)]
pub struct Member {
    pub agent: Agent,
    pub account: u64,
}

/// A further account of an agent. Its sign-in, settings and sessions stay in a folder of its own.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Account {
    pub id: u64,
    pub agent: Agent,
    pub name: String,
}

impl Member {
    pub fn key(self) -> u64 {
        self.agent.place(self.account).wrapping_mul(256) + self.agent.index() as u64
    }
}

impl Settings {
    pub fn label(&self, m: Member) -> &str {
        if m == GO_USAGE {
            return "OpenCode Go";
        }
        self.accounts
            .iter()
            .find(|a| a.id == m.account)
            .map_or(m.agent.label(), |a| a.name.as_str())
    }

    /// Every agent there is, in the order the interface shows them.
    pub fn ensemble(&self) -> Vec<Agent> {
        let added = self.custom_agents.iter().map(CustomAgent::agent);
        ENSEMBLE.into_iter().chain(added).collect()
    }

    pub fn remove_custom(&mut self, id: u64) {
        let agent = Agent::Custom(id);
        self.custom_agents.retain(|a| a.id != id);
        self.agents.retain(|&a| a != agent);
        self.choices.retain(|c| c.agent != agent);
        self.favourites.retain(|c| c.agent != agent)
    }

    pub fn members(&self, agent: Agent) -> Vec<Member> {
        std::iter::once(Member { agent, account: 0 })
            .chain(
                self.accounts
                    .iter()
                    .filter(|a| a.agent == agent)
                    .map(|a| Member {
                        agent,
                        account: a.id,
                    }),
            )
            .collect()
    }

    pub fn several(&self, agent: Agent) -> bool {
        self.accounts.iter().any(|a| a.agent == agent)
    }

    pub fn uses(&self, agent: Agent) -> bool {
        self.agents.contains(&agent)
    }

    pub fn turn(&mut self, agent: Agent, on: bool) {
        self.agents.retain(|a| *a != agent);
        if on {
            self.agents.push(agent);
        }
    }

    /// A number that no account and no added agent has.
    pub fn new_id(&self, now_ms: u64) -> u64 {
        let added = self.custom_agents.iter().map(|a| a.id);
        let used: Vec<_> = self.accounts.iter().map(|a| a.id).chain(added).collect();
        let id = used
            .iter()
            .fold(now_ms, |id, old| id.max(old.saturating_add(1)));
        if id < u64::MAX / 256 && id != 0 {
            return id;
        }
        (1..).find(|id| !used.contains(id)).unwrap_or(1)
    }

    pub fn add_account(&mut self, agent: Agent, now_ms: u64) -> u64 {
        let id = self.new_id(now_ms);
        let mut number = 2;
        let name = loop {
            let name = format!("{} {number}", agent.label());
            if !self.accounts.iter().any(|a| a.name == name) {
                break name;
            }
            number += 1;
        };
        self.accounts.push(Account { id, agent, name });
        id
    }
}
