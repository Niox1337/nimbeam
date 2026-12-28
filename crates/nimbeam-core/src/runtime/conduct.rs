use super::player::{deliver, finish, listen, start, start_fault};
use crate::*;

/// Drain ready output and return the next absolute deadline in nanoseconds.
pub fn conduct(g: &mut Stage, players: &mut Vec<Player>, now_ns: u64, wake: &Wake) -> Option<u64> {
    g.now_ns = now_ns;
    let stops = std::mem::take(&mut g.stops);
    let deliveries = std::mem::take(&mut g.deliveries);
    let queued = g.jobs.len();
    let wanted = g.usage.deepseek.wanted;
    let mut i = 0;
    while i < players.len() {
        let p = &mut players[i];
        let seat = p.seat;
        deliver(p, &deliveries, g, now_ns);
        if stops.contains(&seat.thread) {
            quit(players.remove(i));
            g.ended(seat, Outcome::Stopped);
        } else if seat.part.is_some() && !g.can_run(seat.member()) {
            quit(players.remove(i));
            g.hear(seat, Event::Fault(score_fault(seat.member())));
            g.ended(seat, Outcome::Failed);
        } else if p.next_due().is_some_and(|until| now_ns >= until) || listen(p, g, now_ns, wake) {
            finish(players.remove(i), g);
        } else {
            i += 1;
        }
    }

    let mut due = players.iter().filter_map(Player::next_due).min();
    for (index, mut job) in std::mem::take(&mut g.jobs).into_iter().enumerate() {
        job.mode = job.mode.allowed(g.allow_bypass);
        let seat = job.seat;
        if stops.contains(&seat.thread) {
            g.ended(seat, Outcome::Stopped);
            continue;
        }
        if job.mode != Mode::ReadOnly && !job.checked {
            if job.checkpoint_due > 0 {
                due = Some(due.map_or(job.checkpoint_due, |d| d.min(job.checkpoint_due)));
            } else if index >= queued {
                wake.request();
            }
            g.jobs.push(job);
            continue;
        }
        if seat.agent == Agent::DeepSeek && !g.usage.deepseek.available() {
            g.jobs.push(job);
            continue;
        }
        g.live.push(seat);
        g.heard_ns.insert(seat.thread, now_ns);
        let Some(i) = g.find(seat.thread) else {
            g.ended(seat, Outcome::Stopped);
            continue;
        };
        let phase = g.threads[i].phase;
        if (seat.part.is_some() || phase == Phase::Finale)
            && (!g.can_run(seat.member()) || locate(seat.agent.program()).is_none())
        {
            g.hear(seat, Event::Fault(score_fault(seat.member())));
            g.ended(seat, Outcome::Failed);
            continue;
        }
        g.threads[i].run = Some(run_mark(&job, phase));
        // The first request of a plan is not part of the thread until the agent accepts it.
        if g.threads[i].entry_count() > 0 && save(&timeline_dir(), &g.threads[i]).is_err() {
            let error = if job.from_cue {
                "The queued cue could not be saved. Nothing was sent."
            } else {
                "The run could not be saved. Nothing was sent."
            };
            g.hear(seat, Event::Fault(error.into()));
            g.ended(seat, Outcome::Failed);
            continue;
        }
        if job.mode != Mode::ReadOnly && !job.compact {
            let services = g.services.as_mut();
            job.services = services.and_then(|s| s.admit(seat, job.mode));
        }
        match start(job, &g.usage.deepseek, wake) {
            Ok(player) => players.push(player),
            Err(err) => {
                start_fault(g, seat, &err);
                g.ended(seat, Outcome::Failed);
            }
        }
    }
    if !wanted && g.usage.deepseek.wanted {
        wake.request();
    }
    due
}
