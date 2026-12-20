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
        self.account.wrapping_mul(256) + self.agent.index() as u64
    }
}

impl Settings {
    pub fn label(&self, m: Member) -> &str {
        self.accounts
            .iter()
            .find(|a| a.id == m.account)
            .map_or(m.agent.label(), |a| a.name.as_str())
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

    pub fn add_account(&mut self, agent: Agent, now_ms: u64) -> u64 {
        let mut id = self
            .accounts
            .iter()
            .fold(now_ms, |id, a| id.max(a.id.saturating_add(1)));
        if id >= u64::MAX / 256 || id == 0 {
            id = 1;
            while self.accounts.iter().any(|a| a.id == id) {
                id += 1;
            }
        }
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
