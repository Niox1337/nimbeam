use crate::*;
use Agent::{Antigravity, Claude, Codex};
use EntryKind::{Fault, Prompt as Request, Reply, Step};
use Outcome::{Done, Failed};

fn member(agent: Agent) -> Member {
    Member { agent, account: 0 }
}
fn stage() -> Stage {
    Stage {
        available: vec![member(Claude), member(Codex)],
        ..Default::default()
    }
}

#[test]
fn a_failed_solo_run_passes_its_unfinished_work_to_another_session_once() -> serde_json::Result<()>
{
    let mut g = stage();
    let setup = Setup {
        folder: "/work".into(),
        mode: Mode::ReadOnly,
        ..Default::default()
    };
    let mut t = Thread::new(7, "Fix", setup.clone());
    t.push(Request, Codex, "Already known");
    t.remember(Codex, "session", 0);
    t.mark_seen(Codex, 0);
    g.restore(t);
    assert_eq!(
        g.request(Some(7), "Fix the parser", &setup, 8, false),
        Some(7)
    );
    let seat = g.jobs[0].seat;
    g.jobs.clear();
    g.live.push(seat);
    g.hear(seat, Event::Step("Run  make test".into()));
    g.hear(seat, Event::Step("Edit  /work/parser.c".into()));
    g.hear(seat, Event::Delta("I changed the lexer".into()));
    g.hear(seat, Event::Fault("Quota exhausted".into()));
    assert!(!g.continue_with(7, member(Codex), ""));
    g.ended(seat, Failed);
    g.threads[0] = serde_json::from_slice(&serde_json::to_vec(&g.threads[0])?)?;
    assert!(
        !g.continue_with(7, member(Claude), "") && !g.continue_with(7, member(Antigravity), "")
    );
    assert!(g.continue_with(7, member(Codex), "") && !g.continue_with(7, member(Codex), ""));
    assert!(
        g.jobs.len() == 1 && g.jobs[0].session == "session" && g.jobs[0].mode == Mode::ReadOnly
    );
    assert!(g.threads[0].conductor == Codex && g.jobs[0].seat.agent == Codex);
    assert!(g.threads[0].entries.len() == 7 && g.threads[0].entries[6].kind == Step);
    assert!(!g.jobs[0].prompt.contains("Already known"));
    for part in [
        "Fix the parser",
        "Run  make test",
        "Edit  parser.c",
        "I changed the lexer",
        "Quota exhausted",
    ] {
        assert_eq!(g.jobs[0].prompt.matches(part).count(), 1);
    }
    let t = &mut g.threads[0];
    t.push(Reply, Codex, "界".repeat(21000));
    t.push(Step, Codex, "Run  make");
    let history = t.catch_up(Antigravity, false, 0, "");
    assert!(
        history.len() <= 60000
            && history.contains("Fix the parser")
            && history.contains("Run  make")
    );
    assert!(
        history.matches("Already known").count() == 1
            && history.contains("left out: 6.")
            && !history.contains('界')
    );
    t.push(Request, Codex, "检查".repeat(11000));
    t.push(Fault, Codex, "Network failure");
    let long = t.catch_up(Antigravity, false, 0, "");
    assert!(
        long.len() <= 60000
            && long.matches("检查").count() > 9900
            && long.contains("Network failure")
    );
    Ok(())
}

