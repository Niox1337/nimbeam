use nimbeam_core::*;
use std::{
    fs,
    path::Path,
    process::Command,
    sync::{LazyLock, mpsc},
    thread,
};

/// A folder for this run, which also takes the copies.
static HOME: LazyLock<String> = LazyLock::new(|| {
    let dir = concat!(env!("CARGO_TARGET_TMPDIR"), "/copies");
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap();
    let dir = fs::canonicalize(dir).unwrap();
    let dir = plain(dir.to_str().unwrap()).into_owned();
    // SAFETY: Every test reads this value first, and only the standard library uses the environment.
    unsafe { std::env::set_var("NIMBEAM_HOME", format!("{dir}/data")) }
    dir
});

fn git(folder: &str, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@localhost",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn write(folder: &str, name: &str, text: &str) {
    fs::write(Path::new(folder).join(name), text).unwrap()
}

fn read(folder: &str, name: &str) -> String {
    fs::read_to_string(Path::new(folder).join(name)).unwrap()
}

fn repository(name: &str) -> String {
    let folder = format!("{}/{name}", *HOME);
    fs::create_dir(&folder).unwrap();
    git(&folder, &["init", "-q"]);
    write(&folder, "a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n");
    write(&folder, ".gitignore", ".env\n");
    git(&folder, &["add", "."]);
    git(&folder, &["commit", "-qm", "one"]);
    folder
}

fn stage(folder: &str, id: u64, steps: &[&str], links: &[(u64, u64, u64)]) -> Stage {
    let steps = steps.iter().zip(1..).map(|(name, id)| Step {
        id,
        name: (*name).into(),
        ..Default::default()
    });
    let links = links.iter().map(|&(from, to, rounds)| Link {
        from,
        to,
        rounds,
        exact: rounds > 0,
        ..Default::default()
    });
    let flow = Workflow {
        name: "Team".into(),
        steps: steps.collect(),
        links: links.collect(),
    };
    let mut g = Stage::default();
    g.workflows.push(flow);
    g.available.push(Member::default());
    let setup = Setup {
        folder: folder.into(),
        workflow: "Team".into(),
        ..Default::default()
    };
    g.request(None, "Fix it", &setup, id, false);
    g
}

/// Runs everything that can run. The agent gets the title of its step, its folder and its prompt.
fn run(g: &mut Stage, mut agent: impl FnMut(&str, &str, &str)) {
    let (requests, waiting) = mpsc::channel();
    let (replies, answers) = mpsc::channel();
    let worker = thread::spawn(move || git_worker(waiting, replies));
    loop {
        for (folder, merge) in g.next_merges() {
            let work = GitWork::Join(merge);
            let path = None;
            requests.send(GitRequest { folder, work, path }).unwrap();
            let GitReply::Joined(done) = answers.recv().unwrap() else {
                panic!("the repository is not trusted")
            };
            g.merged(done)
        }
        for (thread, part, folder) in g.next_setups() {
            assert!(Path::new(&folder).is_dir());
            g.copy_ready(thread, part, Ok(()))
        }
        let jobs = std::mem::take(&mut g.jobs);
        if jobs.is_empty() && g.preparations.is_empty() {
            break;
        }
        g.live.extend(jobs.iter().map(|j| j.seat));
        for job in &jobs {
            let title = g.threads[0].score[job.seat.part.unwrap()].title.clone();
            agent(&title, &job.folder, &job.prompt);
            g.hear(
                job.seat,
                Event::Message(format!("{title} is done in {}", job.folder)),
            )
        }
        for job in jobs {
            g.ended(job.seat, Outcome::Done)
        }
    }
    drop(requests);
    worker.join().unwrap()
}

