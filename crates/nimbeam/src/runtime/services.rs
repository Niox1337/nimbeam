use super::Notify;
use crate::{
    State,
    terminal::{
        Terminals,
        service::{Service, ServiceRow},
        tab::TabEnd,
    },
};
use nimbeam_core::{Ask, Event, Mode, Seat, ServiceAction, ServiceCall};
use std::{
    mem::take,
    time::{Duration, Instant},
};

/// How long a new service may write before its agent hears back.
const START_WAIT: Duration = Duration::from_secs(2);

/// Calls of agents that still wait for an answer.
#[derive(Default)]
pub struct ServiceWork {
    /// How many services have been started, and how many times the user was asked.
    started: u32,
    asked: u32,
    asks: Vec<(String, Seat, String, ServiceCall)>,
    /// Reads by service, each with the moment from which it may be answered.
    reads: Vec<(u32, Instant, ServiceCall)>,
}

impl ServiceWork {
    /// Answers the calls of agents and does what the interface asks for.
    pub fn tick(&mut self, s: &mut State, terminals: &mut Terminals, notify: &Notify) {
        terminals.poll();
        self.reads.retain(|(_, _, call)| !call.gone());
        self.asks.retain(|(id, seat, _, call)| {
            if call.gone() {
                s.stage.hear(*seat, Event::Withdrawn(id.clone()))
            }
            !call.gone()
        });
        while let Some((seat, mode, action, call)) =
            s.stage.services.as_mut().and_then(|t| t.next_call())
        {
            self.accept(s, terminals, notify, (seat, mode), action, call)
        }
        for (id, allowed) in take(&mut s.stage.service_answers) {
            let Some(at) = self.asks.iter().position(|ask| ask.0 == id) else {
                continue;
            };
            let (_, seat, command, call) = self.asks.remove(at);
            if allowed {
                self.launch(s, terminals, notify, seat.thread, command, call)
            } else {
                call.reply("The user declined this service.", true)
            }
        }
        for id in take(&mut s.service_stops) {
            terminals.stop_service(id)
        }
        if let Some(id) = s.service_shown.take() {
            terminals.select_service(id)
        }
        self.answer(terminals);
        let rows = terminals.services();
        if s.services != rows {
            s.services = rows;
            notify()
        }
    }

    fn accept(
        &mut self,
        s: &mut State,
        terminals: &mut Terminals,
        notify: &Notify,
        (seat, mode): (Seat, Mode),
        action: ServiceAction,
        call: ServiceCall,
    ) {
        let mut rows = terminals.services();
        rows.retain(|row| row.thread == seat.thread);
        let known = |id| rows.iter().any(|row| row.id == id);
        match action {
            ServiceAction::Start(command) if mode == Mode::Bypass => {
                self.launch(s, terminals, notify, seat.thread, command, call)
            }
            ServiceAction::Start(command) => {
                self.asked += 1;
                let id = format!("service {}", self.asked);
                let ask = Ask {
                    id: id.clone(),
                    tool: "Background service".into(),
                    detail: command.clone(),
                    service: true,
                    ..Ask::default()
                };
                s.stage.hear(seat, Event::Ask(ask));
                self.asks.push((id, seat, command, call))
            }
            ServiceAction::Output(None) => {
                let list: Vec<_> = rows
                    .iter()
                    .map(|row| format!("{} {}", status(row), row.command))
                    .collect();
                if list.is_empty() {
                    call.reply("No services.", false)
                } else {
                    call.reply(&list.join("\n"), false)
                }
            }
            ServiceAction::Output(Some(id)) if known(id) => {
                self.reads.push((id, Instant::now(), call))
            }
            ServiceAction::Stop(id) if known(id) => {
                terminals.stop_service(id);
                call.reply(&format!("Service {id} was stopped."), false)
            }
            ServiceAction::Output(Some(id)) | ServiceAction::Stop(id) => {
                call.reply(&format!("There is no service {id}."), true)
            }
        }
    }

    fn launch(
        &mut self,
        s: &State,
        terminals: &mut Terminals,
        notify: &Notify,
        thread: u64,
        command: String,
        call: ServiceCall,
    ) {
        let Some(at) = s.stage.find(thread) else {
            return call.reply("The conversation is closed.", true);
        };
        self.started += 1;
        let id = self.started;
        let folder = s.stage.threads[at].folder.clone().into();
        terminals.start_service(thread, folder, Service { id, command });
        self.reads.push((id, Instant::now() + START_WAIT, call));
        let notify = notify.clone();
        let _ = std::thread::Builder::new().spawn(move || {
            std::thread::sleep(START_WAIT);
            notify()
        });
    }

    fn answer(&mut self, terminals: &mut Terminals) {
        let rows = terminals.services();
        let now = Instant::now();
        let mut ready: Vec<(u32, String, bool)> = vec![];
        for &(id, due, _) in &self.reads {
            if ready.iter().any(|r| r.0 == id) {
                continue;
            }
            let Some(row) = rows.iter().find(|row| row.id == id) else {
                let why = terminals.error.as_deref().unwrap_or("It was stopped.");
                ready.push((id, format!("Service {id} is not running. {why}"), true));
                continue;
            };
            if row.end == Some(TabEnd::Disconnected) {
                ready.push((id, status(row), true))
            } else if (now >= due || row.end.is_some())
                && let Some(text) = terminals.service_output(id)
            {
                ready.push((id, format!("{}\n\n{text}", status(row)), false))
            }
        }
        for (id, text, error) in ready {
            for (_, _, call) in self.reads.extract_if(.., |read| read.0 == id) {
                call.reply(&text, error)
            }
        }
    }
}

fn status(row: &ServiceRow) -> String {
    let id = row.id;
    match row.end {
        None => format!("Service {id} is running."),
        Some(TabEnd::Exited(code)) => format!("Service {id} ended with code {code}."),
        Some(TabEnd::Disconnected) => format!("Service {id} was disconnected."),
    }
}
