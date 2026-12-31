use crate::{
    shots::{audit, sample, shot, window_of},
    *,
};
use nimbeam_core::{
    Account, Agent, Aspect, Conflict, EntryKind, Lane, Link, Member, Part, PartStatus, Step, Theme,
    Workflow,
};

pub(super) fn flow_sample(theme: Theme) -> State {
    let mut s = sample();
    s.settings.prefs.theme = theme;
    let step = |id, name: &str, agent, model: &str, effort: &str, x, y| Step {
        id,
        name: name.into(),
        agent,
        model: model.into(),
        effort: effort.into(),
        x,
        y,
        ..Default::default()
    };
    let mut steps = vec![
        step(1, "Plan", Agent::Claude, "opus", "high", 0, 80),
        step(2, "Build", Agent::Claude, "sonnet", "", 264, 80),
        step(3, "Review", Agent::Claude, "sonnet", "", 528, 24),
        step(4, "Write the tests", Agent::Codex, "", "", 528, 152),
        step(5, "Ship", Agent::Claude, "", "", 792, 80),
    ];
    steps[2].skills = vec!["code-review".into(), "tdd".into()];
    steps[2].instructions = "Read the diff and list what is wrong.".into();
    steps[0].chat = true;
    let link = |from, to, rounds| Link {
        from,
        to,
        rounds,
        session: from == 1,
        ..Default::default()
    };
    let helped = |from, to, rounds, subagents| Link {
        subagents,
        ..link(from, to, rounds)
    };
    let mut home = helped(3, 2, 3, 2);
    home.instructions = "Fix only what the review lists.".into();
    let mut first = helped(1, 2, 0, 3);
    first.instructions = "Follow the plan.".into();
    s.settings.workflows = vec![Workflow {
        name: "Build and review".into(),
        steps,
        links: vec![
            first,
            link(2, 3, 0),
            link(2, 4, 0),
            link(3, 5, 0),
            helped(4, 5, 0, 5),
            home,
        ],
    }];
    s.ranks.data = ranked_sample(s.now_ms);
    let astra = |id: &str| nimbeam_core::ModelItem {
        id: id.into(),
        name: id.into(),
        levels: ["medium", "high", "max"].map(String::from).into(),
    };
    s.models.listed.push(nimbeam_core::Models {
        agent: Agent::Codex,
        names: ["gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol"]
            .map(astra)
            .into(),
        ..Default::default()
    });
    s.brief();
    s.show_section(Section::Workflows);
    s
}

fn ranked_sample(now_ms: u64) -> nimbeam_core::Rankings {
    let models = [
        ("Claude Fable 5.2", "max", 11.02),
        ("Claude Opus 5.6", "high", 2.66),
        ("GPT-6.3 Astra", "max", 3.95),
        ("Claude Opus 5.5", "max", 7.49),
        ("Claude Sonnet 5.6", "max", 2.86),
        ("GPT-6.3 Astra", "medium", 0.79),
        ("Claude Sonnet 5.5", "max", 4.34),
        ("Claude Opus 5.5", "high", 2.36),
        ("GPT-6.2 Sol", "max", 1.52),
        ("Claude Haiku 5.5", "high", 0.11),
    ];
    let ranks = |aspect| {
        let ranks = models.iter().enumerate();
        let ranks = ranks.map(|(i, &(name, effort, cost))| nimbeam_core::Rank {
            name: name.into(),
            effort: effort.into(),
            value: if aspect == Aspect::Cost {
                cost
            } else {
                1489. - 24. * i as f64
            },
        });
        let mut ranks: Vec<_> = ranks.collect();
        if aspect == Aspect::Cost {
            ranks.sort_by(|a, b| a.value.total_cmp(&b.value))
        }
        ranks
    };
    let board = |aspect| nimbeam_core::Board {
        aspect,
        date: "2026-12-23".into(),
        ranks: ranks(aspect),
    };
    nimbeam_core::Rankings {
        read_ms: now_ms,
        boards: Aspect::ALL.map(board).into(),
    }
}

