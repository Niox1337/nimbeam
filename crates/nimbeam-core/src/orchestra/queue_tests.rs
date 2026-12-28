use crate::*;

#[test]
fn only_a_successful_run_releases_the_next_stored_request() -> serde_json::Result<()> {
    let mut g = Stage::default();
    g.available.push(Member::default());
    let setup = Setup {
        folder: "/work".into(),
        ..Default::default()
    };
    let id = g.request(None, "first", &setup, 7, false);
    let seat = g.jobs[0].seat;
    for text in ["second", "third"] {
        assert_eq!(
            g.submit(
                id,
                Prompt {
                    text: text.into(),
                    files: vec!["/a b".into()],
                    from: None,
                },
                setup.clone(),
                8,
                false
            ),
            id
        );
    }
    g.threads[0] = serde_json::from_slice(&serde_json::to_vec(&g.threads[0])?)?;
    g.jobs.clear();
    g.ended(seat, Outcome::Done);
    assert!(g.jobs.len() == 1 && g.jobs[0].prompt.ends_with("second\n/a b"));
    g.jobs.clear();
    g.ended(seat, Outcome::Stopped);
    assert!(g.jobs.is_empty() && g.threads[0].queue.len() == 1);
    assert_eq!(g.request(id, "retry", &setup, 10, false), id);
    g.jobs.clear();
    g.ended(seat, Outcome::Failed);
    assert!(g.jobs.is_empty() && g.send_next(0) && g.jobs[0].prompt.ends_with("third\n/a b"));
    Ok(())
}

/// A workflow that waits behind a running prompt and starts once it has ended.
fn queued_workflow(links: Vec<Link>, mode: Mode) -> Stage {
    let step = |id| Step {
        id,
        ..Default::default()
    };
    let mut g = Stage {
        available: vec![Member::default()],
        workflows: vec![Workflow {
            name: "Two".into(),
            steps: [1, 2].map(step).to_vec(),
            links,
        }],
        ..Default::default()
    };
    let mut setup = Setup {
        folder: "/work".into(),
        ..Default::default()
    };
    let id = g.request(None, "first", &setup, 7, false);
    let seat = g.jobs[0].seat;
    let prompt = |text: &str| Prompt {
        text: text.into(),
        ..Default::default()
    };
    setup.workflow = "Two".into();
    setup.mode = mode;
    g.submit(id, prompt("Look"), setup.clone(), 8, false);
    setup.workflow.clear();
    g.submit(id, prompt("later"), setup, 9, false);
    g.jobs.clear();
    g.ended(seat, Outcome::Done);
    g
}

#[test]
fn every_step_of_a_queued_workflow_keeps_the_mode_of_its_request() -> serde_json::Result<()> {
    let link = Link {
        from: 1,
        to: 2,
        ..Default::default()
    };
    let mut g = queued_workflow(vec![link], Mode::ReadOnly);
    for part in [0, 1] {
        assert_eq!(g.jobs.len(), 1);
        let job = g.jobs.remove(0);
        assert_eq!((job.seat.part, job.mode), (Some(part), Mode::ReadOnly));
        g.threads[0] = serde_json::from_slice(&serde_json::to_vec(&g.threads[0])?)?;
        assert_eq!(g.threads[0].mode, Mode::Ask);
        g.ended(job.seat, Outcome::Done)
    }
    Ok(())
}

#[test]
fn a_stop_during_the_last_merge_holds_the_queue() {
    let mut g = queued_workflow(vec![], Mode::Ask);
    let mut merges = 0;
    while let Some((_, merge)) = g.next_merges().pop() {
        merges += 1;
        let last = matches!(&merge.goal, Goal::Project(copies) if copies.len() == 2);
        if last {
            g.halt_preparations(&[7])
        }
        let copy = (!last).then(|| Copied {
            root: format!("/copy{merges}"),
            folder: format!("/copy{merges}"),
            head: "a".into(),
        });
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
        if g.jobs.len() == 2 {
            for job in std::mem::take(&mut g.jobs) {
                g.ended(job.seat, Outcome::Done)
            }
        }
    }
    let t = &g.threads[0];
    assert!(merges == 3 && !g.busy(7) && t.queue.len() == 1 && t.phase == Phase::Idle);
}
