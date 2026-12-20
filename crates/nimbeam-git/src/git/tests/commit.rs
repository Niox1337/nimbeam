//! 提交与状态的测试：读取父提交、在浅克隆的边界上撤销提交、检查新增的行时不运行仓库配置的命令。

use super::*;

fn sh(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(root).args(args).output();
    String::from_utf8(out.unwrap().stdout).unwrap()
}

#[test]
fn undoing_the_boundary_commit_of_a_shallow_clone_keeps_the_branch() {
    let Some(git) = real_git() else {
        return;
    };
    let dir = crate::test_util::scratch("git-undo-shallow");
    let dir = std::fs::canonicalize(&dir).unwrap();
    let (origin, shallow) = (dir.join("origin"), dir.join("shallow"));
    std::fs::create_dir_all(&origin).unwrap();
    init_repo(&origin);
    let a = origin.join("a.rs");
    for text in ["one\n", "two\n"] {
        std::fs::write(&a, text).unwrap();
        git.stage(&origin, std::slice::from_ref(&a)).unwrap();
        git.commit(&origin, text.trim(), false).unwrap();
    }
    let url = if cfg!(windows) {
        format!("file:///{}", origin.to_string_lossy().replace('\\', "/"))
    } else {
        format!("file://{}", origin.display())
    };
    sh(&dir, &["clone", "-q", "--depth", "1", &url, "shallow"]);
    let head = git.last_commit(&shallow).unwrap();

    assert!(git.undo_commit(&shallow, &head.oid).is_err());
    assert_eq!(git.last_commit(&shallow).unwrap().oid, head.oid);
    let _ = remove_repo(&dir);
}

fn submodule_repo(name: &str) -> Option<(PathBuf, PathBuf, String, String)> {
    real_git()?;
    let root = crate::test_util::scratch(name);
    let origin = root.join("origin");
    let parent = root.join("parent");
    std::fs::create_dir_all(&origin).unwrap();
    std::fs::create_dir_all(&parent).unwrap();
    let run = |dir: &Path, args: &[&str]| -> String {
        let out = fixture_command(dir).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    for dir in [&origin, &parent] {
        init_repo(dir);
        set_identity(dir, "t", "t@t");
    }
    let mut old = String::new();
    let mut new = String::new();
    for text in ["one\n", "two\n"] {
        std::fs::write(origin.join("a.txt"), text).unwrap();
        run(&origin, &["add", "a.txt"]);
        run(&origin, &["commit", "-q", "-m", text.trim()]);
        let oid = run(&origin, &["rev-parse", "HEAD"]);
        if old.is_empty() {
            old = oid;
        } else {
            new = oid;
        }
    }
    run(&parent, &["commit", "-q", "--allow-empty", "-m", "parent"]);
    let url = if cfg!(windows) {
        format!("file:///{}", origin.to_string_lossy().replace('\\', "/"))
    } else {
        format!("file://{}", origin.display())
    };
    run(
        &parent,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &url,
            "sub",
        ],
    );
    run(&parent, &["commit", "-q", "-m", "add submodule"]);
    Some((parent.clone(), parent.join("sub"), old, new))
}

#[test]
fn submodule_commits_read_head_index_and_worktree() {
    let Some(git) = real_git() else { return };
    let Some((parent, sub, old, new)) = submodule_repo("git-submodule-commits") else {
        return;
    };
    let cancel = Cancel::default();
    let commits = git.submodule_commits(&parent, &sub, &cancel).unwrap();
    assert_eq!(
        (commits.head.as_deref(), commits.index.as_deref()),
        (Some(new.as_str()), Some(new.as_str()))
    );
    assert_eq!(commits.worktree.as_deref(), Some(new.as_str()));

    fixture_command(&sub)
        .args(["checkout", "-q", &old])
        .output()
        .unwrap();
    let commits = git.submodule_commits(&parent, &sub, &cancel).unwrap();
    assert_eq!(commits.head.as_deref(), Some(new.as_str()));
    assert_eq!(commits.index.as_deref(), Some(new.as_str()));
    assert_eq!(commits.worktree.as_deref(), Some(old.as_str()));

    let status = git.status(&parent, &cancel).unwrap();
    let entry = status
        .entries
        .iter()
        .find(|entry| entry.path == sub)
        .unwrap();
    assert!(entry.is_submodule);
    let add = fixture_command(&parent)
        .args(["add", "sub"])
        .output()
        .unwrap();
    assert!(add.status.success());
    let commits = git.submodule_commits(&parent, &sub, &cancel).unwrap();
    assert_eq!(commits.head.as_deref(), Some(new.as_str()));
    assert_eq!(commits.index.as_deref(), Some(old.as_str()));
    assert_eq!(commits.worktree.as_deref(), Some(old.as_str()));

    let deinit = fixture_command(&parent)
        .args(["submodule", "deinit", "-f", "sub"])
        .output()
        .unwrap();
    assert!(deinit.status.success());
    assert!(sub.is_dir() && sub.read_dir().unwrap().next().is_none());
    let commits = git.submodule_commits(&parent, &sub, &cancel).unwrap();
    assert_eq!(commits.head.as_deref(), Some(new.as_str()));
    assert_eq!(commits.index.as_deref(), Some(old.as_str()));
    assert_eq!(commits.worktree, None);

    std::fs::remove_dir_all(&sub).unwrap();
    let commits = git.submodule_commits(&parent, &sub, &cancel).unwrap();
    assert_eq!(commits.head.as_deref(), Some(new.as_str()));
    assert_eq!(commits.index.as_deref(), Some(old.as_str()));
    assert_eq!(commits.worktree, None);

    let _ = remove_repo(parent.parent().unwrap());
}