#[test]
fn copies_are_merged_without_touching_what_the_user_has_done() {
    let project = repository("merge");
    write(&project, "a.txt", "1\n2\n3\n4\n5\n6\n7\n8\nmine\n");
    write(&project, "new.txt", "untracked");
    write(&project, "staged.txt", "staged");
    write(&project, ".env", "secret");
    git(&project, &["add", "staged.txt"]);
    let index = fs::read(format!("{project}/.git/index")).unwrap();
    let mut g = stage(
        &project,
        11,
        &["Plan", "Front", "Back", "Polish", "Ship"],
        &[(1, 2, 0), (1, 3, 0), (2, 4, 0), (4, 5, 0), (3, 5, 0)],
    );
    let mut front = String::new();
    run(&mut g, |title, folder, prompt| {
        assert_eq!(folder == project, matches!(title, "Plan" | "Ship"));
        assert_eq!(prompt.contains("a copy of the project"), folder != project);
        match title {
            "Plan" => write(folder, "plan.txt", "plan"),
            "Front" => {
                assert_eq!(
                    read(folder, "new.txt") + &read(folder, "plan.txt"),
                    "untrackedplan"
                );
                assert!(!Path::new(folder).join(".env").exists());
                write(
                    folder,
                    "a.txt",
                    &read(folder, "a.txt").replace('1', "front"),
                );
                front = folder.into()
            }
            "Back" => {
                assert_ne!(folder, front);
                write(folder, "a.txt", &read(folder, "a.txt").replace('7', "back"));
                fs::remove_file(format!("{folder}/new.txt")).unwrap();
                // The user goes on in the project.
                write(
                    &project,
                    "a.txt",
                    &read(&project, "a.txt").replace('4', "user"),
                )
            }
            "Polish" => {
                assert_eq!(folder, front);
                write(folder, "polish.txt", &read(folder, "a.txt")[..5])
            }
            _ => assert_eq!(
                read(folder, "a.txt"),
                "front\n2\n3\nuser\n5\n6\nback\n8\nmine\n"
            ),
        }
    });
    assert_eq!(g.news, [(11, News::Finished)]);
    assert!(g.threads[0].lanes.copies.is_empty() && !Path::new(&front).exists());
    assert_eq!(
        read(&project, "polish.txt") + &read(&project, ".env"),
        "frontsecret"
    );
    assert!(!Path::new(&project).join("new.txt").exists());
    assert_eq!(fs::read(format!("{project}/.git/index")).unwrap(), index);
    assert_eq!(git(&project, &["worktree", "list"]).lines().count(), 1);
}

#[test]
fn a_merge_does_not_replace_the_ignored_files_of_the_user() {
    let project = repository("ignored");
    write(&project, ".gitignore", ".env\ncache/\ninner/\n");
    write(&project, ".env", "secret");
    fs::create_dir(format!("{project}/cache")).unwrap();
    write(&project, "cache/data", "mine");
    git(&project, &["init", "-q", "inner"]);
    write(&project, "inner/data", "mine");
    let mut g = stage(&project, 16, &["One", "Two"], &[]);
    run(&mut g, |title, folder, _| {
        if title == "One" {
            fs::create_dir(format!("{folder}/inner")).unwrap();
            for name in [".gitignore", ".env", "cache", "inner/data"] {
                write(folder, name, "agent")
            }
        }
    });
    assert_eq!(g.news, [(16, News::Failed)]);
    assert_eq!(read(&project, ".env"), "secret");
    fs::remove_file(format!("{project}/.env")).unwrap();
    g.play(16);
    run(&mut g, |_, _, _| {});
    assert_eq!(read(&project, "cache/data"), "mine");
    fs::remove_dir_all(format!("{project}/cache")).unwrap();
    g.play(16);
    run(&mut g, |_, _, _| {});
    assert_eq!(read(&project, "inner/data"), "mine");
    fs::remove_dir_all(format!("{project}/inner")).unwrap();
    g.play(16);
    run(&mut g, |_, _, _| {});
    assert_eq!(g.news.last(), Some(&(16, News::Finished)));
    assert_eq!(
        read(&project, ".env") + &read(&project, "cache"),
        "agentagent"
    );
}

fn inner_repository(folder: &str) -> String {
    let inner = format!("{folder}/inner");
    fs::create_dir(&inner).unwrap();
    git(&inner, &["init", "-q"]);
    write(&inner, "a", "a");
    git(&inner, &["add", "."]);
    git(&inner, &["commit", "-qm", "one"]);
    inner
}

