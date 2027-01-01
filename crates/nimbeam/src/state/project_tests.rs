use super::test_helper::*;
use super::*;
use nimbeam_core::{GitReply, Project};

fn project(folder: &str, setup: &str) -> Project {
    Project {
        folder: folder.into(),
        setup: setup.into(),
        ..Project::default()
    }
}

#[test]
fn a_failed_setup_keeps_the_first_prompt_until_the_user_sends_it() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.installed = vec![s.setup.conductor];
    s.settings.agents.clone_from(&s.installed);
    s.settings.set_project(project("/work", "npm ci"));
    s.now_ms = 100;
    s.current = None;
    s.composer.show("Fix spacing");
    s.git.first = Some(FirstPrompt {
        cue: None,
        background: false,
        setup: s.setup.clone(),
        prompt: prompt("Fix spacing"),
    });
    let copy = Worktree {
        origin: "/work".into(),
        path: "/copies/work-fix-spacing".into(),
        base: "refs/heads/main".into(),
        branch: "nimbeam/fix-spacing".into(),
        inside: String::new(),
        repos: vec![],
    };
    git_finished(&mut s, GitReply::Created(copy.clone()));
    let id = s.current.ok_or("no thread")?;
    s.update(Msg::Send);
    s.update(Msg::Open(7));
    let (i, setup) = (s.stage.find(id).ok_or("no thread")?, s.setup.clone());
    s.hold_next(i, prompt("From the phone"), setup);
    s.update(Msg::Project(ProjectMsg::Stop(id)));
    keep_now(&mut s, dir);
    assert!(s.stage.jobs.is_empty() && s.project.failed(id));
    let stored = load(dir).into_iter().find(|t| t.id == id);
    let stored = stored.ok_or("the thread was not saved")?;
    assert_eq!(stored.queue[0].prompt.text, "Fix spacing");
    s.update(Msg::Project(ProjectMsg::Send(id)));
    assert_eq!(s.stage.jobs[0].folder, copy.path);
    assert!(s.stage.jobs[0].prompt.ends_with("Fix spacing"));
    Ok(())
}

#[test]
fn a_saved_project_replaces_only_its_own_folder() {
    let mut s = sample();
    let other = project("/work/app", "make");
    s.settings.set_project(other.clone());
    s.settings.set_project(project("/work", "npm ci"));
    s.update(Msg::Project(ProjectMsg::Open("/work".into())));
    let mut draft = s.project.draft.clone().expect("draft");
    draft.name = " Work ".into();
    draft.commands = vec![Default::default()];
    s.update(Msg::Project(ProjectMsg::Edit(Box::new(draft))));
    let notes = serde_json::json!({"projects":[{"folder":"/work", "description":"Guide", "roadmap":[{"text":"Login"}]}]});
    s.settings = propose_settings(&s.settings, &notes).unwrap().0;
    s.update(Msg::Project(ProjectMsg::Save));
    let mut saved = project("/work", "npm ci");
    saved.description = "Guide".into();
    saved.roadmap.push(RoadmapRow {
        text: "Login".into(),
        done: false,
    });
    saved.name = "Work".into();
    assert_eq!(s.settings.projects, [other, saved]);
    s.front = true;
    s.show_section(Section::Projects);
    s.save_settings = false;
    update_projects(
        &mut s,
        "/work".into(),
        ProjectsMsg::Type(Some("Login".into()), "Sign in".into()),
    );
    keep_project_edit(&mut s, 1, false);
    assert!(!s.save_settings);
    let add = serde_json::json!({"projects":[{"folder":"/work","roadmap":[{"text":"Search","done":true}]}]});
    s.settings = propose_settings(&s.settings, &add).unwrap().0;
    let due = s.project.page.due_ns;
    keep_project_edit(&mut s, due, false);
    let rows = &s.settings.projects[1].roadmap;
    assert_eq!(rows[0].text, "Sign in");
    assert_eq!(rows[1].text, "Search");
    assert!(rows[1].done && s.save_settings);
    let edit = |s: &mut State, row: &str, text: &str| {
        update_projects(
            s,
            "/work".into(),
            ProjectsMsg::Type(Some(row.into()), text.into()),
        );
        keep_project_edit(s, 0, true);
    };
    edit(&mut s, "Sign in", "Search");
    let page = &s.project.page;
    assert!(page.duplicate("/work", "Sign in"));
    assert_eq!(
        page.editing("/work", Some("Sign in")).unwrap().text,
        "Search"
    );
    update_projects(
        &mut s,
        "/work".into(),
        ProjectsMsg::Type(None, "Local".into()),
    );
    s.settings.projects[1].description = "External".into();
    s.settings.projects[1].instructions = "Keep".into();
    keep_project_edit(&mut s, 1, false);
    let due = s.project.page.due_ns;
    keep_project_edit(&mut s, due, false);
    assert!(s.project.page.edit.is_none());
    assert_eq!(s.settings.projects[1].description, "Local");
    assert_eq!(s.settings.projects[1].instructions, "Keep");
    edit(&mut s, "Sign in", "Search accounts");
    assert!(!s.project.page.duplicate("/work", "Sign in"));
    assert_eq!(s.settings.projects[1].roadmap[0].text, "Search accounts");
    assert!(s.settings.projects[1].roadmap[1].done);
}