#[test]
fn a_score_plays_its_parts_in_order_and_ends_with_the_conductor() {
    let mut g = stage();
    assert_eq!(
        g.request(
            None,
            "Build it",
            &Setup {
                folder: "/tmp".into(),
                orchestra: true,
                ..Default::default()
            },
            7,
            false
        ),
        Some(7)
    );
    assert!(g.jobs.len() == 1 && g.jobs[0].mode == Mode::ReadOnly);
    let lead = g.jobs[0].seat;
    g.jobs.clear();
    g.threads[0].cues.push(Cue {
        trigger: Trigger::After(7),
        ..Default::default()
    });
    g.hear(lead,Event::Message("Plan.\n```score\n[{\"agent\":\"claude\",\"prompt\":\"a\"},{\"agent\":\"codex\",\"prompt\":\"b\",\"after\":[0]}]\n```".into()));
    g.ended(lead, Done);
    assert!(g.threads[0].score.len() == 2 && g.jobs.is_empty());
    // A plan that waits for the user is not the end of the thread.
    assert!(g.goes_on(7) && g.threads[0].cues[0].trigger == Trigger::After(7));
    assert!(g.news.len() == 1 && g.news[0].1 == News::Ready);
    g.play(7);
    assert!(g.jobs.len() == 1 && g.jobs[0].seat.part == Some(0) && g.jobs[0].mode == Mode::Ask);
    let first = g.jobs[0].seat;
    g.jobs.clear();
    g.ended(first, Failed);
    // Another agent tries once more before the score rests.
    let again = g.jobs.remove(0);
    assert!(again.seat.agent == Codex && again.prompt.contains("failed"));
    assert!(g.jobs.is_empty() && g.news.len() == 1);
    assert_eq!(g.threads[0].cues[0].trigger, Trigger::After(7));
    let first = again.seat;
    g.ended(first, Failed);
    assert!(
        g.threads[0].score[0].status == PartStatus::Failed
            && g.threads[0].phase == Phase::Idle
            && g.jobs.is_empty()
    );
    assert_eq!(g.threads[0].cues[0].trigger, Trigger::Waiting);
    g.threads[0].cues[0].trigger = Trigger::After(7);
    g.play(7);
    g.jobs.clear();
    g.ended(first, Done);
    assert!(g.jobs.len() == 1 && g.jobs[0].seat.part == Some(1));
    let second = g.jobs[0].seat;
    g.jobs.clear();
    g.ended(second, Done);
    assert!(
        g.threads[0].phase == Phase::Finale && g.jobs.len() == 1 && g.jobs[0].seat.part.is_none()
    );
    assert!(g.news.len() == 2 && g.news[1].1 == News::Failed);
    let finale = g.jobs.remove(0).seat;
    g.ended(finale, Done);
    assert!(g.news.len() == 3 && g.news[2].1 == News::Finished);
    assert!(matches!(g.threads[0].cues[0].trigger, Trigger::Instant(_)));
}

#[test]
fn an_answer_goes_to_the_agent_that_asked_once() {
    let mut g = Stage::default();
    g.available.push(member(Claude));
    let id = g.request(
        None,
        "Go",
        &Setup {
            folder: "/tmp".into(),
            ..Default::default()
        },
        7,
        false,
    );
    let seat = g.jobs[0].seat;
    let other = Seat { thread: 8, ..seat };
    g.hear(
        seat,
        Event::Ask(Ask {
            id: "a".into(),
            tool: "Bash".into(),
            detail: "ls".into(),
            input: "{}".into(),
            ..Default::default()
        }),
    );
    assert!(id == Some(7) && g.question(7) == Some(0) && g.question(8).is_none());
    g.answer(other, "a", Answer::Allow);
    assert!(g.deliveries.is_empty());
    g.answer(seat, "a", Answer::Allow);
    g.answer(seat, "a", Answer::Allow);
    assert!(g.deliveries.len() == 1 && g.deliveries[0].seat == seat && g.questions.is_empty());
}

#[test]
fn another_account_of_the_same_agent_takes_over_with_a_session_of_its_own() -> serde_json::Result<()>
{
    let own = member(Claude);
    let work = Member { account: 5, ..own };
    let mut g = Stage {
        available: vec![own, work],
        ..Default::default()
    };
    g.request(
        None,
        "Fix it",
        &Setup {
            folder: "/work".into(),
            ..Default::default()
        },
        7,
        false,
    );
    let seat = g.jobs[0].seat;
    g.jobs.clear();
    g.hear(seat, Event::Session("first".into()));
    g.hear(seat, Event::Fault("Quota exhausted".into()));
    g.ended(seat, Failed);
    assert!(g.alternatives(0) == [work] && g.continue_with(7, work, "Work"));
    assert!(
        g.jobs[0].seat.member() == work
            && g.jobs[0].session.is_empty()
            && g.jobs[0].prompt.contains("Fix it")
    );
    g.hear(g.jobs[0].seat, Event::Session("second".into()));
    let t: Thread = serde_json::from_slice(&serde_json::to_vec(&g.threads[0])?)?;
    assert!(
        t.session(Claude, 0) == "first" && t.session(Claude, 5) == "second" && t.lead() == work
    );
    assert!(prompts_to(&g.threads, own) == 1 && prompts_to(&g.threads, work) == 0);
    Ok(())
}