#[test]
fn steps_work_in_the_project_when_it_contains_another_repository() {
    let project = repository("nested");
    let inner = inner_repository(&project);
    let mut g = stage(&project, 17, &["One", "Two"], &[]);
    run(&mut g, |title, folder, _| {
        write(folder, &format!("inner/{title}"), title)
    });
    assert_eq!(g.news, [(17, News::Finished)]);
    assert_eq!(read(&inner, "One") + &read(&inner, "Two"), "OneTwo");
}

#[test]
fn a_repository_that_appears_during_the_run_keeps_its_files_and_those_of_the_steps() {
    let project = repository("appears");
    let links = [(1, 3, 0), (2, 3, 0), (3, 4, 0), (3, 5, 0)];
    let mut g = stage(
        &project,
        18,
        &["One", "Two", "Join", "Left", "Right"],
        &links,
    );
    let mut left = String::new();
    run(&mut g, |title, folder, _| {
        write(folder, title, title);
        match title {
            "One" => drop(inner_repository(&project)),
            "Left" => {
                fs::create_dir_all(format!("{folder}/inner")).unwrap();
                write(folder, "inner/new", "new");
                fs::create_dir(format!("{folder}/own")).unwrap();
                inner_repository(&format!("{folder}/own"));
                left = folder.into()
            }
            _ => {}
        }
    });
    assert_eq!(g.news, [(18, News::Finished)]);
    let all = ["One", "Two", "Left", "Right", "inner/a", "inner/new"];
    assert_eq!(
        all.map(|name| read(&project, name)).concat(),
        "OneTwoLeftRightanew"
    );
    assert_eq!(
        git(&format!("{project}/inner"), &["status", "--short"]),
        "?? new\n"
    );
    assert_eq!(read(&left, "own/inner/a"), "a");
    assert!(g.threads[0].entries.iter().any(|e| e.text.contains(&left)));

    // The conflict of the second copy would bring a file of the first one into its repository.
    let project = repository("collides");
    let mut g = stage(&project, 19, &["One", "Two"], &[]);
    let mut two = String::new();
    run(&mut g, |title, folder, _| {
        write(folder, "a.txt", title);
        if title == "One" {
            fs::create_dir(format!("{folder}/inner")).unwrap();
            write(folder, "inner/a", "one")
        } else {
            inner_repository(folder);
            two = folder.into()
        }
    });
    assert_eq!(g.news, [(19, News::Failed)]);
    assert_eq!(read(&two, "inner/a") + &read(&two, "a.txt"), "aTwo");
}

#[test]
fn a_copy_that_has_changed_after_its_merge_stays_with_its_changes() {
    let project = repository("kept");
    let links = [(1, 4, 0), (2, 4, 0), (3, 4, 0)];
    let mut g = stage(&project, 15, &["New", "Commit", "Same", "Ship"], &links);
    let mut folders = vec![];
    run(&mut g, |title, folder, _| {
        if title != "Ship" {
            write(folder, title, title);
            folders.push(folder.to_owned());
            return;
        }
        write(&folders[0], "late.txt", "late");
        write(&folders[1], "a.txt", "late");
        git(&folders[1], &["commit", "-qam", "late"]);
    });
    let there = |k: usize| Path::new(&folders[k]).exists();
    assert!(there(0) && there(1) && !there(2));
    assert_eq!(read(&folders[0], "late.txt"), "late");
    let t = &g.threads[0];
    let told = |k: usize| t.entries.iter().any(|e| e.text.contains(&folders[k]));
    assert!(told(0) && told(1) && !told(2) && t.phase == Phase::Idle);
    assert_eq!(
        read(&project, "New") + &read(&project, "Commit"),
        "NewCommit"
    );
    assert!(!Path::new(&project).join("late.txt").exists());

    // The end of the thread only takes the copy whose changes are all in the project.
    let prune = || {
        let (requests, waiting) = mpsc::channel();
        let (replies, answers) = mpsc::channel();
        let (folder, work) = (project.clone(), GitWork::Prune(15));
        let request = GitRequest {
            folder,
            work,
            path: None,
        };
        requests.send(request).unwrap();
        drop(requests);
        git_worker(waiting, replies);
        assert!(matches!(answers.recv(), Ok(GitReply::Pruned(error)) if error.is_empty()))
    };
    prune();
    assert!(there(0) && there(1));
    write(&project, "late.txt", "late");
    prune();
    assert!(!there(0) && there(1));
}

