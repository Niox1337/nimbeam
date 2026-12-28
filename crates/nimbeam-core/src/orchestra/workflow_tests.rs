use crate::*;

fn step(id: u64, name: &str, agent: Agent) -> Step {
    Step {
        id,
        name: name.into(),
        agent,
        ..Default::default()
    }
}

fn link(from: u64, to: u64, rounds: u64) -> Link {
    Link {
        from,
        to,
        rounds,
        ..Default::default()
    }
}

/// Plan, then a loop of Build and Review, then Ship.
fn flow() -> Workflow {
    Workflow {
        name: "Loop".into(),
        steps: vec![
            step(4, "Ship", Agent::Claude),
            step(1, "Plan", Agent::Claude),
            step(2, "Build", Agent::Codex),
            step(3, "Review", Agent::Claude),
        ],
        links: vec![link(3, 2, 3), link(1, 2, 0), link(2, 3, 0), link(2, 4, 0)],
    }
}

#[test]
fn a_loop_needs_a_number_of_rounds_and_only_its_last_link_leads_back() {
    let mut w = flow();
    assert_eq!(w.loops(), [true, false, false, false]);
    assert!(w.problem().is_none() && w.closes(4, 1) && w.closes(2, 2) && !w.closes(1, 4));
    w.links[0].rounds = 0;
    assert!(w.problem().is_some() && w.parts("").is_err());
    w.links = vec![link(3, 2, 5), link(3, 2, 1), link(3, 9, 1)];
    w.tidy();
    assert_eq!(w.links, [link(3, 2, 0)]);
}

#[test]
fn a_workflow_repeats_its_loop_until_it_is_done_or_out_of_rounds() {
    for (answers, rounds) in [
        (vec!["LOOP: again", "**LOOP: done**"], 2),
        (vec!["LOOP: again"; 3], 3),
        (vec!["Nothing to add"], 1),
    ] {
        let mut g = Stage {
            workflows: vec![flow()],
            available: [Agent::Claude, Agent::Codex]
                .map(|agent| Member { agent, account: 0 })
                .to_vec(),
            ..Default::default()
        };
        let setup = Setup {
            folder: "/tmp".into(),
            workflow: "Loop".into(),
            ..Default::default()
        };
        g.request(None, "Fix the parser", &setup, 7, false);
        let mut run = Vec::new();
        let mut review = 0;
        while let Some(job) = g.jobs.pop() {
            // Ship waits for the whole loop, so that one agent runs at a time.
            assert!(g.jobs.is_empty());
            let title = g.threads[0].score[job.seat.part.unwrap()].title.clone();
            // Each round goes on in the session of the step.
            let later = !job.session.is_empty();
            assert_eq!(
                later,
                title == "Build" && review > 0 || title == "Review" && review > 0
            );
            assert!(later || job.prompt.contains("Fix the parser"));
            if title == "Build" && review > 0 {
                let job = Job {
                    prompt: job.fresh_prompt.clone(),
                    ..job.clone()
                };
                assert!(job.prompt.contains("Two bugs") && job.prompt.contains("built"));
                assert!(!job.prompt.contains("LOOP:"));
            }
            let answer = if title == "Review" {
                review += 1;
                format!("Two bugs\n{}", answers[review - 1])
            } else {
                "built".into()
            };
            run.push(title);
            g.live.push(job.seat);
            g.hear(
                job.seat,
                Event::Session(format!("s{}", job.seat.part.unwrap())),
            );
            g.hear(job.seat, Event::Message(answer));
            g.ended(job.seat, Outcome::Done);
        }
        assert_eq!(review, rounds);
        assert!(run.first().unwrap() == "Plan" && run.last().unwrap() == "Ship");
        assert_eq!(run.len(), 2 + 2 * rounds);
        let t = &g.threads[0];
        assert!(t.phase == Phase::Idle && t.entries.last().unwrap().kind == EntryKind::Reply);
        assert_eq!(g.news, [(7, News::Finished)]);
    }
}

#[test]
fn a_step_never_takes_another_account_than_the_chosen_or_the_most_used_one() {
    let account = |account| Member {
        agent: Agent::Codex,
        account,
    };
    let flow = |chosen| Workflow {
        name: "Two".into(),
        steps: vec![Step {
            account: chosen,
            ..step(1, "Build", Agent::Codex)
        }],
        ..Default::default()
    };
    for (chosen, lead, used) in [
        (None, Member::default(), Some(5)),
        (None, account(6), Some(6)),
        (Some(0), account(6), Some(0)),
        (Some(9), Member::default(), None),
    ] {
        let mut g = Stage {
            workflows: vec![flow(chosen)],
            available: vec![Member::default(), account(0), account(5), account(6)],
            ..Default::default()
        };
        let mut old = Thread::new(1, "Old", Setup::default());
        old.entries.push(Entry {
            agent: Agent::Codex,
            account: 5,
            ..Default::default()
        });
        g.threads.push(old);
        let mut setup = Setup {
            folder: "/tmp".into(),
            workflow: "Two".into(),
            ..Default::default()
        };
        setup.choose(lead);
        g.request(None, "Go", &setup, 7, false);
        assert_eq!(g.jobs.first().map(|job| job.seat.account), used);
        let i = g.find(7).unwrap();
        let result = &g.threads[i].score[0].result;
        assert_eq!(result.contains("no longer exists"), used.is_none());
    }
}