#[test]
fn starting_a_project_reuses_the_console_until_failure() {
    use crate::terminal::{service::ServiceRow, tab::TabEnd};
    let mut s = sample();
    let mut p = project(".", "");
    p.start = vec!["false".into(), "echo unexpected".into()];
    s.settings.set_project(p.clone());
    let start = |s: &mut State| update_projects(s, ".".into(), ProjectsMsg::Start);
    for _ in 0..3 {
        start(&mut s);
    }
    let id = s.project.page.console.unwrap();
    assert_eq!(s.project.page.consoles, ["."]);
    assert_eq!(s.project.page.play.take().as_deref(), Some("."));
    s.services.push(ServiceRow {
        id: 1,
        thread: id,
        title: Some("Test".into()),
        command: p.start.join("\n"),
        end: None,
    });
    s.project.page.console = None;
    start(&mut s);
    assert_eq!(s.project.page.console, Some(id));
    assert!(s.project.page.play.is_none());
    update_projects(&mut s, ".".into(), ProjectsMsg::Forget);
    assert!(s.settings.project(".").is_some());
    s.services[0].end = Some(TabEnd::Exited(1));
    start(&mut s);
    assert_eq!(s.project.page.play.take().as_deref(), Some("."));
    assert_eq!(s.project.page.console, Some(id));
    update_projects(&mut s, ".".into(), ProjectsMsg::Forget);
    assert!(s.settings.project(".").is_none());
    s.project.page.console = None;
    p.folder = "./missing-project-folder".into();
    s.settings.set_project(p.clone());
    update_projects(&mut s, p.folder, ProjectsMsg::Start);
    assert!(s.project.page.play.is_none() && s.project.page.console.is_none());
    assert!(s.notice.contains("missing-project-folder"));
}

#[test]
fn a_cue_keeps_its_time_while_its_copy_is_prepared_or_the_window_closes() -> Result {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let mut s = sample();
    s.settings.set_project(project("/work", "npm ci"));
    s.now_ms = 100;
    s.current = None;
    let cue = Cue {
        id: 100,
        prompt: prompt("Later"),
        setup: s.setup.clone(),
        trigger: Trigger::Instant(500),
        ..Cue::default()
    };
    s.git.first = Some(FirstPrompt {
        setup: cue.setup.clone(),
        prompt: cue.prompt.clone(),
        cue: Some(cue),
        background: false,
    });
    let copy = Worktree {
        origin: "/work".into(),
        path: "/copies/work-later".into(),
        base: "refs/heads/main".into(),
        branch: "nimbeam/later".into(),
        inside: String::new(),
        repos: vec![],
    };
    let (requests, _sent) = std::sync::mpsc::channel();
    let (tx, replies) = std::sync::mpsc::channel();
    s.git.running = true;
    tx.send(GitReply::Created(copy))?;
    finish_history(&mut s, &requests, &replies, None);
    assert!(cue_work(&mut s, dir) && s.cue_waits());
    let id = s.current.ok_or("no thread")?;
    assert_eq!(load(dir)[0].cues[0].trigger, Trigger::Instant(500));

    // The user decides about the cue once the setup has failed.
    for _ in 0..2 {
        s.update(Msg::Project(ProjectMsg::Stop(id)));
        keep_now(&mut s, dir);
        assert_eq!(load(dir)[0].cues[0].trigger, Trigger::Waiting);
    }
    s.update(Msg::Project(ProjectMsg::Send(id)));
    keep_now(&mut s, dir);
    assert_eq!(load(dir)[0].cues[0].trigger, Trigger::Instant(500));

    s.git.thread = Some(id);
    s.git.running = true;
    tx.send(GitReply::Removed(String::new()))?;
    finish_history(&mut s, &requests, &replies, None);
    keep_now(&mut s, dir);
    assert_eq!(load(dir)[0].folder, "/work");
    Ok(())
}
#[test]
fn a_read_only_project_limits_the_mode_until_the_user_changes_it_there() {
    let mut s = sample();
    s.installed = vec![Agent::Claude, Agent::Codex];
    s.settings.agents.clone_from(&s.installed);
    allow_bypass(&mut s, true);
    let mut work = project("/work", "");
    work.mode = Some(Mode::Bypass);
    s.settings.set_project(work);
    s.update(Msg::Timeline(TimelineMsg::Start("/work".into())));
    assert_eq!(s.setup.mode, Mode::Bypass);
    let mut careful = project("/careful", "");
    careful.mode = Some(Mode::ReadOnly);
    s.settings.set_project(careful);
    s.update(Msg::Conduct(Member {
        agent: Agent::Codex,
        account: 0,
    }));
    s.choose_draft("/careful");
    assert_eq!(
        (s.setup.conductor, s.setup.mode),
        (Agent::Codex, Mode::ReadOnly)
    );
    s.update(Msg::Mode(ModeMsg::Choose(Mode::Ask)));
    s.offer();
    assert_eq!(s.setup.mode, Mode::Ask);
    s.choose_draft("/other");
    assert_eq!(s.setup.mode, Mode::Ask);
    s.choose_draft("/work");
    assert_eq!(s.setup.mode, Mode::Ask);
    s.choose_draft("/careful");
    assert_eq!(s.setup.mode, Mode::ReadOnly);
}
#[test]
fn a_project_here_leaves_out_the_agents_of_hosts() {
    let mut s = sample();
    let here = s.setup.lead();
    let far = Member {
        agent: Agent::Pi,
        account: 0,
    };
    s.stage.available = vec![far, here];
    s.stage.absent.insert(far.agent);
    s.current = None;
    s.setup.choose(far);
    s.project.chosen = true;
    s.enter_project("/other");
    assert_eq!(s.setup.lead(), here);
    assert!(s.agents_in("/other").eq([&here]));
}

