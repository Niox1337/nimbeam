use crate::*;
use std::{fs, io};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Commands {
    pub lists: Vec<CommandList>,
    pub(crate) dirty: bool,
    pub(crate) unreadable: bool,
}

impl CommandList {
    pub fn matches(&self, agent: Agent, folder: &str) -> bool {
        !self.folder.is_empty() && self.agent == agent && self.folder == folder
    }
}

pub fn load_commands(dir: &str) -> Commands {
    match fs::read(format!("{dir}/../commands.json"))
        .and_then(|bytes| Ok(serde_json::from_slice(&bytes)?))
    {
        Ok(lists) => Commands {
            lists,
            ..Default::default()
        },
        Err(e) => Commands {
            unreadable: e.kind() != io::ErrorKind::NotFound,
            ..Default::default()
        },
    }
}

impl Commands {
    pub fn keep(&mut self, dir: &str, updates: Vec<CommandList>) -> bool {
        for list in updates {
            if self.lists.contains(&list) {
                continue;
            }
            self.lists
                .retain(|old| old.agent != list.agent || old.folder != list.folder);
            self.lists.push(list);
            self.dirty = true;
        }
        if !self.dirty {
            return true;
        }
        if self.unreadable || fs::create_dir_all(dir).is_err() {
            return false;
        }
        self.dirty = serde_json::to_string(&self.lists).map_or(true, |text| {
            write_whole(&format!("{dir}/../commands.json"), &text).is_err()
        });
        !self.dirty
    }
}
