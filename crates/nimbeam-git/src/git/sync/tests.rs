//! `sync` 的测试：本地改写已推送的提交后以本地版本推送；上游有其他人推送的提交时先拉取再推送；
//! 拉取、变基拉取、同步时未提交的更改的去向。

use super::super::tests::fixtures::{
    Template, copy_template, fixture_command, init_repo, remove_repo,
};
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

fn cloned(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    cloned_with(name, false)
}

fn three_lines(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    cloned_with(name, true)
}

fn cloned_with(name: &str, three_lines: bool) -> (PathBuf, PathBuf, PathBuf) {
    let dir = crate::test_util::scratch(name);
    copy_sync(&dir, three_lines);
    (dir.clone(), dir.join("work"), dir.join("remote"))
}

fn copy_sync(root: &Path, three_lines: bool) {
    copy_template(root, Template::Sync(three_lines), |dir| {
        let remote = dir.join("remote");
        let work = dir.join("work");
        if three_lines {
            copy_sync(dir, false);
            std::fs::write(work.join("a.txt"), "one\ntwo\nthree\n").unwrap();
            sh(&work, &["commit", "-q", "-am", "three lines"]);
            sh(&work, &["push", "-q"]);
        } else {
            std::fs::create_dir(&remote).unwrap();
            std::fs::create_dir(&work).unwrap();
            init_bare(&remote);
            init_repo(&work);
            std::fs::write(work.join("a.txt"), "one\n").unwrap();
            sh(&work, &["add", "."]);
            sh(&work, &["commit", "-q", "-m", "one"]);
            sh(
                &work,
                &["remote", "add", "origin", remote.to_str().unwrap()],
            );
            sh(&work, &["push", "-q", "-u", "origin", "main"]);
        }
    });
    set_origin(&root.join("work"), &root.join("remote"));
}

fn init_bare(root: &Path) {
    copy_template(root, Template::Bare, |dir| {
        sh(dir, &["init", "-q", "--bare", "-b", "main"]);
        sh(dir, &["config", "receive.autoGc", "false"]);
    });
}

fn set_origin(work: &Path, remote: &Path) {
    let value = remote
        .to_str()
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', r#"\""#)
        .replace('\n', "\\n")
        .replace('\t', "\\t");
    let config = work.join(".git/config");
    let original = std::fs::read_to_string(&config).unwrap();
    let mut updated = String::new();
    for line in original.lines() {
        if line.trim_start().starts_with("url = ") {
            updated.push_str(&format!("\turl = \"{value}\"\n"));
        } else {
            updated.push_str(line);
            updated.push('\n');
        }
    }
    std::fs::write(config, updated).unwrap();
}

fn initial_peer(name: &str, remote: &Path, three_lines: bool) -> PathBuf {
    let peer = crate::test_util::scratch(name);
    copy_template(&peer, Template::SyncPeer(three_lines), |dir| {
        sh(dir, &["clone", "-q", remote.to_str().unwrap(), "."]);
    });
    set_origin(&peer, remote);
    peer
}

fn push_from_peer(name: &str, remote: &Path, file: &str, text: &str) {
    let peer = initial_peer(name, remote, true);
    push_peer(&peer, file, text);
    let _ = remove_repo(&peer);
}

fn push_from_updated_peer(name: &str, remote: &Path, file: &str, text: &str) {
    let peer = crate::test_util::scratch(name);
    sh(&peer, &["clone", "-q", remote.to_str().unwrap(), "."]);
    push_peer(&peer, file, text);
    let _ = remove_repo(&peer);
}

fn push_peer(peer: &Path, file: &str, text: &str) {
    std::fs::write(peer.join(file), text).unwrap();
    sh(peer, &["add", "."]);
    sh(peer, &["commit", "-q", "-m", "theirs"]);
    sh(peer, &["push", "-q"]);
}

#[test]
fn commits_pushed_by_others_are_pulled_before_pushing() {
    let Some(git) = real_git() else {
        return;
    };
    let (dir, work, remote) = cloned("sync-others");
    let other = initial_peer("sync-others-peer", &remote, false);
    std::fs::write(other.join("b.txt"), "theirs\n").unwrap();
    sh(&other, &["add", "."]);
    sh(&other, &["commit", "-q", "-m", "theirs"]);
    sh(&other, &["push", "-q"]);
    std::fs::write(work.join("c.txt"), "ours\n").unwrap();
    sh(&work, &["add", "."]);
    sh(&work, &["commit", "-q", "-m", "ours"]);

    git.sync(&work, false, None).unwrap();
    let subjects = sh(&remote, &["log", "--format=%s", "main"]);
    assert!(
        subjects.contains("theirs") && subjects.contains("ours"),
        "{subjects}"
    );
    assert_eq!(
        sh(&work, &["rev-parse", "HEAD"]),
        sh(&remote, &["rev-parse", "main"])
    );
    let _ = remove_repo(&other);
    let _ = remove_repo(&dir);
}

