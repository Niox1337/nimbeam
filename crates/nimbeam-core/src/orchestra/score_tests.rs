use crate::*;

#[test]
fn a_score_is_read_and_cued_in_order() {
    let reply = "Two steps.\n\n```score\n[{\"title\":\"A\",\"agent\":\"claude\",\"prompt\":\"do a\",\"after\":[]},{\"title\":\"B\",\"agent\":\"codex\",\"prompt\":\"do b\",\"after\":[0]}]\n```";
    let mut draft = read_score(reply, Agent::Claude).expect("valid score");
    assert_eq!(draft.note, "Two steps.");
    assert_eq!(cued(&draft.parts), [0]);
    draft.parts[0].status = PartStatus::Done;
    draft.parts[0].result = "a is done".into();
    assert_eq!(cued(&draft.parts), [1]);
    assert!(part_prompt(&draft.parts, 1, "").contains("a is done"));
}

#[test]
fn a_score_that_waits_on_a_later_part_is_refused() {
    assert!(
        read_score(
            "```score\n[{\"agent\":\"claude\",\"prompt\":\"x\",\"after\":[0]}]\n```",
            Agent::Claude
        )
        .is_none()
    );
    for (after, cue) in [
        ("0", Some(vec![0])),
        ("[0]", Some(vec![0])),
        ("null", Some(vec![])),
    ]
    .into_iter()
    .chain(["1", "-1", "0.5", "true", "\"0\"", "{}"].map(|after| (after, None)))
    {
        let second = format!("{{\"agent\":\"claude\",\"prompt\":\"y\",\"after\":{after}}}");
        let reply = format!("```score\n[{{\"agent\":\"claude\",\"prompt\":\"x\"}},{second}]\n```");
        let read = read_score(&reply, Agent::Claude).map(|mut draft| draft.parts.remove(1).cue);
        assert_eq!(read, cue, "{after}");
    }
}

fn ranked(agent: Agent, model: &str, effort: &str, score: f64, cost: f64) -> RankedModel {
    RankedModel {
        agent,
        model: model.into(),
        name: model.into(),
        effort: effort.into(),
        score: Some(score),
        share: 0.,
        cost: Some(cost),
    }
}

/// A plan of two parts at the same time, which plays.
fn played(parts: &str) -> Stage {
    let member = |agent| Member { agent, account: 0 };
    let mut g = Stage {
        available: vec![member(Agent::Claude), member(Agent::Codex)],
        ranked: [
            (
                Aspect::Coding,
                vec![
                    ranked(Agent::Claude, "opus", "high", 1440., 2.66),
                    ranked(Agent::Codex, "astra", "max", 1420., 4.),
                    ranked(Agent::Codex, "luna", "medium", 1070., 0.03),
                ],
            ),
            (
                Aspect::Writing,
                vec![
                    ranked(Agent::Codex, "astra", "max", 1540., 4.),
                    ranked(Agent::Codex, "luna", "medium", 1500., 0.03),
                ],
            ),
        ]
        .into(),
        ..Default::default()
    };
    let setup = Setup {
        folder: "/work".into(),
        orchestra: true,
        ..Default::default()
    };
    g.request(None, "Build it", &setup, 7, false);
    let lead = g.jobs.remove(0);
    assert!(lead.prompt.contains("\"kind\": \"coding\""));
    g.hear(
        lead.seat,
        Event::Message(format!("```score\n[{parts}]\n```")),
    );
    g.ended(lead.seat, Outcome::Done);
    g.play(7);
    g
}

/// Ends every merge that waits as one without conflicts.
fn merge(g: &mut Stage) -> Vec<Goal> {
    let mut goals = vec![];
    while let Some((_, merge)) = g.next_merges().pop() {
        let copy = matches!(merge.goal, Goal::Copy(_)).then(|| Copied {
            root: format!("/copy{}", goals.len()),
            folder: format!("/copy{}", goals.len()),
            head: "a".into(),
        });
        goals.push(merge.goal);
        g.merged(Merged {
            thread: 7,
            trunk: "a".into(),
            heads: vec![],
            kept: vec![],
            result: MergeResult::Done(copy),
        });
        for (thread, part, _) in g.next_setups() {
            g.copy_ready(thread, part, Ok(()))
        }
    }
    goals
}