#[test]
fn a_session_passes_from_the_chat_through_the_steps_and_back() {
    let share = |from, to, rounds| Link {
        session: true,
        exact: rounds > 0,
        ..link(from, to, rounds)
    };
    let mut w = Workflow {
        name: "Loop".into(),
        steps: vec![
            step(1, "Plan", Agent::Claude),
            step(2, "Build", Agent::Claude),
            step(3, "Notes", Agent::Codex),
            step(4, "Check", Agent::Claude),
        ],
        links: vec![
            share(1, 2, 0),
            share(1, 3, 0),
            share(2, 4, 0),
            share(3, 4, 0),
            share(4, 2, 2),
        ],
    };
    w.steps[0].chat = true;
    w.steps[3].chat = true;
    w.steps[1].model = "sonnet".into();
    w.links[0].subagents = 3;
    w.links[4].subagents = 1;
    w.links[0].instructions = "Follow the plan".into();
    w.links[4].instructions = "Fix only the list".into();
    w.tidy();
    let shared: Vec<_> = w.links.iter().map(|l| l.session).collect();
    assert_eq!(shared, [true, false, true, false, true]);
    assert!(w.steps[0].chat && !w.steps[3].chat);
    let mut g = Stage {
        workflows: vec![w],
        available: [Agent::Claude, Agent::Codex]
            .map(|agent| Member { agent, account: 0 })
            .to_vec(),
        ..Default::default()
    };
    let mut t = Thread::new(7, "Parser", Setup::default());
    t.folder = "/tmp".into();
    t.push(EntryKind::Prompt, Agent::Claude, "Read it");
    t.remember(Agent::Claude, "chat", 0);
    t.mark_seen(Agent::Claude, 0);
    g.threads.push(t);
    let setup = Setup {
        folder: "/tmp".into(),
        workflow: "Loop".into(),
        ..Default::default()
    };
    g.request(Some(7), "Fix the parser", &setup, 8, false);
    let mut run = Vec::new();
    loop {
        for (_, merge) in g.next_merges() {
            g.merged(Merged {
                thread: merge.thread,
                trunk: String::new(),
                heads: vec![],
                kept: vec![],
                result: MergeResult::Unfit("this is a test".into()),
            })
        }
        if g.jobs.is_empty() {
            break;
        }
        let job = g.jobs.remove(0);
        let title = g.threads[0].score[job.seat.part.unwrap()].title.clone();
        let own = job.seat.agent == Agent::Codex;
        assert_eq!(job.session, if own { "" } else { "chat" });
        assert_eq!(
            job.prompt.contains("Fix the parser"),
            title != "Build" && title != "Check"
        );
        assert_eq!(job.prompt.contains("Read it"), own);
        assert!(own || job.fresh_prompt.contains("Read it"));
        assert!(!job.prompt.contains("result of Build") && !job.prompt.contains("LOOP:"));
        assert_eq!(job.model, if title == "Build" { "sonnet" } else { "" });
        let most = match title.as_str() {
            "Plan" => None,
            "Build" if run.len() == 1 => Some(3),
            "Build" => Some(1),
            _ => Some(0),
        };
        assert_eq!(job.subagents, most);
        for (text, told) in [
            ("Follow the plan", most == Some(3)),
            ("Fix only the list", most == Some(1)),
        ] {
            assert_eq!(job.prompt.contains(text), told);
            assert_eq!(job.fresh_prompt.contains(text), told);
        }
        g.live.push(job.seat);
        let id = if own { "notes" } else { "chat" };
        g.hear(job.seat, Event::Session(id.into()));
        g.hear(job.seat, Event::Message(format!("result of {title}")));
        g.ended(job.seat, Outcome::Done);
        run.push(title)
    }
    assert_eq!(run, ["Plan", "Build", "Notes", "Check", "Build", "Check"]);
    let t = &g.threads[0];
    assert_eq!(t.session(Agent::Claude, 0), "chat");
    assert_eq!(t.known(Agent::Claude, 0), t.entries.len() as u64);
    assert_eq!(t.session(Agent::Codex, 0), "");
}