#[test]
fn workflow_shots() {
    for (tag, theme, w, h) in [
        ("light-lg", Theme::Light, 1080., 720.),
        ("dark-sm", Theme::Dark, 760., 460.),
        ("dark-lg", Theme::Dark, 1080., 720.),
        ("light-sm", Theme::Light, 760., 460.),
    ] {
        for (name, messages) in [
            ("canvas", vec![]),
            ("list", vec![FlowMsg::Menu(Some(FlowMenu::List))]),
            ("step", vec![FlowMsg::Edit(3)]),
            (
                "model",
                vec![FlowMsg::Edit(3), FlowMsg::Menu(Some(FlowMenu::Model))],
            ),
            (
                "ranks",
                vec![FlowMsg::Edit(3), FlowMsg::Menu(Some(FlowMenu::Ranks))],
            ),
            (
                "cost",
                vec![
                    FlowMsg::Edit(3),
                    FlowMsg::Menu(Some(FlowMenu::Ranks)),
                    FlowMsg::Rank(Aspect::Cost),
                ],
            ),
            ("add", vec![FlowMsg::Menu(Some(FlowMenu::Ranks))]),
            ("rounds", vec![FlowMsg::Link(3, 2)]),
            ("link", vec![FlowMsg::Link(1, 2)]),
            ("plain", vec![FlowMsg::Link(2, 4)]),
            ("first", vec![FlowMsg::Edit(1)]),
            (
                "account",
                vec![FlowMsg::Edit(4), FlowMsg::Menu(Some(FlowMenu::Account))],
            ),
        ] {
            let mut h = window_of(flow_sample(theme), w, h);
            if name == "account" {
                let s = &mut h.app.s;
                s.settings.accounts.push(Account {
                    id: 8,
                    agent: Agent::Codex,
                    name: "Work".into(),
                });
                s.stage.available.push(Member {
                    agent: Agent::Codex,
                    account: 8,
                });
                s.settings.workflows[0].steps[3].effort = "high".into()
            }
            for msg in messages {
                h.app.s.update(Msg::Flow(msg))
            }
            h.app.s.ranks.loading = (name == "cost").then_some(0.375);
            h.frame();
            h.frame();
            h.advance(std::time::Duration::from_millis(300));
            shot(&mut h, &format!("workflow-{name}-{tag}"));
            audit(&mut h)
        }
        let mut s = flow_sample(theme);
        s.update(Msg::Settings(false));
        s.update(Msg::Flow(FlowMsg::Use("Build and review".into())));
        s.update(Msg::Flow(FlowMsg::Choose));
        let mut h = window_of(s, w, h);
        h.advance(std::time::Duration::from_millis(300));
        shot(&mut h, &format!("workflow-prompt-{tag}"));
        audit(&mut h)
    }
}

/// Four steps, two of them in copies: one works, the other one holds a conflict.
fn copies_sample(theme: Theme) -> State {
    let mut s = sample();
    s.settings.prefs.theme = theme;
    let i = s.at().unwrap();
    let t = &mut s.stage.threads[i];
    let part = |title: &str, cue: &[usize], status, activity: &str| Part {
        title: title.into(),
        cue: cue.to_vec(),
        status,
        activity: activity.into(),
        ..Default::default()
    };
    t.score = vec![
        part("Plan", &[], PartStatus::Done, ""),
        part("Front end", &[0], PartStatus::Playing, "Read src/cache.rs"),
        part(
            "Back end",
            &[0],
            PartStatus::Failed,
            "Conflicts in src/cache.rs",
        ),
        part("Ship", &[1, 2], PartStatus::Waiting, ""),
    ];
    t.workflow = "Team".into();
    t.push(EntryKind::Prompt, Agent::Claude, "Build the cache page");
    t.push(EntryKind::Score, Agent::Claude, "");
    for lane in [1, 2] {
        let copy = Lane {
            folder: format!("/work/worktrees/parser-{lane}"),
            open: true,
            conflict: (lane == 2).then(Conflict::default),
            ..Default::default()
        };
        t.lanes.copies.insert(lane, copy);
    }
    s
}

#[test]
fn copies_shots() {
    for (tag, theme, w, h) in [
        ("light-lg", Theme::Light, 1280., 720.),
        ("dark-sm", Theme::Dark, 760., 460.),
    ] {
        let mut h = window_of(copies_sample(theme), w, h);
        h.advance(std::time::Duration::from_millis(300));
        shot(&mut h, &format!("workflow-copies-{tag}"));
        audit(&mut h);
        h.click(cpui_test::Role::Button, "Open the copy");
        let open = h.app.s.reading.open.take();
        assert!(matches!(open, Some(Destination::Copy(2))))
    }
}

