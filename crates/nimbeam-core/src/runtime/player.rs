use crate::*;

/// A running agent process and its pending input.
pub struct Player {
    pub seat: Seat,
    pub(crate) job: Job,
    pub encoding: Option<std::thread::ThreadId>,
    pub(super) child: super::process::Process,
    pub(crate) outgoing: Vec<u8>,
    pub(crate) errors: Vec<u8>,
    pub(crate) finished: bool,
    pub(crate) failed: bool,
    pub(crate) context_until: u64,
    closing: Option<u64>,
    opening: bool,
}

/// The most output one agent may deliver between two frames.
pub(crate) const TURN_BYTES: u64 = 1048576;

use super::{
    keys::start_deepseek,
    process::{CAPTURE_BYTES, Message, Output, Process},
    usage::{read_after_turn, session_cost},
};
use std::io;

pub(super) fn start(job: Job, deepseek: &DeepSeekKey, wake: &Wake) -> io::Result<Player> {
    let seat = job.seat;
    let profile = seat.agent.profile();
    let mut args = (profile.arguments)(job.clone());
    if seat.agent == Agent::Pi {
        args.extend(["--extension".into(), crate::agents::pi::pi_extension()?])
    }
    let mut child = if seat.agent == Agent::DeepSeek && !deepseek.value().is_empty() {
        let cmd = command(profile.program, args, &job.folder, true)?;
        start_deepseek(cmd, deepseek.value(), wake)?
    } else {
        let mut cmd = member_command(seat.member(), args, &job.folder)?;
        if seat.agent == Agent::Claude {
            // The process ends with the turn, and background work would end with it.
            cmd.env("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1");
            if std::env::var_os("BASH_MAX_TIMEOUT_MS").is_none() {
                cmd.env("BASH_MAX_TIMEOUT_MS", "7200000");
            }
        }
        if let Some(link) = &job.services
            && matches!(seat.agent, Agent::Claude | Agent::Pi)
        {
            cmd.env(crate::services::SERVICE_VAR, &link.address);
        }
        Process::spawn(cmd, true, Output::Lines(CAPTURE_BYTES), true, &[], wake)?
    };
    let line = (profile.opening)(job.clone());
    let opening = !line.is_empty();
    if !child.write(line.into_bytes()) {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    Ok(Player {
        seat,
        job,
        encoding: None,
        child,
        outgoing: Vec::new(),
        errors: Vec::new(),
        finished: false,
        failed: false,
        context_until: 0,
        closing: None,
        opening,
    })
}

impl Player {
    pub fn next_due(&self) -> Option<u64> {
        if self.context_until > 0 {
            Some(self.context_until)
        } else {
            self.closing
        }
    }

    pub(super) fn close(&mut self, now_ns: u64, wake: &Wake) {
        self.child.close_stdin();
        self.closing
            .get_or_insert(now_ns.saturating_add(wake.close_ns));
    }
}

pub(super) fn listen(p: &mut Player, g: &mut Stage, now_ns: u64, wake: &Wake) -> bool {
    let preparing = p.job.preparing.is_some();
    let mut bytes = 0;
    let mut events = Vec::new();
    while let Some(msg) = p.child.receive() {
        match msg {
            Message::Out(data) => {
                bytes += data.0.len();
                for line in data.0.split_inclusive(|&b| b == b'\n') {
                    let line = std::str::from_utf8(line).unwrap_or_default();
                    let line = line.strip_suffix('\n').unwrap_or(line);
                    if decode_line(&mut p.job, line, &mut events) && !p.finished {
                        g.heard_ns.insert(p.seat.thread, now_ns);
                    }
                    for event in events.drain(..) {
                        handle(p, g, event, now_ns, wake);
                    }
                }
            }
            Message::Error(data) => {
                bytes += data.0.len();
                let remaining = (TURN_BYTES as usize).saturating_sub(p.errors.len());
                p.errors
                    .extend_from_slice(&data.0[..remaining.min(data.0.len())]);
            }
            Message::Written(Err(_)) if p.context_until > 0 => p.close(now_ns, wake),
            Message::Written(Err(err)) if p.opening => {
                start_fault(g, p.seat, &err);
                p.failed = true;
                return true;
            }
            Message::Written(Err(_)) => {
                unreachable_agent(p, g);
                p.close(now_ns, wake);
            }
            Message::Written(Ok(())) => p.opening = false,
            Message::Eof => p.close(now_ns, wake),
            Message::Exit(_) => {
                p.closing
                    .get_or_insert(now_ns.saturating_add(wake.close_ns));
            }
            Message::Failed => return true,
            _ => {}
        }
        if bytes >= TURN_BYTES as usize {
            p.child.more();
            break;
        }
    }
    if p.child.eof && p.child.error_eof && p.child.exited && !p.opening {
        return true;
    }
    if !p.child.eof && !p.finished && !p.failed {
        if !p.child.partial() && bytes < TURN_BYTES as usize {
            let line = steering_line(g, &mut p.job);
            if !line.is_empty() {
                say(p, &line, g);
            }
        }
        flush_input(p, g);
    }
    if p.job.preparing.is_some() && !preparing && !p.finished && !p.failed {
        wake.request();
    }
    false
}

fn handle(p: &mut Player, g: &mut Stage, event: Event, now_ns: u64, wake: &Wake) {
    match event {
        Event::Waiting(_) | Event::Plan(_) if p.finished => return,
        Event::Finished => {
            if p.seat.part.is_none() {
                turn_finished(g, p.seat.thread)
            }
            close_turn(p, g);
            if !p.child.eof && p.outgoing.is_empty() && read_after_turn(p, &mut g.usage, now_ns) {
                return;
            }
            p.finished = true;
            p.close(now_ns, wake);
        }
        Event::Fault(_) => p.failed = true,
        Event::Send(line) => {
            if p.context_until > 0 {
                session_cost(p, &mut g.usage, line)
            } else {
                say(p, &line, g)
            }
            return;
        }
        _ => {}
    }
    g.hear(p.seat, event);
}

fn close_turn(p: &Player, g: &mut Stage) {
    if let Some(k) = g.prompts.active(p.seat.thread) {
        g.prompts.turns[k].closed = true
    }
}

pub(super) fn deliver(p: &mut Player, deliveries: &[Delivery], g: &mut Stage, now_ns: u64) {
    for d in deliveries {
        if d.seat == p.seat {
            g.heard_ns.insert(p.seat.thread, now_ns);
            say(p, &d.line, g);
        }
    }
}

fn say(p: &mut Player, line: &str, g: &mut Stage) {
    if p.outgoing.len().saturating_add(line.len()) > CAPTURE_BYTES {
        unreachable_agent(p, g);
        return;
    }
    if p.failed && p.closing.is_some() {
        return;
    }
    p.outgoing.extend_from_slice(line.as_bytes());
    flush_input(p, g);
}

fn flush_input(p: &mut Player, g: &mut Stage) {
    if p.outgoing.is_empty() || p.child.writing() {
        return;
    }
    if !p.child.write(std::mem::take(&mut p.outgoing)) {
        unreachable_agent(p, g)
    }
}

fn unreachable_agent(p: &mut Player, g: &mut Stage) {
    p.failed = true;
    close_turn(p, g);
    g.hear(
        p.seat,
        Event::Fault(format!("{} could not be reached.", p.seat.agent.label())),
    );
}

pub(super) fn start_fault(g: &mut Stage, seat: Seat, err: &io::Error) {
    let agent = seat.agent;
    let path = locate(agent.program()).unwrap_or_else(|| agent.program().into());
    let detail = err.to_string();
    let detail = detail
        .split_once(" (os error ")
        .map_or(detail.as_str(), |(s, _)| s);
    g.hear(
        seat,
        Event::Fault(format!(
            "{} could not start: {path}: {detail}",
            agent.label()
        )),
    );
}

pub(super) fn finish(p: Player, g: &mut Stage) {
    let seat = p.seat;
    let ok = p.finished && !p.failed;
    if !ok && !p.failed {
        let detail = String::from_utf8_lossy(&p.errors);
        let detail = detail.trim();
        g.hear(
            seat,
            Event::Fault(if detail.is_empty() {
                format!("{} ended without an answer.", seat.agent.label())
            } else {
                detail.into()
            }),
        );
    }
    drop(p);
    g.ended(seat, if ok { Outcome::Done } else { Outcome::Failed });
}

pub fn quit(p: Player) {
    drop(p)
}
