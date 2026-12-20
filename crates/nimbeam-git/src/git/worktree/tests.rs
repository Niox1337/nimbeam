//! 工作树的测试：解析 `worktree list` 的输出、移除前的检查结果。

use super::super::tests::fixtures::{init_repo, remove_repo};
use super::*;

#[test]
fn checks_worktrees_before_removing() {
    let Some(git) = super::super::tests::real_git() else {
        return;
    };
    let dir = crate::test_util::scratch("worktree-check");
    let main = dir.join("repo");
    std::fs::create_dir_all(&main).unwrap();
    let sh = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&main)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    init_repo(&main);
    std::fs::write(main.join("README"), "hi").unwrap();
    sh(&["add", "."]);
    sh(&["commit", "-q", "-m", "first"]);

    let linked = dir.join("repo.worktrees").join("feat");
    sh(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "feat",
        linked.to_str().unwrap(),
    ]);
    let cancel = Cancel::default();
    let list = git.worktrees(&main, &cancel).unwrap();
    std::fs::write(linked.join("README"), "changed").unwrap();
    std::fs::write(linked.join("new.txt"), "x").unwrap();
    let check = git.check_worktree(&main, &list[1], &cancel).unwrap();
    assert_eq!(
        check,
        WorktreeCheck {
            changed: 1,
            untracked: 1,
            merged: true,
            unreachable: 0,
        }
    );
    let commit = |dir: &Path| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(["commit", "-q", "--allow-empty", "-m", "x"])
            .status()
            .unwrap()
            .success();
        assert!(ok);
    };
    let detached = dir.join("repo.worktrees").join("detached");
    sh(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        detached.to_str().unwrap(),
    ]);
    commit(&detached);
    commit(&detached);
    let list = git.worktrees(&main, &cancel).unwrap();
    let i = list.iter().position(|w| w.branch().is_none()).unwrap();
    assert_eq!(
        git.check_worktree(&main, &list[i], &cancel)
            .unwrap()
            .unreachable,
        2
    );
    sh(&["remote", "add", "origin", main.to_str().unwrap()]);
    sh(&["update-ref", "refs/remotes/origin/feat", "HEAD"]);
    sh(&["branch", "--set-upstream-to=origin/feat", "feat"]);
    commit(&linked);
    sh(&["merge", "-q", "--ff-only", "feat"]);
    let list = git.worktrees(&main, &cancel).unwrap();
    let i = list
        .iter()
        .position(|w| w.branch() == Some("feat"))
        .unwrap();
    assert!(!git.check_worktree(&main, &list[i], &cancel).unwrap().merged);

    sh(&["update-ref", "-d", "refs/remotes/origin/feat"]);
    let list = git.worktrees(&main, &cancel).unwrap();
    let i = list
        .iter()
        .position(|w| w.branch() == Some("feat"))
        .unwrap();
    assert!(git.check_worktree(&main, &list[i], &cancel).unwrap().merged);
    commit(&linked);
    assert!(!git.check_worktree(&main, &list[i], &cancel).unwrap().merged);
    let _ = remove_repo(&dir);
}
