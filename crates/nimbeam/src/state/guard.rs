use super::*;
#[derive(Default)]
pub struct Guard {
    pub part: Option<usize>,
    pub menu: PartMenu,
    pub play: Option<u64>,
    pub expiry_ns: u64,
    pub checks: HashMap<u64, u64>,
}
#[derive(Default, PartialEq)]
pub enum PartMenu {
    #[default]
    Agent,
    Model,
    Effort,
}
pub enum GuardMsg {
    Choose(usize),
    Assign(Member),
    Compare(usize),
    Efforts(usize),
    Effort(String),
    Pick(Choice),
    Policy(Policy),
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
            s.guard.menu = PartMenu::Agent;
            let target = s
                .stage
                .available
                .iter()
                .find(|&&m| s.stage.can_run(m, t.home()))
                .map_or(Focus::Menu("add"), |&m| Focus::Member(m));
            s.focus(target)
        }
        GuardMsg::Assign(m) => {
            let choice = Choice {
                agent: m.agent,
                ..Default::default()
            };
            assign(s, i, m, choice)
        }
        GuardMsg::Compare(p) => {
            if t.score.get(p).is_none_or(|p| p.status == PartStatus::Done) {
                return;
            }
            s.guard.part = Some(p);
            s.guard.menu = PartMenu::Model;
            if let Some(kind) = t.score[p].kind {
                s.ranks.aspect = kind
            }
            open_ranks(s)
        }
        GuardMsg::Efforts(p) => {
            if t.score
                .get(p)
                .is_some_and(|part| part.status != PartStatus::Done)
            {
                s.guard.part = Some(p);
                s.guard.menu = PartMenu::Effort
            }
        }
        GuardMsg::Effort(effort) => {
            let Some(p) = s.guard.part.take() else { return };
            let thread = t.id;
            let Some(part) = s.stage.threads[i].score.get_mut(p) else {
                return;
            };
            if part.status != PartStatus::Done {
                part.effort = effort;
                part.named = true;
                s.stage.saves.push(thread);
                s.focus(Focus::Part(thread, p))
            }
        }
        GuardMsg::Pick(choice) => {
            let part = s.guard.part.and_then(|p| t.score.get(p));
            let same = part.filter(|part| part.agent == choice.agent);
            let account = same.and_then(|part| part.account);
            let m = match account {
                Some(account) => Member {
                    agent: choice.agent,
                    account,
                },
                None => s.stage.member_for(t, choice.agent),
            };
            if let Some(p) = s.guard.part
                && s.ranks.aspect != Aspect::Cost
            {
                s.stage.threads[i].score[p].kind = Some(s.ranks.aspect)
            }
            assign(s, i, m, choice)
        }
        GuardMsg::Policy(policy) => {
            s.guard.part = None;
            s.stage.set_policy(i, policy);
            s.stage.policy = policy;
            s.settings.prefs.orchestra = policy;
            s.save_settings = true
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
                s.notice = t!("The original agent is unavailable.").into()
            }
        }
        GuardMsg::Star(_) => {}
    }
}
/// Gives the part of the open menu to an account with this model.
fn assign(s: &mut State, i: usize, m: Member, choice: Choice) {
    let Some(p) = s.guard.part.take() else { return };
    let t = &s.stage.threads[i];
    if t.score.get(p).is_none_or(|p| p.status == PartStatus::Done) || !s.stage.can_run(m, t.home())
    {
        return;
    }
    let thread = t.id;
    let part = &mut s.stage.threads[i].score[p];
    part.agent = m.agent;
    part.account = Some(m.account);
    part.model = choice.model;
    part.effort = choice.effort;
    part.named = true;
    s.stage.saves.push(thread);
    s.focus(Focus::Part(thread, p))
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
    s.notice = t!(
        "Could not check the sign-in for {account}.",
        account = s.settings.label(m)
    )
}
pub fn check_members(s: &mut State, running: &mut Vec<Errand>, now: u64, wake: &Wake) {
    let Some(i) = s.at() else { return };
    let mut members = vec![];
    let t = &s.stage.threads[i];
    if nimbeam_core::is_remote(&t.folder) {
        return;
    }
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
        s.notice = t!("Choose a replacement for each unavailable agent.").into();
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
