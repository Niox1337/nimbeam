use super::*;
#[derive(Default)]
pub struct Guard {
    pub part: Option<usize>,
    pub play: Option<u64>,
    pub expiry_ns: u64,
    pub checks: HashMap<u64, u64>,
}
pub enum GuardMsg {
    Choose(usize),
    Assign(Member),
    Resume(u64),
    Star(String),
}
pub fn guard_update(s: &mut State, action: GuardMsg) {
    if let GuardMsg::Star(id) = action {
        return star_model(s, &id);
    }
    let Some(i) = s.at() else { return };
    let t = &s.stage.threads[i];
    if s.stage.busy(t.id) || s.guard.play.is_some() {
        return;
    }
    match action {
        GuardMsg::Choose(p) => {
            if t.score.get(p).is_none_or(|p| p.status == PartStatus::Done) {
                return;
            }
            s.guard.part = Some(p);
            let target = s
                .stage
                .available
                .iter()
                .find(|&&m| s.stage.can_run(m))
                .map_or(Focus::Menu("add"), |&m| Focus::Member(m));
            s.focus(target)
        }
        GuardMsg::Assign(m) => {
            let Some(p) = s.guard.part.take() else { return };
            if t.score.get(p).is_none_or(|p| p.status == PartStatus::Done) || !s.stage.can_run(m) {
                return;
            }
            let thread = t.id;
            let part = &mut s.stage.threads[i].score[p];
            part.agent = m.agent;
            part.account = Some(m.account);
            s.stage.saves.push(thread);
            s.focus(Focus::Part(thread, p))
        }
        GuardMsg::Resume(id) => {
            if id != t.id
                || t.run.is_none()
                || s.git.thread == Some(id)
                || overlaps_restore(s, &t.folder)
            {
                return;
            }
            if matches!(t.run, Some(RunMark::Turn(Phase::Playing | Phase::Finale))) {
                s.send(Msg::Play)
            } else if s.stage.resume_run(i) {
                s.to_end = true
            } else {
                s.notice = "The original agent is unavailable.".into()
            }
        }
        GuardMsg::Star(_) => {}
    }
}
pub fn overlaps_restore(s: &State, folder: &str) -> bool {
    !s.history.restoring.is_empty() && overlaps(folder, &s.history.restoring)
}
pub fn check_score(s: &mut State) {
    let Some(i) = s.at() else { return };
    let t = &s.stage.threads[i];
    if s.guard.play.is_some() || s.stage.busy(t.id) || t.score.is_empty() {
        return;
    }
    s.guard.play = Some(t.id);
    s.find = true
}
pub fn check_failed(s: &mut State, m: Member) {
    s.guard.play = None;
    s.notice = format!("Could not check the sign-in for {}.", s.settings.label(m))
}
pub fn check_members(s: &mut State, running: &mut Vec<Errand>, now: u64, wake: &Wake) {
    let Some(i) = s.at() else { return };
    let mut members = vec![];
    let t = &s.stage.threads[i];
    for (p, item) in t.score.iter().enumerate() {
        if item.status == PartStatus::Done {
            continue;
        }
        let m = s.stage.part_member(i, p);
        if !members.contains(&m) {
            members.push(m)
        }
    }
    if members.is_empty() {
        members.push(t.lead())
    }
    running.retain(|e| e.purpose != Purpose::Ask);
    for m in members {
        if !s.stage.available.contains(&m) || m.agent.profile().signed_in.is_empty() {
            continue;
        }
        if let Some(e) = ask_signed(m, now, wake) {
            running.push(e)
        } else {
            check_failed(s, m)
        }
    }
}
pub fn finish_check(s: &mut State) {
    let Some(id) = s.guard.play.take() else {
        return;
    };
    let Some(i) = s.stage.find(id) else { return };
    if s.current != Some(id)
        || s.git.thread == Some(id)
        || overlaps_restore(s, &s.stage.threads[i].folder)
    {
        return;
    }
    if !s.stage.can_play(i) {
        s.notice = "Choose a replacement for each unavailable agent.".into();
        return;
    }
    s.stage.play(id)
}
pub fn menu_expiry(s: &State, now: u64) -> u64 {
    if !s.choosing {
        return 0;
    }
    let mut next = 0;
    for m in &s.stage.available {
        if let Some(a) = s.stage.usage.accounts.get(&m.key()) {
            for l in &a.data.limits {
                if !(1..=9223372036).contains(&l.reset) {
                    continue;
                }
                let at = l.reset as u64 * 1000;
                if at > s.now_ms {
                    deadline(&mut next, now, at - s.now_ms)
                }
            }
        }
    }
    next
}