#[test]
fn a_differently_named_upstream_is_pushed_to_explicitly() {
    let config = |lines: &[(&str, &str)]| {
        lines
            .iter()
            .map(|(k, v)| format!("{k}\n{v}\0"))
            .collect::<String>()
    };
    let tracking = [
        ("branch.pr/316.remote", "fork"),
        ("branch.pr/316.merge", "refs/heads/feat/x"),
        ("branch.main.remote", "origin"),
    ];
    assert_eq!(
        upstream_target(&config(&tracking), "pr/316"),
        Some(("fork".to_owned(), "refs/heads/feat/x".to_owned()))
    );
    assert_eq!(upstream_target(&config(&tracking), "main"), None);
    let local = [("branch.a.remote", "."), ("branch.a.merge", "refs/heads/b")];
    assert_eq!(upstream_target(&config(&local), "a"), None);
    let option = [
        ("branch.a.remote", "-x"),
        ("branch.a.merge", "refs/heads/b"),
    ];
    assert_eq!(upstream_target(&config(&option), "a"), None);
    for (extra, expected) in [
        (("push.default", "upstream"), false),
        (("remote.pushdefault", "mine"), false),
        (("branch.pr/316.pushremote", "mine"), false),
        (("remote.pushdefault", "fork"), true),
    ] {
        let lines = [tracking[0], tracking[1], extra];
        let found = upstream_target(&config(&lines), "pr/316");
        assert_eq!(found.is_some(), expected, "{extra:?}");
    }

    let Some(git) = real_git() else {
        return;
    };
    let (dir, work, remote) = cloned("push-renamed");
    sh(
        &work,
        &["switch", "-q", "-c", "pr/1", "--track", "origin/main"],
    );
    std::fs::write(work.join("b.txt"), "two\n").unwrap();
    sh(&work, &["add", "."]);
    sh(&work, &["commit", "-q", "-m", "two"]);
    git.push(&work, true).unwrap();
    assert_eq!(
        sh(&remote, &["rev-parse", "main"]),
        sh(&work, &["rev-parse", "HEAD"])
    );
    assert_eq!(sh(&remote, &["branch", "--list", "pr/1"]), "");

    push_from_updated_peer("push-renamed-peer", &remote, "c.txt", "three\n");
    std::fs::write(work.join("d.txt"), "four\n").unwrap();
    sh(&work, &["add", "."]);
    sh(&work, &["commit", "-q", "-m", "four"]);
    assert!(matches!(
        git.sync(&work, false, Some(false)).unwrap(),
        Synced::Done(_)
    ));
    assert_eq!(
        sh(&remote, &["rev-parse", "main"]),
        sh(&work, &["rev-parse", "HEAD"])
    );

    let mine = crate::test_util::scratch("push-renamed-mine");
    init_bare(&mine);
    sh(&work, &["remote", "add", "mine", mine.to_str().unwrap()]);
    sh(&work, &["config", "remote.pushDefault", "mine"]);
    std::fs::write(work.join("e.txt"), "five\n").unwrap();
    sh(&work, &["add", "."]);
    sh(&work, &["commit", "-q", "-m", "five"]);
    let before = sh(&remote, &["rev-parse", "main"]);
    git.push(&work, true).unwrap();
    assert_eq!(sh(&remote, &["rev-parse", "main"]), before);
    assert_eq!(
        sh(&mine, &["rev-parse", "pr/1"]),
        sh(&work, &["rev-parse", "HEAD"])
    );
    let _ = remove_repo(&mine);
    let _ = remove_repo(&dir);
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

    let config = |extra: (&str, &str)| {
        [
            ("branch.main.remote", "origin"),
            ("branch.main.merge", "refs/heads/main"),
            extra,
        ]
        .map(|(k, v)| format!("{k}\n{v}\0"))
        .concat()
    };
    let review = config(("remote.origin.push", "HEAD:refs/for/main")) + "push.default\ncurrent\0";
    assert!(upstream_target(&review, "main").is_some());
    let other = config(("remote.fork.push", "HEAD:refs/for/main"));
    assert_eq!(upstream_target(&other, "main"), None);
}