#[test]
fn a_part_takes_the_model_of_its_work_and_keeps_what_the_user_named() {
    let mut g = played(
        r#"{"kind":"coding","prompt":"a"},
        {"kind":"Writing","prompt":"b"},
        {"kind":"coding","agent":"codex","prompt":"c"},
        {"agent":"gemini","prompt":"d"}"#,
    );
    let chosen = |g: &Stage| -> Vec<_> {
        let parts = g.threads[0].score.iter();
        parts.map(|p| (p.agent, p.model.clone())).collect()
    };
    let names = |models: [(Agent, &str); 4]| models.map(|(a, m)| (a, m.to_owned())).to_vec();
    let (claude, codex) = (Agent::Claude, Agent::Codex);
    assert_eq!(
        chosen(&g),
        names([
            (claude, "opus"),
            (codex, "luna"),
            (codex, "astra"),
            (claude, "opus")
        ])
    );
    g.jobs.clear();
    g.preparations.clear();
    for part in &mut g.threads[0].score {
        part.status = PartStatus::Waiting
    }
    g.set_policy(0, Policy::Best);
    assert_eq!(
        chosen(&g),
        names([
            (claude, "opus"),
            (codex, "astra"),
            (codex, "astra"),
            (claude, "opus")
        ])
    );
}

#[test]
fn parts_at_the_same_time_work_in_copies_that_are_merged_before_the_finale() {
    let mut g = played(
        r#"{"agent":"claude","prompt":"a"},
        {"agent":"codex","prompt":"b"}"#,
    );
    assert!(g.jobs.is_empty() && merge(&mut g).len() == 2);
    let jobs = std::mem::take(&mut g.jobs);
    g.live.extend(jobs.iter().map(|j| j.seat));
    let folders: Vec<_> = jobs.iter().map(|j| j.folder.as_str()).collect();
    assert_eq!(folders, ["/copy0", "/copy1"]);
    assert!(jobs[0].prompt.contains("/copy0"));

    // The part that fails goes on in its copy with the nearest model of another agent, once.
    g.hear(jobs[0].seat, Event::Fault("Quota exhausted".into()));
    g.ended(jobs[0].seat, Outcome::Failed);
    let again = g.jobs.remove(0);
    let chosen = (
        again.seat.agent,
        again.model.as_str(),
        again.folder.as_str(),
    );
    assert_eq!(chosen, (Agent::Codex, "astra", "/copy0"));
    let last = g.threads[0].entries.last().expect("a line about it");
    assert!(last.text.contains("Quota exhausted"));
    g.ended(again.seat, Outcome::Done);
    g.ended(jobs[1].seat, Outcome::Done);

    assert!(g.jobs.is_empty() && g.threads[0].phase == Phase::Playing);
    let goals = merge(&mut g);
    assert!(matches!(&goals[..], [Goal::Project(copies)] if copies.len() == 2));
    let finale = g.jobs.remove(0);
    assert!(finale.seat.part.is_none() && finale.folder == "/work");
    assert!(g.threads[0].phase == Phase::Finale && g.threads[0].lanes.copies.is_empty());
}

#[test]
fn a_score_starts_by_itself_only_when_the_user_allows_it() {
    for auto_play in [false, true] {
        let mut g = Stage {
            available: vec![Member::default()],
            auto_play,
            ..Default::default()
        };
        let setup = Setup {
            folder: "/work".into(),
            orchestra: true,
            ..Default::default()
        };
        g.request(None, "Build it", &setup, 7, false);
        let lead = g.jobs.remove(0).seat;
        let score = "```score\n[{\"prompt\":\"a\"}]\n```";
        g.hear(lead, Event::Message(score.into()));
        g.ended(lead, Outcome::Done);
        assert_eq!(g.busy(7), auto_play);
        assert_eq!(g.threads[0].score.len(), 1);
    }
}

#[test]
fn a_score_starts_nothing_new_after_the_time_limit_until_it_is_played_again() {
    let m = Member::default();
    let part = |cue| Part {
        prompt: "a".into(),
        cue,
        ..Default::default()
    };
    let mut g = Stage {
        available: vec![m],
        time_limit_ns: 10,
        threads: vec![Thread {
            id: 7,
            folder: "/work".into(),
            score: vec![part(vec![]), part(vec![0])],
            ..Default::default()
        }],
        ..Default::default()
    };
    g.play(7);
    let first = g.jobs.remove(0).seat;
    g.limited_ns.insert(7, 5);
    g.now_ns = 15;
    g.ended(first, Outcome::Done);
    assert!(!g.busy(7) && g.threads[0].phase == Phase::Idle);
    assert_eq!(g.news, [(7, News::Limit)]);
    g.play(7);
    assert_eq!(g.jobs[0].seat.part, Some(1));
}