#[test]
fn a_conflict_goes_to_its_agent_once_and_leaves_the_project_alone_until_it_is_resolved() {
    let project = repository("conflict");
    let mut g = stage(&project, 12, &["One", "Two"], &[]);
    let mut asked = 0;
    let mut place = String::new();
    let mut agent = |title: &str, folder: &str, prompt: &str| {
        if !prompt.contains("do not fit together") {
            write(folder, "a.txt", &read(folder, "a.txt").replace('1', title));
            write(folder, title, "");
            return;
        }
        asked += 1;
        assert!(title == "Two" && prompt.contains("- a.txt"));
        let text = read(folder, "a.txt");
        assert!(text.contains("<<<<<<<") && text.contains("One") && text.contains("Two"));
        place = folder.into();
        if asked == 2 {
            let rest = text.split_once("2\n").unwrap().1;
            write(folder, "a.txt", &format!("One and Two\n2\n{rest}"))
        }
    };
    run(&mut g, &mut agent);
    let t = &g.threads[0];
    assert!(t.unmerged() || t.score[1].status == PartStatus::Failed);
    assert_eq!(t.score[1].activity, "Conflicts in a.txt");
    assert_eq!(t.score[1].result, format!("Two is done in {project}"));
    assert_eq!(git(&project, &["status", "--short"]), "");
    g.play(12);
    run(&mut g, &mut agent);
    assert_eq!(asked, 2);
    assert_eq!(read(&project, "a.txt").lines().next(), Some("One and Two"));
    assert!(Path::new(&project).join("One").exists() && !Path::new(&place).exists());
    assert_eq!(g.news, [(12, News::Failed), (12, News::Finished)]);
}

#[test]
fn each_round_of_a_loop_starts_from_the_merged_state_in_the_same_copies() {
    let project = repository("loop");
    let links = [(1, 2, 0), (1, 3, 0), (2, 4, 0), (3, 4, 0), (4, 1, 2)];
    let mut g = stage(&project, 13, &["Plan", "Left", "Right", "Check"], &links);
    let mut folders = vec![];
    run(&mut g, |title, folder, _| {
        let last = if title == "Left" { '1' } else { '9' };
        match title {
            "Plan" => {}
            "Check" => write(
                folder,
                "a.txt",
                &read(folder, "a.txt").replace('5', "checked"),
            ),
            _ => {
                let text = read(folder, "a.txt");
                assert_eq!(text.contains("checked"), folders.len() > 1);
                assert_eq!(text.matches("next ").count(), folders.len() / 2 * 2);
                write(
                    folder,
                    "a.txt",
                    &text.replace(last, &format!("next {last}")),
                );
                folders.push(folder.to_owned())
            }
        }
    });
    assert!(folders.len() == 4 && folders[..2] == folders[2..] && folders[0] != folders[1]);
    let text = read(&project, "a.txt");
    assert!(text.starts_with("next next 1\n") && text.ends_with("next next 9\n"));
}

#[test]
fn steps_run_one_after_another_where_no_copy_can_be_made() {
    let folder = format!("{}/plain", *HOME);
    fs::create_dir(&folder).unwrap();
    let mut g = stage(&folder, 14, &["One", "Two", "Three"], &[]);
    let mut run_alone = vec![];
    while !g.jobs.is_empty() || !g.preparations.is_empty() {
        for (_, merge) in g.next_merges() {
            let result = MergeResult::Unfit("this folder is not in a Git repository".into());
            g.merged(Merged {
                thread: merge.thread,
                trunk: String::new(),
                heads: vec![],
                kept: vec![],
                result,
            })
        }
        assert_eq!(g.jobs.len(), 1);
        let job = g.jobs.remove(0);
        assert_eq!(job.folder, folder);
        run_alone.push(job.seat.part);
        g.live.push(job.seat);
        g.ended(job.seat, Outcome::Done)
    }
    assert_eq!(run_alone, [Some(0), Some(1), Some(2)]);
}