#[test]
fn force_push_checks_the_previewed_tip_even_after_fetch() {
    let Some(git) = real_git() else {
        return;
    };
    let (dir, work, remote) = three_lines("push-lease");
    let target = Outgoing::To {
        remote: "origin",
        branch: "main",
    };
    let preview = || {
        git.outgoing(&work, target, "HEAD", 1)
            .unwrap()
            .expected
            .unwrap()
    };
    let before = preview();
    push_from_peer("push-lease-peer", &remote, "peer.txt", "theirs");
    sh(&work, &["fetch", "origin"]);
    let after = preview();
    let push = |oid: &str| git.push_to(&work, ("HEAD", "origin", "main"), false, false, Some(oid));
    assert!(push(&before).is_err());
    assert_eq!(sh(&remote, &["rev-parse", "main"]), after);
    push(&after).unwrap();
    assert_eq!(sh(&remote, &["rev-parse", "main"]), before);
    let _ = remove_repo(&dir);
}

#[test]
fn review_refs_are_pushed_without_touching_branches() {
    let Some(git) = real_git() else {
        return;
    };
    let (dir, work, remote) = cloned("push-review");
    sh(&work, &["commit", "-q", "--allow-empty", "-m", "two"]);
    git.push_to(&work, ("HEAD", "origin", "refs/for/dev"), false, true, None)
        .unwrap();
    let target = git.push_destination(&work, None);
    assert_eq!(target, Some(("origin".into(), "main".into())));

    sh(
        &work,
        &["config", "remote.origin.push", "refs/heads/*:refs/for/*"],
    );
    sh(&work, &["branch", "other"]);
    let target = git.push_destination(&work, None);
    assert_eq!(target, Some(("origin".into(), "refs/for/main".into())));
    git.push(&work, true).unwrap();
    sh(&work, &["switch", "-q", "-c", "fix"]);
    sh(&work, &["commit", "-q", "--allow-empty", "-m", "fix"]);
    git.push(&work, false).unwrap();

    let refs = sh(&remote, &["for-each-ref", "--format=%(refname)"]);
    assert_eq!(
        refs,
        "refs/for/dev\nrefs/for/fix\nrefs/for/main\nrefs/heads/main"
    );
    let upstream = fixture_command(&work)
        .args(["rev-parse", "--abbrev-ref", "@{upstream}"])
        .output()
        .unwrap();
    assert!(!upstream.status.success());
    let _ = remove_repo(&dir);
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
fn other_branches_are_pulled_and_pushed_without_a_checkout() {
    let Some(git) = real_git() else {
        return;
    };
    let (dir, work, remote) = cloned("other-branches");
    sh(&work, &["branch", "side"]);
    sh(&work, &["push", "-q", "-u", "origin", "side"]);
    sh(&work, &["commit", "-q", "--allow-empty", "-m", "two"]);
    sh(&work, &["push", "-q", "origin", "HEAD:side"]);
    git.fast_forward(&work, "side").unwrap();
    let head = || sh(&work, &["rev-parse", "HEAD"]);
    assert_eq!(sh(&work, &["rev-parse", "side"]), head());

    sh(&work, &["commit", "-q", "--allow-empty", "-m", "three"]);
    sh(&work, &["branch", "-f", "side", "HEAD"]);
    git.push_branch(&work, "side", false).unwrap();
    assert_eq!(sh(&remote, &["rev-parse", "side"]), head());

    sh(&work, &["branch", "fresh"]);
    git.push_branch(&work, "fresh", true).unwrap();
    assert_eq!(sh(&remote, &["rev-parse", "fresh"]), head());
    let merge = sh(&work, &["config", "branch.fresh.merge"]);
    assert_eq!(merge, "refs/heads/fresh");

    let local = head();
    sh(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    sh(&work, &["commit", "-q", "--allow-empty", "-m", "elsewhere"]);
    sh(&work, &["push", "-q", "-f", "origin", "HEAD:side"]);
    assert!(git.fast_forward(&work, "side").is_err());
    assert_eq!(sh(&work, &["rev-parse", "side"]), local);
    let _ = remove_repo(&dir);
}