#[test]
fn a_fork_continues_a_copy_of_the_session_and_never_the_original() -> serde_json::Result<()> {
    use crate::agents::{claude::claude_arguments, codex::codex_session};
    for agent in [Claude, Codex] {
        let mut g = stage();
        let mut setup = Setup {
            folder: "/work".into(),
            mode: Mode::ReadOnly,
            ..Default::default()
        };
        setup.conductor = agent;
        let mut t = Thread::new(7, "Fix", setup.clone());
        t.push(Request, agent, "Question");
        t.push(Reply, agent, "Answer");
        t.remember(agent, "original", 0);
        t.mark_seen(agent, 0);
        t.push(EntryKind::Score, agent, "Workflow");
        t.score.push(Part {
            session: "original".into(),
            mode: Some(Mode::Bypass),
            ..Default::default()
        });
        g.restore(t);
        for id in [8, 9] {
            let copy = g.fork(0, None, id, setup.mode).expect("a fork");
            assert!(copy.score[0].session.is_empty());
            assert_eq!(copy.run_mode(), Mode::ReadOnly);
            g.restore(serde_json::from_slice(&serde_json::to_vec(&copy)?)?);
            g.threads.sort_by_key(|t| t.id)
        }
        assert_eq!(g.request(Some(8), "Go on", &setup, 10, false), Some(8));
        let job = g.jobs.remove(0);
        assert!(job.fork && job.session == "original" && job.prompt == "Go on");
        assert!(job.fresh_prompt.contains("Answer"));
        if agent == Claude {
            let args = claude_arguments(job.clone());
            assert!(
                args.windows(3)
                    .any(|a| a == ["--resume", "original", "--fork-session"])
            )
        } else {
            let line = codex_session(&job);
            assert!(line.contains("thread/fork") && !line.contains("thread/resume"))
        }
        g.live.push(job.seat);
        g.hear(job.seat, Event::Session("own".into()));
        g.ended(job.seat, Done);
        let i = g.find(8).expect("the fork");
        assert!(g.threads[i].fork.is_none() && g.threads[i].session(agent, 0) == "own");
        let i = g.find(7).expect("the original");
        assert_eq!(g.threads[i].session(agent, 0), "original");
        g.threads[i].push(Request, agent, "More");
        g.threads[i].mark_seen(agent, 0);
        assert_eq!(g.request(Some(9), "Go on", &setup, 11, false), Some(9));
        assert!(!g.jobs[0].fork && g.jobs[0].session.is_empty());
        assert!(g.jobs[0].prompt.contains("Answer"))
    }
    Ok(())
}

#[test]
fn a_prompt_counts_as_known_only_once_the_agent_has_it() {
    for agent in [Claude, Codex] {
        let mut g = stage();
        let mut setup = Setup {
            folder: "/work".into(),
            ..Default::default()
        };
        setup.conductor = agent;
        let mut t = Thread::new(7, "Fix", setup.clone());
        t.push(Request, agent, "Question");
        t.remember(agent, "old", 0);
        t.mark_seen(agent, 0);
        g.restore(t);
        for (text, handed) in [("One", false), ("Two", true), ("Three", false)] {
            g.request(Some(7), text, &setup, 10, false);
            let job = g.jobs.remove(0);
            assert!(!job.prompt.contains("Question") && job.fresh_prompt.contains("Question"));
            assert_eq!(job.prompt.contains("One"), text != "Three");
            if handed {
                g.handed.insert(job.seat);
            }
            g.ended(job.seat, Failed);
        }
        let seat = Seat {
            thread: 7,
            agent,
            ..Default::default()
        };
        g.hear(seat, Event::Session("new".into()));
        assert!(
            g.threads[0]
                .catch_up(agent, false, 0, "Four")
                .contains("Question")
        );
    }
}

#[test]
fn a_lost_server_or_a_changed_model_is_told_once() {
    let mut g = Stage::default();
    g.restore(Thread::new(1, "Fix", Setup::default()));
    let seat = |agent| Seat {
        thread: 1,
        part: None,
        agent,
        account: 0,
    };
    let init = r#"{"type":"system","subtype":"init","session_id":"a","model":"claude-opus-5-6[1m]","mcp_servers":[{"name":"web","status":"failed"},{"name":"db","status":"connected"},{"name":"mail","status":"needs-auth"}]}"#;
    let reply = |model| {
        format!(
            r#"{{"type":"assistant","parent_tool_use_id":null,"message":{{"model":"{model}","content":[]}}}}"#
        )
    };
    let update = r#"{"method":"mcpServer/startupStatus/updated","params":{"threadId":"b","name":"docs","status":"failed"}}"#;
    let same = reply("claude-opus-5-6-20261001");
    let other = reply("claude-sonnet-5-6");
    for _ in 0..2 {
        let mut job = Job {
            seat: seat(Agent::Claude),
            ..Job::default()
        };
        for line in [init, &same, &other] {
            let mut out = vec![];
            decode_line(&mut job, line, &mut out);
            for event in out {
                g.hear(job.seat, event)
            }
        }
        let mut job = Job {
            seat: seat(Agent::Codex),
            session: "b".into(),
            ..Job::default()
        };
        let mut out = vec![];
        decode_line(&mut job, update, &mut out);
        for event in out {
            g.hear(job.seat, event)
        }
    }
    let told: Vec<_> = g.threads[0].entries.iter().map(|e| &*e.text).collect();
    assert_eq!(
        told,
        [
            "MCP servers not connected: web",
            "claude-sonnet-5-6 answers instead of claude-opus-5-6",
            "MCP servers not connected: docs"
        ]
    );
}
