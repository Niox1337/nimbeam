//! `sync` 的测试：分支推送到哪里，以及发布新分支。

use super::super::tests::fixtures::{fixture_command, init_repo, remove_repo};
use super::super::tests::real_git;
use super::*;

fn sh(dir: &Path, args: &[&str]) -> String {
    let output = fixture_command(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn a_push_refspec_maps_only_the_current_branch() {
    let map = |specs: &[&str], branch| refspec_target(specs.iter().copied(), branch);
    let specs = ["+refs/heads/dev:refs/for/dev", "HEAD:refs/for/main"];
    assert_eq!(map(&specs, "x").as_deref(), Some("refs/for/main"));
    assert_eq!(map(&specs, "dev").as_deref(), Some("refs/for/dev"));
    let glob = ["refs/heads/*:refs/for/*"];
    assert_eq!(map(&glob, "feat/x").as_deref(), Some("refs/for/feat/x"));
    let none = ["refs/heads/main", "^refs/heads/main", ":refs/for/main"];
    assert_eq!(map(&none, "main"), None);
}

#[test]
fn another_branch_is_pushed_where_its_checkout_would_push() {
    let target = |extra: &[(&str, &str)]| {
        let lines = [
            ("branch.pr.remote", "fork"),
            ("branch.pr.merge", "refs/heads/feat"),
        ];
        let config = (lines.iter().chain(extra))
            .map(|(k, v)| format!("{k}\n{v}\0"))
            .collect::<String>();
        SyncConfig::parse(&config, "pr").branch_target("pr")
    };
    let to = |remote: &str, target: &str| Some((remote.to_owned(), target.to_owned()));
    assert_eq!(target(&[]), to("fork", "refs/heads/feat"));
    assert_eq!(
        target(&[("push.default", "current")]),
        to("fork", "refs/heads/pr")
    );
    assert_eq!(target(&[("push.default", "nothing")]), None);
    let mine = ("branch.pr.pushremote", "mine");
    assert_eq!(target(&[mine]), to("mine", "refs/heads/pr"));
    let review = ("remote.fork.push", "refs/heads/*:refs/for/*");
    assert_eq!(target(&[review]), to("fork", "refs/for/pr"));
    assert_eq!(SyncConfig::parse("", "pr").branch_target("pr"), None);
}

#[test]
fn a_branch_is_published_and_pushed_without_a_checkout() {
    let Some(git) = real_git() else {
        return;
    };
    let dir = crate::test_util::scratch("push-branch");
    let (work, remote) = (dir.join("work"), dir.join("remote"));
    std::fs::create_dir(&work).unwrap();
    std::fs::create_dir(&remote).unwrap();
    sh(&remote, &["init", "-q", "--bare", "-b", "main"]);
    init_repo(&work);
    sh(&work, &["commit", "-q", "--allow-empty", "-m", "one"]);
    sh(
        &work,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    sh(&work, &["branch", "side"]);
    let head = || sh(&work, &["rev-parse", "HEAD"]);
    git.push_branch(&work, "side", true).unwrap();
    assert_eq!(sh(&remote, &["rev-parse", "side"]), head());
    let merge = sh(&work, &["config", "branch.side.merge"]);
    assert_eq!(merge, "refs/heads/side");

    sh(&work, &["commit", "-q", "--allow-empty", "-m", "two"]);
    sh(&work, &["branch", "-f", "side", "HEAD"]);
    git.push_branch(&work, "side", false).unwrap();
    assert_eq!(sh(&remote, &["rev-parse", "side"]), head());
    let _ = remove_repo(&dir);
}