#[test]
fn a_forked_copy_has_the_uncommitted_files_and_leaves_the_folder_alone() {
    let folder = repository("forked");
    fs::create_dir(format!("{folder}/app")).unwrap();
    write(&folder, "gone.txt", "gone");
    write(&folder, "app/b.txt", "app");
    git(&folder, &["add", "."]);
    git(&folder, &["commit", "-qm", "two"]);
    write(&folder, "a.txt", "staged");
    git(&folder, &["add", "."]);
    write(&folder, "a.txt", "later");
    write(&folder, "new.txt", "new");
    fs::remove_file(format!("{folder}/gone.txt")).unwrap();
    let status = ["status", "--porcelain"];
    let before = git(&folder, &status);
    let (requests, waiting) = mpsc::channel();
    let (replies, answers) = mpsc::channel();
    let worker = thread::spawn(move || git_worker(waiting, replies));
    let request = GitRequest {
        folder: format!("{folder}/app"),
        work: GitWork::Fork("fork-of-one".into()),
        path: None,
    };
    requests.send(request).unwrap();
    let GitReply::Created(copy) = answers.recv().unwrap() else {
        panic!("the copy was not created")
    };
    drop(requests);
    worker.join().unwrap();
    assert_eq!(git(&copy.path, &status), before);
    assert_eq!(git(&folder, &status), before);
    assert_eq!(git(&copy.path, &["show", ":a.txt"]), "staged");
    assert_eq!(read(&copy.path, "a.txt"), "later");
    assert_eq!(read(&copy.path, "new.txt"), "new");
    assert_eq!(read(&copy.folder(), "b.txt"), "app");
    let sources = Sources {
        original: copy.base.clone(),
        ..Sources::default()
    };
    let changes = list_changes(&copy.folder(), &sources).unwrap().changes;
    assert!(changes.iter().any(|c| c.path == "a.txt"));
}

fn ask(folder: &str, work: GitWork) -> GitReply {
    let (requests, waiting) = mpsc::channel();
    let (replies, answers) = mpsc::channel();
    let (folder, path) = (folder.to_owned(), None);
    requests.send(GitRequest { folder, work, path }).unwrap();
    drop(requests);
    git_worker(waiting, replies);
    answers.recv().unwrap()
}

#[test]
fn worktrees_in_one_folder_keep_their_own_checkpoints() {
    let folder = format!("{}/paired", *HOME);
    fs::create_dir(&folder).unwrap();
    let api = repository("paired/api");
    git(&api, &["worktree", "add", "-q", "-b", "side", "../side"]);
    let side = format!("{folder}/side");
    write(&side, "a.txt", "side\n");
    let (thread, number, until) = (32, 1, 0);
    let capture = GitWork::Capture {
        thread,
        number,
        until,
    };
    assert!(matches!(
        ask(&folder, capture),
        GitReply::Captured { number: 1, .. }
    ));
    write(&api, "a.txt", "api\n");
    write(&side, "a.txt", "later\n");
    let last = |_: &str| Sources {
        thread,
        last: number,
        scope: Scope::Last,
        ..Sources::default()
    };
    let parts = list_parts(&folder, last).unwrap();
    let counts: Vec<_> = parts
        .into_iter()
        .map(|(_, r)| r.unwrap().changes[0].removed)
        .collect();
    assert_eq!(counts, [9, 1]);
    let GitReply::Compared(preview) = ask(&folder, GitWork::Preview { thread, number }) else {
        panic!("no preview")
    };
    let restored = ask(&folder, GitWork::Restore { preview, undo: 2 });
    assert!(matches!(restored, GitReply::Restored { error, .. } if error.is_empty()));
    assert!(read(&api, "a.txt").starts_with("1\n") && read(&side, "a.txt") == "side\n");
}

