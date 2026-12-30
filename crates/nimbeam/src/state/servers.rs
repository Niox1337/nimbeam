use crate::*;
use nimbeam_core::{Server, is_address, is_variable, split_command};
use nimbeam_locale::t;

pub enum ServerMsg {
    Add,
    Edit(usize),
    Name(String),
    Target(String),
    Names(String),
    Save,
    Switch(usize),
    Remove(Server),
}

#[derive(Default)]
pub struct ServerState {
    pub edit: Option<ServerEdit>,
}

/// The server in the popup. The old name is empty for a new one.
#[derive(Default)]
pub struct ServerEdit {
    old: String,
    pub name: String,
    /// A command line or an address.
    pub target: String,
    /// The variables of a command, or the one with the token of an address.
    pub names: String,
}

impl ServerEdit {
    pub fn title(&self) -> &'static str {
        if self.old.is_empty() {
            t!("Add MCP server")
        } else {
            t!("Edit MCP server")
        }
    }

    pub fn remote(&self) -> bool {
        let target = self.target.trim_start();
        target.starts_with("https://") || target.starts_with("http://")
    }

    pub fn variables(&self) -> Vec<&str> {
        let split = |c: char| c == ',' || c.is_whitespace();
        let names = self.names.split(split);
        names.filter(|name| !name.is_empty()).collect()
    }

    fn server(&self) -> Server {
        let target = self.target.trim().to_owned();
        let mut server = Server {
            name: self.name.trim().into(),
            ..Server::default()
        };
        let mut names = self.variables().into_iter().map(String::from);
        if self.remote() {
            server.url = target;
            server.token = names.next().unwrap_or_default()
        } else {
            server.command = target;
            server.env = names.collect()
        }
        server
    }

    pub fn name_problem(&self, s: &State) -> &'static str {
        let server = self.server();
        let taken = |other: &Server| {
            other.name != self.old && other.name.eq_ignore_ascii_case(&server.name)
        };
        if server.name.eq_ignore_ascii_case("nimbeam") || s.settings.servers.iter().any(taken) {
            t!("This name is taken")
        } else if !server.named_well() {
            t!("Use letters, digits, - and _")
        } else {
            ""
        }
    }

    pub fn target_problem(&self) -> &'static str {
        if self.remote() {
            if is_address(self.target.trim()) {
                ""
            } else {
                t!("This address is not valid")
            }
        } else if split_command(&self.target).is_none() {
            t!("This command is not valid")
        } else {
            ""
        }
    }

    pub fn names_problem(&self) -> &'static str {
        let names = self.variables();
        if self.remote() && names.len() > 1 {
            t!("Use one variable")
        } else if !names.into_iter().all(is_variable) {
            t!("Use names only, without values")
        } else {
            ""
        }
    }
}

pub fn update_servers(s: &mut State, msg: ServerMsg) {
    let list = &mut s.settings.servers;
    match msg {
        ServerMsg::Add => {
            s.servers.edit = Some(ServerEdit::default());
            return s.focus(Focus::Menu("server name"));
        }
        ServerMsg::Edit(i) => {
            let Some(server) = list.get(i) else { return };
            let remote = !server.url.is_empty();
            let (target, names) = if remote {
                (&server.url, server.token.clone())
            } else {
                (&server.command, server.env.join(" "))
            };
            s.servers.edit = Some(ServerEdit {
                old: server.name.clone(),
                name: server.name.clone(),
                target: target.clone(),
                names,
            });
            return s.focus(Focus::Menu("server name"));
        }
        ServerMsg::Name(text) => {
            if let Some(edit) = &mut s.servers.edit {
                edit.name = text
            }
            return;
        }
        ServerMsg::Target(text) => {
            if let Some(edit) = &mut s.servers.edit {
                edit.target = text
            }
            return;
        }
        ServerMsg::Names(text) => {
            if let Some(edit) = &mut s.servers.edit {
                edit.names = text
            }
            return;
        }
        ServerMsg::Save => {
            let Some(edit) = s.servers.edit.take() else {
                return;
            };
            let problems = [
                (edit.name_problem(s), "server name"),
                (edit.target_problem(), "server target"),
                (edit.names_problem(), "server names"),
            ];
            if let Some((_, field)) = problems.into_iter().find(|(text, _)| !text.is_empty()) {
                s.servers.edit = Some(edit);
                return s.focus(Focus::Menu(field));
            }
            let mut server = edit.server();
            let list = &mut s.settings.servers;
            match list.iter_mut().find(|old| old.name == edit.old) {
                Some(old) if !edit.old.is_empty() => {
                    server.off = old.off;
                    *old = server
                }
                _ => list.push(server),
            }
        }
        ServerMsg::Switch(i) => {
            let Some(server) = list.get_mut(i) else {
                return;
            };
            server.off = !server.off
        }
        ServerMsg::Remove(server) => {
            let Some(i) = list.iter().position(|other| *other == server) else {
                return;
            };
            list.remove(i);
        }
    }
    s.save_settings = true
}