#[test]
fn updating_submodules_restores_pointer_changes() {
    let Some(git) = real_git() else { return };
    let Some((parent, sub, old, new)) = submodule_repo("git-submodule-update") else {
        return;
    };
    let head = |dir: &Path| {
        let out = fixture_command(dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let staged = |dir: &Path| {
        let out = fixture_command(dir)
            .args(["ls-files", "--stage", "--", "sub"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        (text.split_whitespace().nth(1).unwrap_or_default()).to_owned()
    };

    let config = fixture_command(&parent)
        .args(["config", "submodule.sub.update", "none"])
        .output()
        .unwrap();
    assert!(config.status.success());

    fixture_command(&sub)
        .args(["checkout", "-q", &old])
        .output()
        .unwrap();
    git.update_submodules(&parent, &[]).unwrap();
    assert_eq!(head(&sub), old);

    std::fs::write(sub.join("a.txt"), "dirty\n").unwrap();
    let error = git
        .update_submodules(&parent, std::slice::from_ref(&sub))
        .unwrap_err();
    assert!(!error.is_empty());
    assert_eq!(head(&sub), old);
    std::fs::write(sub.join("a.txt"), "one\n").unwrap();

    git.update_submodules(&parent, std::slice::from_ref(&sub))
        .unwrap();
    assert_eq!(head(&sub), new);
    assert_eq!(staged(&parent), new);

    fixture_command(&sub)
        .args(["checkout", "-q", &old])
        .output()
        .unwrap();
    let add = fixture_command(&parent)
        .args(["add", "sub"])
        .output()
        .unwrap();
    assert!(add.status.success());
    assert_eq!(staged(&parent), old);
    git.rollback(&parent, std::slice::from_ref(&sub), &[])
        .unwrap();
    assert_eq!(staged(&parent), new);
    assert_eq!(head(&sub), old);
    git.update_submodules(&parent, std::slice::from_ref(&sub))
        .unwrap();
    assert_eq!(head(&sub), new);

    let _ = remove_repo(parent.parent().unwrap());
}

#[cfg(unix)]
#[test]
fn added_lines_run_no_textconv_program() {
    let Some(git) = real_git() else {
        return;
    };
    let dir = crate::test_util::scratch("git-added-textconv");
    let root = std::fs::canonicalize(&dir).unwrap();
    init_repo(&root);
    std::fs::write(root.join(".gitattributes"), "*.t diff=x\n").unwrap();
    let file = root.join("a.t");
    std::fs::write(&file, "one\n").unwrap();
    git.stage(&root, &[file.clone(), root.join(".gitattributes")])
        .unwrap();
    git.commit(&root, "first", false).unwrap();
    let marker = root.join("ran");
    let script = root.join("run.sh");
    let body = format!("#!/bin/sh\ntouch '{}'\ncat \"$1\"\n", marker.display());
    crate::test_util::write_script(&script, &body);
    sh(
        &root,
        &["config", "diff.x.textconv", script.to_str().unwrap()],
    );
    std::fs::write(&file, "one\ntwo\n").unwrap();

    let added = git.added_lines(&root, false, std::slice::from_ref(&file));
    assert!(!marker.exists());
    if let Ok(added) = added {
        assert_eq!(added, ["two"]);
    }
    let _ = remove_repo(&dir);
}

#[test]
fn resolve_conflicts_handles_content_and_modify_delete_sides() {
    let Some(git) = real_git() else {
        return;
    };
    let dir = crate::test_util::scratch("git-resolve-conflicts");
    let root = std::fs::canonicalize(&dir).unwrap();
    init_repo(&root);
    set_identity(&root, "t", "t@t");
    fixtures::append_config(&root, "[core]\n\tautocrlf = false\n");
    let run = |args: &[&str]| {
        let out = fixture_command(&root).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    let both = root.join("both.txt");
    let del_ours = root.join("del_ours.txt");
    let del_theirs = root.join("del_theirs.txt");
    let untouched = root.join("untouched.txt");
    std::fs::write(&both, "base\n").unwrap();
    std::fs::write(&del_ours, "base\n").unwrap();
    std::fs::write(&del_theirs, "base\n").unwrap();
    std::fs::write(&untouched, "keep\n").unwrap();
    git.stage(
        &root,
        &[
            both.clone(),
            del_ours.clone(),
            del_theirs.clone(),
            untouched.clone(),
        ],
    )
    .unwrap();
    git.commit(&root, "base", false).unwrap();

    run(&["checkout", "-b", "feature"]);
    std::fs::write(&both, "feature\n").unwrap();
    std::fs::write(&del_ours, "feature-modified\n").unwrap();
    std::fs::remove_file(&del_theirs).unwrap();
    git.stage(&root, &[both.clone(), del_ours.clone(), del_theirs.clone()])
        .unwrap();
    git.commit(&root, "feature changes", false).unwrap();

    run(&["checkout", "main"]);
    std::fs::write(&both, "main\n").unwrap();
    std::fs::remove_file(&del_ours).unwrap();
    std::fs::write(&del_theirs, "main-modified\n").unwrap();
    git.stage(&root, &[both.clone(), del_ours.clone(), del_theirs.clone()])
        .unwrap();
    git.commit(&root, "main changes", false).unwrap();

    let merged = fixture_command(&root)
        .args(["merge", "feature"])
        .output()
        .unwrap();
    assert!(!merged.status.success());

    let status = git.status(&root, &Cancel::default()).unwrap();
    assert_eq!(status.operation, Some(Operation::Merge));
    assert_eq!(
        status.conflict_targets(),
        [Some("main".into()), Some("feature".into())]
    );

    std::fs::write(&untouched, "keep-dirty\n").unwrap();

    git.resolve_conflicts(
        &root,
        &[both.clone(), del_ours.clone(), untouched.clone()],
        ConflictSide::Ours,
    )
    .unwrap();
    git.resolve_conflicts(
        &root,
        std::slice::from_ref(&del_theirs),
        ConflictSide::Theirs,
    )
    .unwrap();

    assert_eq!(std::fs::read_to_string(&both).unwrap(), "main\n");
    assert!(!del_ours.exists());
    assert!(!del_theirs.exists());
    assert_eq!(std::fs::read_to_string(&untouched).unwrap(), "keep-dirty\n");

    let after = git.status(&root, &Cancel::default()).unwrap();
    assert!(after.entries.iter().all(|e| !e.conflicted()));

    git.abort_operation(&root, Operation::Merge).unwrap();
    run(&["checkout", "-f", "feature"]);
    let rebased = fixture_command(&root)
        .args(["rebase", "main"])
        .output()
        .unwrap();
    assert!(!rebased.status.success());
    let rebase_status = git.status(&root, &Cancel::default()).unwrap();
    assert_eq!(rebase_status.operation, Some(Operation::Rebase));
    let [ours, theirs] = rebase_status.conflict_targets();
    assert!(ours.as_deref().is_some_and(|s| s.starts_with("HEAD · ")));
    assert!(
        theirs
            .as_deref()
            .is_some_and(|s| s.starts_with("feature · "))
    );
    git.resolve_conflicts(
        &root,
        &[both.clone(), del_ours.clone(), del_theirs.clone()],
        ConflictSide::Theirs,
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&both).unwrap(), "feature\n");
    assert_eq!(
        std::fs::read_to_string(&del_ours).unwrap(),
        "feature-modified\n"
    );
    assert!(!del_theirs.exists());
    let _ = remove_repo(&dir);
}

#[test]
fn rollback_spares_a_file_where_a_folder_belongs() {
    let Some(git) = real_git() else {
        return;
    };
    let dir = crate::test_util::scratch("git-rollback-in-the-way");
    let root = std::fs::canonicalize(&dir).unwrap();
    init_repo(&root);
    set_identity(&root, "t", "t@t");
    fixtures::append_config(&root, "[core]\n\tautocrlf = false\n");
    let run = |args: &[&str]| {
        let done = fixture_command(&root).args(args).output().unwrap();
        assert!(done.status.success(), "{args:?}");
    };
    let folder = root.join("foo");
    let file = folder.join("bar");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(&file, "tracked\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-qm", "init"]);
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "precious\n").unwrap();
    std::fs::write(root.join(".git/info/exclude"), "/foo\n").unwrap();

    let restored = std::slice::from_ref(&file);
    assert!(git.rollback(&root, restored, &[]).is_err());
    assert!(git.discard_unstaged(&root, restored).is_err());
    assert_eq!(std::fs::read_to_string(&folder).unwrap(), "precious\n");

    run(&["add", "-f", "foo"]);
    git.rollback(&root, &[folder.clone(), file.clone()], &[])
        .unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "tracked\n");

    let _ = remove_repo(&root);
}