#[test]
fn a_part_of_a_score_takes_the_model_the_user_picks() {
    use cpui_test::Role::Button;
    for (tag, theme, w, h) in [
        ("light-lg", Theme::Light, 1280., 720.),
        ("dark-sm", Theme::Dark, 760., 460.),
    ] {
        let mut s = flow_sample(theme);
        s.in_settings = false;
        s.stage.available.push(Member {
            agent: Agent::Codex,
            account: 0,
        });
        let i = s.at().unwrap();
        let t = &mut s.stage.threads[i];
        let part = |title: &str, agent, model: &str, effort: &str, cue: &[usize]| Part {
            title: title.into(),
            agent,
            model: model.into(),
            effort: effort.into(),
            prompt: title.into(),
            cue: cue.to_vec(),
            ..Default::default()
        };
        t.score = vec![
            part("Change the parser", Agent::Claude, "opus", "high", &[]),
            part("Write the page", Agent::Codex, "gpt-6.3-astra", "max", &[]),
            part("Check the texts", Agent::Claude, "", "", &[0, 1]),
        ];
        t.score[0].kind = Some(Aspect::Coding);
        t.score[1].kind = Some(Aspect::Web);
        t.push(EntryKind::Prompt, Agent::Claude, "Build the cache page");
        t.push(EntryKind::Score, Agent::Claude, "");
        let mut h = window_of(s, w, h);
        h.advance(std::time::Duration::from_millis(300));
        shot(&mut h, &format!("score-models-{tag}"));
        h.click(Button, "Change the model of part 3");
        h.advance(std::time::Duration::from_millis(300));
        shot(&mut h, &format!("score-models-open-{tag}"));
        h.click(Button, "GPT-6.3 Astra Medium, Codex, Score 1369");
        h.frame();
        shot(&mut h, &format!("score-models-named-{tag}"));
        let part = &h.app.s.stage.threads[i].score[2];
        let chosen = (part.agent, part.model.as_str(), part.effort.as_str());
        assert_eq!(chosen, (Agent::Codex, "gpt-6.3-astra", "medium"));
        assert!(h.app.s.guard.part.is_none())
    }
}

#[test]
fn a_ranked_model_becomes_a_step_after_the_last_one() {
    use cpui_test::Role::Button;
    let mut h = window_of(flow_sample(Theme::Light), 760., 460.);
    for id in [6, 7] {
        h.click(Button, "Add step by model");
        h.frame();
        h.click(Button, "GPT-6.3 Astra Medium, Codex, Score 1369");
        h.frame();
        h.frame();
        let s = &h.app.s;
        assert!(s.flow.menu.is_none() && s.flow.step.is_none());
        let steps = &s.settings.workflows[0].steps;
        let step = steps.last().unwrap();
        assert_eq!(
            (step.id, step.agent, &*step.model, &*step.effort),
            (id, Agent::Codex, "gpt-6.3-astra", "medium")
        );
        assert!(steps.iter().all(|o| o.id == id || o.x + 196 < step.x));
        let right = (step.x as f32 + 196.) * s.flow.zoom + s.flow.pan.0;
        assert!(right <= s.flow.size.0);
    }
    shot(&mut h, "workflow-added");
}

/// Holds the pointer from one point to another, in several frames.
fn drag(h: &mut cpui_test::Harness<Nimbeam>, from: (f32, f32), to: (f32, f32)) {
    h.press_at(from);
    for k in 1..5 {
        let part = k as f32 / 4.;
        h.move_to((
            from.0 + (to.0 - from.0) * part,
            from.1 + (to.1 - from.1) * part,
        ));
    }
    h.release_at(to);
    h.frame();
}

