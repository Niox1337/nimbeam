//! Tabs that agents have started. They stay after their program has ended.

use std::path::PathBuf;

use winc_pty::protocol::{Line, ToHelper};

use super::tab::TabEnd;
use super::{PendingSpawn, Request, Terminals};

const OUTPUT_LINES: usize = 200;
const OUTPUT_BYTES: usize = 16 << 10;

/// The program a tab was opened for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub id: u32,
    pub command: String,
}

/// A service as the rest of the window sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRow {
    pub thread: u64,
    pub id: u32,
    pub command: String,
    pub end: Option<TabEnd>,
}

/// The program and arguments that run a command line in the shell of the user.
pub(super) fn service_shell(command: &str) -> (Option<Vec<u8>>, Vec<Vec<u8>>) {
    #[cfg(windows)]
    return (
        Some(b"cmd.exe".to_vec()),
        vec![
            b"/d".to_vec(),
            b"/s".to_vec(),
            b"/c".to_vec(),
            winc_pty::protocol::RAW_CMD_TAIL.to_vec(),
            format!("\"{command}\"").into_bytes(),
        ],
    );
    #[cfg(not(windows))]
    (
        None,
        vec![b"-i".to_vec(), b"-c".to_vec(), command.as_bytes().to_vec()],
    )
}

impl Terminals {
    /// Runs a command in a new tab without showing it, in place of an ended run of the same command.
    pub fn start_service(&mut self, conversation: u64, folder: PathBuf, service: Service) {
        let ended = self
            .services()
            .into_iter()
            .find(|s| s.thread == conversation && s.end.is_some() && s.command == service.command);
        self.want.push(PendingSpawn {
            conversation,
            folder,
            insert_at: None,
            service: Some(service),
        });
        self.ensure_helper();
        self.flush_spawns();
        if let Some(old) = ended {
            self.stop_service(old.id);
        }
        self.bump();
    }

    pub fn services(&self) -> Vec<ServiceRow> {
        let row = |thread: u64, service: &Service, end| ServiceRow {
            thread,
            id: service.id,
            command: service.command.clone(),
            end,
        };
        let crashed = self.crashed.then_some(TabEnd::Disconnected);
        let mut rows: Vec<_> = self
            .groups
            .iter()
            .flat_map(|(&thread, group)| group.tabs.iter().map(move |tab| (thread, tab)))
            .filter_map(|(thread, tab)| {
                Some(row(thread, tab.service.as_ref()?, tab.ended.or(crashed)))
            })
            .collect();
        rows.extend(
            self.want
                .iter()
                .filter_map(|w| Some(row(w.conversation, w.service.as_ref()?, None))),
        );
        rows.sort_by_key(|s| s.id);
        rows
    }

    fn service_tab(&self, id: u32) -> Option<(u64, usize)> {
        self.groups.iter().find_map(|(&thread, group)| {
            let is = |tab: &super::TermTab| tab.service.as_ref().is_some_and(|s| s.id == id);
            Some((thread, group.tabs.iter().position(is)?))
        })
    }

    /// Ends the program of a service and closes its tab.
    pub fn stop_service(&mut self, id: u32) {
        self.want
            .retain(|w| w.service.as_ref().is_none_or(|s| s.id != id));
        if let Some((thread, index)) = self.service_tab(id) {
            self.close_tab(thread, index)
        }
    }

    pub fn select_service(&mut self, id: u32) {
        if let Some((thread, index)) = self.service_tab(id) {
            self.select_tab(thread, index)
        }
    }

    /// The end of the output, or nothing until the helper has sent it.
    pub fn service_output(&mut self, id: u32) -> Option<String> {
        let (thread, index) = self.service_tab(id)?;
        let tab = self.groups[&thread].tabs[index].id;
        if let Some(at) = self
            .outputs
            .iter()
            .position(|(t, _, done)| *t == tab && *done)
        {
            return Some(tail(&self.outputs.remove(at).1));
        }
        if self.outputs.iter().all(|(t, ..)| *t != tab)
            && let Some(client) = &self.client
        {
            self.outputs.push((tab, Vec::new(), false));
            self.next_request = self.next_request.wrapping_add(1);
            self.requests
                .push((self.next_request, tab, Request::Service));
            client.send(&ToHelper::Output {
                tab,
                id: self.next_request,
                start: 0,
                end: u64::MAX,
            });
        }
        None
    }

    pub(super) fn take_output(&mut self, tab: u16, lines: Vec<Line>, done: bool) {
        if let Some(output) = self.outputs.iter_mut().find(|(t, ..)| *t == tab) {
            output.1.extend(lines);
            output.2 = done
        }
    }
}

/// The last lines as text, with wrapped lines joined.
fn tail(lines: &[Line]) -> String {
    let mut text = String::new();
    for line in lines {
        if line.wrapped {
            text.push_str(&line.text)
        } else {
            text.push_str(line.text.trim_end());
            text.push('\n')
        }
    }
    let text = text.trim_end();
    let mut from = text
        .rmatch_indices('\n')
        .nth(OUTPUT_LINES - 1)
        .map_or(0, |(at, _)| at + 1);
    from = from.max(text.len().saturating_sub(OUTPUT_BYTES));
    text[text.ceil_char_boundary(from)..].into()
}