#[test]
fn a_project_never_changes_to_another_account() {
    let mut s = sample();
    let agent = Agent::Claude;
    let own = Member { agent, account: 5 };
    s.installed = vec![agent];
    s.settings.turn(agent, true);
    s.settings.accounts.push(nimbeam_core::Account {
        id: 5,
        agent,
        name: "Work".into(),
    });
    let mut work = project("/work", "");
    (work.agent, work.account) = (Some(agent), Some(5));
    s.settings.set_project(work);
    s.offer();
    s.update(Msg::New);
    s.update(Msg::Mode(ModeMsg::Next));
    s.choose_draft("/work");
    s.composer.show("Check");
    assert!(s.setup.lead() == own && s.ready());
    for account in [0, 5] {
        s.update(Msg::Project(ProjectMsg::Open("/work".into())));
        let draft = s.project.draft.as_mut().expect("project settings");
        draft.account = Some(account);
        s.update(Msg::Project(ProjectMsg::Save));
        assert_eq!(s.setup.account, account);
    }
    s.brief();
    s.settings.accounts.clear();
    s.offer();
    assert!(s.setup.lead() == own && !s.ready());
    s.composer.clear();
    s.offer();
    assert!(s.setup.lead() == own && !s.ready());
    let t = Thread::new(
        9,
        "Part",
        Setup {
            folder: "/work".into(),
            conductor: Agent::Codex,
            ..Setup::default()
        },
    );
    assert_eq!(s.stage.member_for(&t, agent), own);
}

#[test]
fn new_threads_follow_the_mode_of_the_settings_unless_the_user_chose_one() -> Result {
    let mut s = sample();
    let m = Member {
        agent: Agent::Antigravity,
        account: 0,
    };
    s.installed = vec![m.agent];
    s.settings.agents.clone_from(&s.installed);
    s.page.last_folder = "/work".into();
    for (chosen, expected) in [(false, Mode::Auto), (true, Mode::ReadOnly)] {
        s.settings.prefs.mode = Mode::Ask;
        s.update(Msg::New);
        s.composer.show("Fix spacing");
        if chosen {
            s.update(Msg::Mode(ModeMsg::Choose(Mode::ReadOnly)))
        }
        s.update(Msg::Open(7));
        s.settings.prefs.mode = Mode::Auto;
        s.update(Msg::New);
        assert_eq!(s.composer.field, "Fix spacing");
        assert_eq!(s.setup.mode, expected);
        s.now_ms += 100;
        s.update(Msg::Send);
        let job = s.stage.jobs.pop().ok_or("no run")?;
        assert_eq!((job.seat.agent, job.mode), (m.agent, expected));
    }
    Ok(())
}