#[test]
fn steps_are_dragged_and_joined_and_a_loop_asks_for_its_rounds() {
    use cpui::Key;
    use cpui_test::Role::{Button, MultilineTextInput, Switch, TextInput};
    let mut h = window_of(flow_sample(Theme::Light), 1280., 720.);
    let at = |h: &cpui_test::Harness<Nimbeam>, name: &str| h.get(Button, name).center();
    let links = |h: &cpui_test::Harness<Nimbeam>| h.app.s.settings.workflows[0].links.clone();

    let from = at(&h, "Edit Plan");
    drag(&mut h, from, (from.0, from.1 + 96.));
    let plan = &h.app.s.settings.workflows[0].steps[0];
    assert!(plan.x == 0 && plan.y > 80 && h.app.s.flow.step.is_none());

    // The way from Ship back to Plan closes a loop.
    let (from, to) = (at(&h, "Connect Ship"), at(&h, "Edit Plan"));
    drag(&mut h, from, to);
    assert!(links(&h).len() == 6 && h.app.s.flow.link.is_some());
    h.type_text("0");
    h.key(Key::Enter);
    h.frame();
    assert_eq!(links(&h).len(), 6);
    h.key(Key::Backspace);
    h.type_text("4");
    h.key(Key::Enter);
    h.frame();
    assert_eq!(
        links(&h).last(),
        Some(&Link {
            from: 5,
            to: 1,
            rounds: 4,
            ..Default::default()
        })
    );

    // One step takes over a session, and a loop can run all its rounds.
    let shared = |h: &cpui_test::Harness<Nimbeam>| {
        let links = links(h).into_iter().filter(|l| l.session);
        links.map(|l| (l.from, l.to)).collect::<Vec<_>>()
    };
    assert_eq!(shared(&h), [(1, 2)]);
    h.click(Button, "Link from Build to Review");
    h.frame();
    h.advance(std::time::Duration::from_millis(200));
    let focused = |h: &cpui_test::Harness<Nimbeam>| {
        let name = h.focused().and_then(|f| f.name().map(str::to_owned));
        name.unwrap_or_default()
    };
    assert_eq!(focused(&h), "Same session");
    let most = |h: &cpui_test::Harness<Nimbeam>| {
        let links = links(h);
        let link = links.iter().find(|l| (l.from, l.to) == (2, 3));
        link.map(|l| l.subagents)
    };
    assert_eq!(most(&h), Some(0));
    h.key(Key::Tab);
    h.key(Key::Space);
    h.frame();
    assert_eq!(most(&h), Some(3));
    assert_eq!(focused(&h), "Subagents");
    h.click(TextInput, "Most subagents");
    h.key(Key::Backspace);
    assert_eq!(most(&h), Some(3));
    h.type_text("5");
    h.frame();
    assert_eq!(most(&h), Some(5));
    h.click(MultilineTextInput, "Link instructions");
    h.type_text("Be strict");
    h.frame();
    let told = |l: &Link| l.instructions == "Be strict" && (l.from, l.to) == (2, 3);
    assert!(links(&h).iter().any(told));
    for _ in 0..60 {
        if focused(&h) != "Same session" {
            h.key(Key::Tab);
        }
    }
    assert_eq!(focused(&h), "Same session");
    h.key(Key::Space);
    h.frame();
    assert_eq!(shared(&h), [(1, 2), (2, 3)]);
    h.key(Key::Escape);
    h.frame();
    h.click(
        Button,
        "At most 3 rounds from Review back to Build, up to 2 subagents, with instructions",
    );
    h.frame();
    h.click(Switch, "Can end early");
    h.frame();
    assert!(links(&h).iter().any(|l| l.rounds == 3 && l.exact));
    h.key(Key::Escape);
    h.frame();

    // A wire that ends beside the steps adds one.
    let from = at(&h, "Connect Plan");
    drag(&mut h, from, (from.0 + 60., from.1 + 180.));
    assert_eq!(h.app.s.settings.workflows[0].steps.len(), 6);
    assert_eq!(
        links(&h).last(),
        Some(&Link {
            from: 1,
            to: 6,
            rounds: 0,
            ..Default::default()
        })
    );

    // Two steps are also joined without a drag.
    h.click(Button, "Connect Step 6");
    h.click(Button, "Edit Ship");
    h.frame();
    assert_eq!(links(&h).last().map(|l| (l.from, l.to)), Some((6, 5)));

    h.click(Button, "Edit Step 6");
    h.frame();
    h.click(TextInput, "Name");
    h.type_text(" b");
    h.click(Button, "Save");
    h.frame();
    assert_eq!(h.app.s.settings.workflows[0].steps[5].name, "Step 6 b");
    assert!(h.app.s.save_settings);
}

#[test]
fn an_agent_without_scores_leads_to_the_agents_in_the_settings() {
    use cpui_test::Role::Button;
    let mut s = flow_sample(Theme::Dark);
    s.stage.available = vec![Member {
        agent: Agent::Grok,
        account: 0,
    }];
    let mut h = window_of(s, 1080., 720.);
    h.click(Button, "Add step by model");
    h.advance(std::time::Duration::from_millis(300));
    shot(&mut h, "workflow-ranks-none");
    h.click(Button, "Add");
    assert!(h.app.s.in_settings && h.app.s.page.section == Section::Agents)
}

#[test]
fn undo_restores_a_removed_step_with_its_links_and_instructions() {
    use cpui::Shortcut;
    use cpui_test::Role::Button;
    let mut h = window_of(flow_sample(Theme::Light), 1080., 720.);
    let before = h.app.s.workflow().unwrap().clone();
    h.click(Button, "Edit Review");
    h.frame();
    h.click(Button, "Remove step");
    h.frame();
    let removed = h.app.s.workflow().unwrap().clone();
    assert!(removed.steps.len() < before.steps.len() && removed.links.len() < before.links.len());
    h.app.s.save_settings = false;
    h.shortcut(Shortcut::command('z'));
    h.frame();
    assert_eq!(h.app.s.workflow(), Some(&before));
    assert!(h.app.s.save_settings);
    h.shortcut(Shortcut::command('z').shift());
    h.frame();
    assert_eq!(h.app.s.workflow(), Some(&removed))
}
