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
    g.hear(lead,Event::Message("Plan.\n```score\n[{\"agent\":\"claude\",\"prompt\":\"a\"},{\"agent\":\"codex\",\"prompt\":\"b\",\"after\":[0]}]\n```".into()));
    g.ended(lead, Done);
    assert!(g.threads[0].score.len() == 2 && g.jobs.is_empty());
    assert!(g.news.len() == 1 && g.news[0].1 == News::Ready);
    g.play(7);
    assert!(g.jobs.len() == 1 && g.jobs[0].seat.part == Some(0) && g.jobs[0].mode == Mode::Ask);
    let first = g.jobs[0].seat;
    g.jobs.clear();
    g.ended(first, Failed);
    assert!(
        g.threads[0].score[0].status == PartStatus::Failed
            && g.threads[0].phase == Phase::Idle
            && g.jobs.is_empty()
    );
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
    g.ended(g.jobs[0].seat, Done);
    assert!(g.news.len() == 3 && g.news[2].1 == News::Finished);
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
