use super::test_helper::*;
use super::*;
#[test]
fn a_blocked_dependency_prevents_play_and_its_replacement_keeps_its_own_account() {
    let mut s = sample();
    let m = Member {
        agent: Agent::Codex,
        account: 0,
    };
    let work = Member { account: 8, ..m };
    s.stage.available = vec![s.setup.lead(), m];
    s.stage.signed.insert(m.key(), false);
    s.stage.threads[0].push(EntryKind::Score, Agent::Claude, "Plan");
    s.stage.threads[0].score = vec![
        Part {
            title: "First".into(),
            agent: Agent::Claude,
            prompt: "A".into(),
            ..Default::default()
        },
        Part {
            title: "Next".into(),
            agent: Agent::Codex,
            prompt: "B".into(),
            cue: vec![0],
            ..Default::default()
        },
    ];
    s.stage.play(7);
    assert!(s.stage.jobs.is_empty() && s.stage.threads[0].phase == Phase::Idle);
    s.stage.available.push(work);
    s.update(Msg::Guard(GuardMsg::Choose(1)));
    assert_eq!(s.focus, Some(Focus::Member(s.setup.lead())));
    s.update(Msg::Dismiss);
    assert!(s.guard.part.is_none() && s.stage.stops.is_empty());
    s.update(Msg::Guard(GuardMsg::Choose(1)));
    assert!(!s.stage.can_run(m, ""));
    s.update(Msg::Guard(GuardMsg::Assign(work)));
    assert_eq!(s.stage.threads[0].score[1].account, Some(8));
    s.stage.play(7);
    let first = s.stage.jobs.pop().expect("first job");
    s.stage.available = vec![s.setup.lead(), m];
    s.stage.signed.insert(m.key(), true);
    s.stage.ended(first.seat, Outcome::Done);
    assert!(s.stage.jobs.is_empty() && s.stage.threads[0].score[1].status == PartStatus::Failed);
}
#[test]
fn a_continuation_waits_for_the_last_reset_and_a_fresh_reading_then_yields_to_another_prompt()
-> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    let m = s.setup.lead();
    let t = &mut s.stage.threads[0];
    t.push(EntryKind::Prompt, m.agent, "Original");
    t.push(EntryKind::Fault, m.agent, "You've hit your limit");
    t.failed_at = Some(2);
    let mut data = nimbeam_core::Reading {
        limits: vec![
            Limit {
                name: "Week".into(),
                used: 100,
                reset: 20,
                ..Default::default()
            },
            Limit {
                name: "5 hours".into(),
                used: 100,
                reset: 10,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    s.stage.usage.accounts.insert(
        m.key(),
        Allowance {
            data: data.clone(),
            ..Default::default()
        },
    );
    assert_eq!(t.limit_reset(&s.stage.usage), Some(20000));
    s.stage.news.push((s.stage.threads[0].id, News::Failed));
    note_limits(&mut s);
    assert!(s.cue.limited.is_empty());
    s.settings.prefs.resume_after_limit = true;
    note_limits(&mut s);
    resume_limited(&mut s, dir, 0);
    s.stage.news.clear();
    assert_eq!(s.stage.usage.waiting, [m]);
    s.stage.usage.waiting.clear();
    resume_limited(&mut s, dir, 0);
    resume_limited(&mut s, dir, 0);
    let cues = &s.stage.threads[0].cues;
    assert_eq!(cues.len(), 1);
    assert_eq!(
        (cues[0].fault, &*cues[0].prompt.text),
        (Some(2), "Original")
    );
    s.now_ms = 20000;
    s.stage.usage.now_ms = s.now_ms;
    run_cues(&mut s, dir, 1);
    assert_eq!(s.stage.usage.waiting, [m]);
    assert!(s.stage.jobs.is_empty());
    s.stage.usage.waiting.clear();
    data.limits[0].reset = 50;
    s.stage.usage.accounts.insert(
        m.key(),
        Allowance {
            data,
            at: s.now_ms,
            ..Default::default()
        },
    );
    assert!(run_cues(&mut s, dir, 2));
    assert_eq!(s.stage.threads[0].cues[0].trigger, Trigger::Instant(50000));
    s.stage.threads[0].push(EntryKind::Prompt, m.agent, "Next");
    assert!(run_cues(&mut s, dir, 3));
    assert!(s.stage.threads[0].cues.is_empty() && s.stage.jobs.is_empty());
    Ok(())
}
#[test]
fn a_saved_interruption_only_continues_on_request_and_clears_when_the_run_ends() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.stage.threads[0].push(EntryKind::Prompt, Agent::Claude, "Check parser");
    s.stage.threads[0].run = Some(RunMark::Turn(Phase::Idle));
    save(dir, &s.stage.threads[0])?;
    s.stage.threads = load(dir);
    assert!(!working_in_background(&s) && s.stage.jobs.is_empty());
    s.update(Msg::Guard(GuardMsg::Resume(7)));
    assert_eq!(s.stage.jobs.len(), 1);
    assert!(!s.stage.resume_run(0));
    let job = s.stage.jobs.pop().expect("interrupted job");
    assert!(job.prompt.contains("Check parser"));
    s.stage.ended(job.seat, Outcome::Done);
    keep_now(&mut s, dir);
    assert!(load(dir)[0].run.is_none());
    Ok(())
}