#[test]
fn a_folder_of_repositories_is_restored_copied_and_merged_as_one() {
    let folder = format!("{}/several", *HOME);
    fs::create_dir_all(format!("{folder}/libs")).unwrap();
    let [api, web] = ["several/api", "several/libs/web"].map(repository);
    write(&folder, "notes.txt", "mine");
    let ask = |work| ask(&folder, work);
    let (thread, number, until) = (31, 1, 0);
    let captured = ask(GitWork::Capture {
        thread,
        number,
        until,
    });
    assert!(matches!(captured, GitReply::Captured { number: 1, .. }));
    let clean = folder_state(&folder, thread, number).unwrap();
    write(&api, "a.txt", "api\n");
    let edited = folder_state(&folder, thread, number).unwrap();
    write(&web, "new.txt", "web\n");
    ask(GitWork::End {
        thread,
        number,
        until,
    });
    let state = folder_state(&folder, thread, number).unwrap();
    assert!(state.now == state.ended && state.now.contains("libs/web"));
    assert!(clean.known != edited.known && edited.known == state.known);
    assert_ne!(edited.now, state.now);

    let GitReply::Created(copy) = ask(GitWork::Fork("try".into())) else {
        panic!("no copy")
    };
    let there = |name: &str| format!("{}/{name}", copy.path);
    assert_eq!(read(&there("api"), "a.txt"), "api\n");
    assert_eq!(read(&there("libs/web"), "new.txt"), "web\n");

    let GitReply::Compared(preview) = ask(GitWork::Preview { thread, number }) else {
        panic!("no preview")
    };
    let paths: Vec<_> = preview.files.iter().map(|f| &*f.path).collect();
    assert_eq!(paths, ["api/a.txt", "libs/web/new.txt"]);
    write(&web, "new.txt", "later\n");
    let restore = |preview| GitWork::Restore { preview, undo: 2 };
    let GitReply::Compared(preview) = ask(restore(preview)) else {
        panic!("a file was replaced that has changed since")
    };
    assert_eq!(read(&api, "a.txt"), "api\n");
    let restored = ask(restore(preview));
    assert!(matches!(restored, GitReply::Restored { error, .. } if error.is_empty()));
    assert!(read(&api, "a.txt").starts_with("1\n") && !Path::new(&web).join("new.txt").exists());

    git(&there("libs/web"), &["add", "."]);
    git(&there("libs/web"), &["commit", "-qm", "two"]);
    let refused = ask(GitWork::Merge(copy.clone()));
    assert!(matches!(refused, GitReply::Failed(why) if why.starts_with("api: ")));
    assert!(!Path::new(&web).join("new.txt").exists());
    git(&there("api"), &["commit", "-qam", "two"]);
    write(&web, "new.txt", "other\n");
    git(&web, &["add", "."]);
    git(&web, &["commit", "-qm", "other"]);
    let refused = ask(GitWork::Merge(copy.clone()));
    assert!(matches!(refused, GitReply::Failed(why) if why.starts_with("libs/web: ")));
    assert!(read(&api, "a.txt").starts_with("1\n") && read(&web, "new.txt") == "other\n");
    git(&web, &["reset", "-q", "--hard", "HEAD~1"]);
    assert!(matches!(
        ask(GitWork::Merge(copy.clone())),
        GitReply::MergedParts(parts) if parts == [("api".into(), true), ("libs/web".into(), true)]
    ));
    assert_eq!(read(&web, "new.txt"), "web\n");

    assert!(matches!(
        ask(GitWork::Merge(copy.clone())),
        GitReply::MergedParts(parts) if parts == [("api".into(), false), ("libs/web".into(), false)]
    ));
    write(&copy.path, "todo.txt", "keep");
    assert!(matches!(
        ask(GitWork::Remove(copy.clone())),
        GitReply::Failed(_)
    ));
    assert!(Path::new(&there("api")).is_dir());
    fs::remove_file(there("todo.txt")).unwrap();
    assert!(matches!(
        ask(GitWork::Remove(copy.clone())),
        GitReply::Removed(_)
    ));
    assert!(!Path::new(&copy.path).exists());
    assert_eq!(read(&folder, "notes.txt"), "mine")
}
