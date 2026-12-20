//! `git` 模块的测试：解析各条命令的输出、在真实仓库里提交与回滚、只提交一部分、信任检查。

use super::*;
use fixtures::{fixture_command, init_repo, remove_repo, set_identity};

mod commit;
mod discover;
pub(super) mod fixtures;
mod pathspec;

fn root() -> PathBuf {
    PathBuf::from("/repo")
}

#[test]
fn parses_branch_and_every_kind_of_entry() {
    let output = [
        "# branch.oid 1234567890abcdef",
        "# branch.head main",
        "# branch.upstream origin/main",
        "# branch.ab +2 -1",
        "1 .M N... 100644 100644 100644 aaa bbb src/main.rs",
        "1 A. N... 000000 100644 100644 000 bbb new file.rs",
        "2 R. N... 100644 100644 100644 aaa aaa R100 src/new.rs",
        "src/old.rs",
        "2 C. N... 100644 100644 100644 aaa aaa C97 copy.rs",
        "src/main.rs",
        "u UU N... 100644 100644 100644 100644 a b c conflict.rs",
        "1 .M SC.. 160000 160000 160000 aaa bbb vendor/sub",
        "u UU SC.. 160000 160000 160000 160000 a b c vendor/conflict-sub",
        "? notes/",
        "? todo.txt",
        "! target/",
        "! src/cache.tmp",
        "",
    ]
    .join("\0");
    let status = parse_status(output.as_bytes(), &root()).unwrap();
    assert_eq!(status.head, Some(Head::Branch("main".into())));
    assert_eq!((status.ahead, status.behind), (2, 1));
    let shown: Vec<_> = status
        .entries
        .iter()
        .map(|e| (e.path.clone(), e.staged, e.unstaged))
        .collect();
    assert_eq!(
        shown,
        [
            (root().join("src/main.rs"), None, Some(Change::Modified)),
            (root().join("new file.rs"), Some(Change::Added), None),
            (root().join("src/new.rs"), Some(Change::Renamed), None),
            (root().join("copy.rs"), Some(Change::Added), None),
            (root().join("conflict.rs"), None, Some(Change::Conflicted)),
            (root().join("vendor/sub"), None, Some(Change::Modified)),
            (
                root().join("vendor/conflict-sub"),
                None,
                Some(Change::Conflicted)
            ),
            (root().join("notes"), None, Some(Change::Untracked)),
            (root().join("todo.txt"), None, Some(Change::Untracked)),
        ]
    );
    assert_eq!(status.entries[2].from, Some(root().join("src/old.rs")));
    assert_eq!(status.entries[3].from, None);
    let dirs: Vec<bool> = status.entries.iter().map(|e| e.is_dir).collect();
    assert_eq!(
        dirs,
        [false, false, false, false, false, false, false, true, false]
    );
    let submodules: Vec<bool> = status.entries.iter().map(|e| e.is_submodule).collect();
    assert_eq!(
        submodules,
        [false, false, false, false, false, true, true, false, false]
    );
    assert_eq!(
        status.ignored,
        [root().join("target"), root().join("src/cache.tmp")]
    );
}

#[test]
fn an_upstream_that_no_longer_exists_counts_as_none() {
    let output = "refs/heads/gone\0 \0origin/gone\0a\nrefs/heads/kept\0 \0origin/kept\0b\n\
                  refs/heads/local\0 \0kept\0c\nrefs/heads/origin/kept\0 \0remotes/origin/kept\0d\n\
                  refs/remotes/origin/kept\0 \0\0b\n";
    let branches = parse_branches(output);
    let upstream = |name: &str| {
        let branch = branches.iter().find(|b| b.name == name).unwrap();
        branch.upstream.as_deref()
    };
    assert_eq!(upstream("gone"), None);
    assert!(branches.iter().any(|b| b.name == "gone" && b.gone));
    assert!(branches.iter().all(|b| b.name == "gone" || !b.gone));
    assert_eq!(upstream("kept"), Some("origin/kept"));
    assert_eq!(upstream("local"), Some("kept"));
    assert_eq!(upstream("origin/kept"), Some("remotes/origin/kept"));
}

pub(super) fn real_git() -> Option<Git> {
    static GIT: std::sync::OnceLock<Option<Git>> = std::sync::OnceLock::new();
    let mut git = GIT.get_or_init(|| real_git_with(None)).clone()?;
    git.trust = Arc::default();
    Some(git)
}

pub(super) fn real_git_with(program: Option<&str>) -> Option<Git> {
    let mut vars: Vec<_> = std::env::vars_os().collect();
    for (k, v) in [
        ("GIT_AUTHOR_NAME", "t"),
        ("GIT_AUTHOR_EMAIL", "t@t"),
        ("GIT_COMMITTER_NAME", "t"),
        ("GIT_COMMITTER_EMAIL", "t@t"),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "commit.gpgsign"),
        ("GIT_CONFIG_VALUE_0", "false"),
    ] {
        vars.push((k.into(), v.into()));
    }
    Git::find_with(&Shell::with_vars(vars), program).ok()
}

pub(super) fn git_with_shell(shell: Shell) -> Option<Git> {
    let mut git = real_git()?;
    git.shell = shell;
    Some(git)
}

#[test]
fn risks_only_count_repository_settings_that_run_commands() {
    let out = b"global\0core.pager\nless\0local\0core.fsmonitor\ntrue\0local\0user.name\nt\0\
local\0filter.a.b.smudge\ncat\0worktree\0core.hookspath\n.husky\0local\0diff.x.textconv\nsh\0";
    let risks = parse_risks(out, Path::new("/r"), None, None);
    assert_eq!(
        risks.items,
        [
            "filter.a.b.smudge = cat",
            "core.hookspath = .husky",
            "diff.x.textconv = sh"
        ]
    );
    assert_eq!(risks.filters, ["a.b"]);
    assert!(
        parse_risks(
            b"local\0core.fsmonitor\nfalse\0",
            Path::new("/r"),
            None,
            None
        )
        .is_empty()
    );
    assert_ne!(
        parse_risks(
            b"local\0core.fsmonitor\nsh x\0",
            Path::new("/r"),
            None,
            None
        )
        .fingerprint,
        parse_risks(
            b"local\0core.fsmonitor\nsh y\0",
            Path::new("/r"),
            None,
            None
        )
        .fingerprint,
    );
}

#[cfg(unix)]
#[test]
fn status_through_a_wrapper_leaves_the_index_untouched() {
    let Some(mut git) = real_git() else { return };
    let root = crate::test_util::scratch("status-index");
    init_repo(&root);
    let file = root.join("added");
    std::fs::write(&file, "contents").unwrap();
    git.stage(&root, std::slice::from_ref(&file)).unwrap();
    let index = root.join(".git/index");
    let before = std::fs::read(&index).unwrap();
    std::fs::File::open(&file)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    git.program = root.join(".git/wrapper");
    crate::test_util::write_script(
        &git.program,
        "#!/bin/sh\nunset GIT_OPTIONAL_LOCKS\nexec git \"$@\"\n",
    );
    let status = git.status(&root, &Cancel::default()).unwrap();
    assert_eq!(status.entries[0].staged, Some(Change::Added));
    assert_eq!(std::fs::read(index).unwrap(), before);
    let _ = remove_repo(&root);
}

#[test]
fn reading_scopes_one_by_one_finds_the_same_risks() {
    let shell = Shell::with_vars(std::env::vars_os().collect());
    let Some(git) = git_with_shell(shell) else {
        return;
    };
    let dir = crate::test_util::scratch("trust-scopes");
    let root = std::fs::canonicalize(&dir).unwrap();
    let sh = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    init_repo(&root);
    sh(&["config", "core.fsmonitor", "sh -c true"]);
    sh(&["config", "core.hooksPath", "tools/hooks"]);
    std::fs::write(root.join(".git/extra"), "[filter \"x\"]\n\tclean = cat\n").unwrap();
    sh(&["config", "include.path", "extra"]);

    let mut command = git.at(&root);
    command.args(["config", "--list", "--show-scope", "-z"]);
    let scoped = git
        .run(&mut command, SHOW_TIMEOUT, &Cancel::default())
        .unwrap();
    let by_scope = git.config_by_scope(&root, &Cancel::default()).unwrap();
    let risks = |out: &[u8]| parse_risks(out, &root, None, None);
    let (expected, found) = (risks(&scoped), risks(&by_scope));
    assert!(
        found.items.contains(&"filter.x.clean = cat".to_owned()),
        "{found:?}"
    );
    assert_eq!(found, expected);

    #[cfg(unix)]
    {
        let fake = dir.join("old-git");
        let body = "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = --show-scope ]; then\n    \
                    echo \"error: unknown option \\`show-scope'\" >&2; exit 129\n  fi\ndone\n\
                    exec git \"$@\"\n";
        crate::test_util::write_script(&fake, body);
        let old = Git::find_with(&git.shell, Some(&fake.to_string_lossy())).unwrap();
        let inspected = old.inspect(&root).unwrap();
        assert_eq!(inspected.items, expected.items);
        assert_eq!(inspected.fingerprint, expected.fingerprint);
    }

    let _ = remove_repo(&dir);
}

#[test]
fn trust_expires_when_config_or_an_included_file_changes() {
    let Some(git) = real_git() else {
        return;
    };
    let root = crate::test_util::scratch("trust-refresh");
    init_repo(&root);
    let config = root.join(".git/config");
    let extra = root.join(".git/extra");
    let first = "[diff]\nexternal = first\n";
    let other = "[diff]\nexternal = other\n";
    let check = |path: &Path| {
        std::fs::write(path, first).unwrap();
        git.trust(&root, git.inspect(&root).unwrap().fingerprint);
        std::fs::write(path, other).unwrap();
        git.status(&root, &Cancel::default()).unwrap();
        assert!(
            git.untrusted(&root)
                .unwrap()
                .items
                .contains(&"diff.external = other".to_owned())
        );
    };
    check(&config);
    std::fs::write(&config, "[include]\npath = extra\n").unwrap();
    check(&extra);
    let _ = remove_repo(&root);
}

#[cfg(unix)]
#[test]
fn risks_follow_the_configured_hooks_path() {
    use std::os::unix::fs::PermissionsExt;
    let root = crate::test_util::scratch("hooks-path");
    let (custom, default) = (root.join(".husky"), root.join(".git/hooks"));
    let hook = |dir: &Path, body: &str| {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("pre-commit");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    hook(&custom, "a");
    hook(&default, "x");
    for name in ["pre-push.bak-lfs", "pre-commit.sample"] {
        let path = custom.join(name);
        std::fs::write(&path, "b").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let local = b"local\0core.hookspath\n.husky/\0";
    let home = root.join("home");
    let risks = |out: &[u8]| parse_risks(out, &root, Some(&default), Some(&home));

    let before = risks(local);
    assert_eq!(
        before.items,
        ["core.hookspath = .husky/", ".husky/pre-commit"]
    );
    hook(&custom, "b");
    assert_ne!(risks(local).fingerprint, before.fingerprint);
    let after = risks(local).fingerprint;
    hook(&default, "y");
    assert_eq!(risks(local).fingerprint, after);
    hook(&home.join("hooks"), "h");
    let tilde = risks(b"local\0core.hookspath\n~/hooks\0");
    assert_eq!(
        tilde.items,
        ["core.hookspath = ~/hooks", "~/hooks/pre-commit"]
    );
    let global = format!("global\0core.hookspath\n{}\0", custom.display());
    assert!(risks(global.as_bytes()).is_empty());

    let _ = remove_repo(&root);
}

#[test]
fn untrusted_repository_commands_do_not_run() {
    let shell = Shell::with_vars(std::env::vars_os().collect());
    let Some(git) = git_with_shell(shell) else {
        return;
    };
    let dir = crate::test_util::scratch("trust");
    let root = std::fs::canonicalize(&dir).unwrap();
    let sh = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    init_repo(&root);
    set_identity(&root, "t", "t@t");
    std::fs::write(root.join(".gitattributes"), "*.t filter=x\n").unwrap();
    std::fs::write(root.join("a.t"), "hi\n").unwrap();
    sh(&["add", "."]);
    sh(&["commit", "-q", "-m", "a"]);
    let marker = root.join("ran");
    let touch = format!("touch '{}'; cat", marker.display());
    sh(&["config", "filter.x.smudge", &touch]);
    sh(&["config", "filter.x.clean", &touch]);
    sh(&[
        "config",
        "core.fsmonitor",
        &format!("touch '{}'; false", marker.display()),
    ]);
    std::fs::write(root.join("a.t"), "changed\n").unwrap();

    let cancel = Cancel::default();
    git.status(&root, &cancel).unwrap();
    assert_eq!(
        git.head_content(&root, &root.join("a.t"), &cancel)
            .unwrap()
            .as_deref(),
        Some(&b"hi\n"[..])
    );
    assert!(!marker.exists());
    let risks = git.untrusted(&root).expect("should be untrusted");
    assert_eq!(risks.filters, ["x"]);
    let refused = git.commit(&root, "m", false);
    assert!(refused.unwrap_err().contains("Trust the repository first"));
    assert!(git.operate(&root, &["switch", "-c", "b"]).is_err());

    git.trust(&root, risks.fingerprint);
    assert!(git.untrusted(&root).is_none());
    git.head_content(&root, &root.join("a.t"), &cancel).unwrap();
    assert!(marker.exists());

    let hook = root.join(".git/hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    git.status(&root, &cancel).unwrap();
    assert!(
        git.untrusted(&root)
            .is_some_and(|r| r.items.contains(&"hooks/pre-commit".to_owned()))
    );

    git.trust_all(true);
    assert!(git.untrusted(&root).is_none() && git.known_untrusted(&root).is_none());
    git.trust_all(false);
    assert!(git.known_untrusted(&root).is_some());

    let _ = remove_repo(&dir);
}

#[cfg(unix)]
#[test]
fn reading_runs_no_signature_program() {
    let shell = Shell::with_vars(std::env::vars_os().collect());
    let Some(git) = git_with_shell(shell) else {
        return;
    };
    let dir = crate::test_util::scratch("trust-read");
    let root = std::fs::canonicalize(&dir).unwrap();
    let sh = |args: &[&str], stdin: &str| {
        use std::io::Write;
        let mut command = fixture_command(&root);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    init_repo(&root);
    set_identity(&root, "t", "t@t");
    std::fs::write(root.join("a.t"), "hi\n").unwrap();
    sh(&["add", "."], "");
    sh(&["commit", "-q", "-m", "a"], "");
    let tree = sh(&["rev-parse", "HEAD^{tree}"], "");
    let signed = format!(
        "tree {tree}\nauthor t <t@t> 1700000000 +0000\ncommitter t <t@t> 1700000000 +0000\n\
         gpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n\nsigned\n"
    );
    let oid = sh(&["hash-object", "-t", "commit", "-w", "--stdin"], &signed);
    let marker = root.join("ran");
    let script = root.join("run.sh");
    let body = format!("#!/bin/sh\ntouch '{}'\ncat\n", marker.display());
    crate::test_util::write_script(&script, &body);
    let script = script.to_str().unwrap();
    sh(&["config", "log.showSignature", "true"], "");
    sh(&["config", "gpg.program", script], "");

    let cancel = Cancel::default();
    assert_eq!(git.commit_message(&root, &oid, &cancel).unwrap(), "signed");
    assert!(!marker.exists());

    let _ = remove_repo(&dir);
}

#[test]
fn push_skips_remotes_that_look_like_options() {
    let shell = Shell::with_vars(std::env::vars_os().collect());
    let Some(git) = git_with_shell(shell) else {
        return;
    };
    let dir = crate::test_util::scratch("push-remote");
    let root = std::fs::canonicalize(&dir).unwrap();
    let sh = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    init_repo(&root);
    set_identity(&root, "t", "t@t");
    sh(&["commit", "-q", "--allow-empty", "-m", "a"]);
    let marker = root.join("ran");
    let remote = format!("--receive-pack=touch '{}';", marker.display());
    sh(&["config", &format!("remote.{remote}.url"), "."]);

    assert!(git.untrusted(&root).is_none());
    assert!(git.push(&root, false).is_err());
    assert!(!marker.exists());

    let _ = remove_repo(&dir);
}

#[test]
fn inherited_repository_variables_do_not_redirect_git() {
    let dir = crate::test_util::scratch("git-inherited-env");
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    vars.extend([
        ("GIT_INDEX_FILE".into(), dir.join(".git/index.lock").into()),
        ("GIT_DIR".into(), dir.join("elsewhere").into()),
        ("GIT_WORK_TREE".into(), dir.join("elsewhere").into()),
        ("GIT_CONFIG_COUNT".into(), "1".into()),
        ("GIT_CONFIG_KEY_0".into(), "commit.gpgsign".into()),
        ("GIT_CONFIG_VALUE_0".into(), "false".into()),
    ]);
    let Some(git) = git_with_shell(Shell::with_vars(vars)) else {
        return;
    };
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let sh = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(ok, "git {args:?}");
    };
    init_repo(&dir);
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(dir.join("README.md"), "# x\n").unwrap();
    sh(&["add", "."]);
    sh(&["commit", "-q", "-m", "first"]);

    let status = git.status(&dir, &Cancel::default()).unwrap();
    assert_eq!(status.entries, []);
    assert_eq!(status.head, Some(Head::Branch("main".into())));
    let _ = remove_repo(&dir);
}

#[test]
fn staging_records_edits_and_deletions_literally() {
    let Some(git) = real_git() else {
        return;
    };
    let dir = crate::test_util::scratch("git-stage");
    let sh = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(ok, "git {args:?}");
    };
    init_repo(&dir);
    for name in ["app/[slug]/page.tsx", "app/s/page.tsx", "gone.txt"] {
        std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
        std::fs::write(dir.join(name), "a\n").unwrap();
    }
    sh(&["add", "."]);
    sh(&["commit", "-q", "-m", "first"]);
    std::fs::write(dir.join("app/[slug]/page.tsx"), "b\n").unwrap();
    std::fs::write(dir.join("app/s/page.tsx"), "b\n").unwrap();
    std::fs::remove_file(dir.join("gone.txt")).unwrap();

    let paths = [
        dir.join("app").join("[slug]").join("page.tsx"),
        dir.join("gone.txt"),
    ];
    git.stage(&dir, &paths).unwrap();
    let status = git.status(&dir, &Cancel::default()).unwrap();
    let staged = |name: &str| {
        let entry = status.entries.iter().find(|e| e.path == dir.join(name));
        entry.and_then(|e| e.staged)
    };
    assert_eq!(staged("app/[slug]/page.tsx"), Some(Change::Modified));
    assert_eq!(staged("gone.txt"), Some(Change::Deleted));
    assert_eq!(staged("app/s/page.tsx"), None);
    let _ = remove_repo(&dir);
}

#[cfg(unix)]
#[test]
fn paths_given_to_git_keep_their_bytes() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let root = Path::new("/repo");
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9.txt");
    let path = root.join("dir").join(name);
    assert_eq!(
        slash_path(root, &path).unwrap().into_vec(),
        b"dir/caf\xe9.txt"
    );
    let arg = joined_arg(&[OsStr::new("HEAD:"), &slash_path(root, &path).unwrap()]);
    assert_eq!(arg.into_vec(), b"HEAD:dir/caf\xe9.txt");
    assert!(slash_path(root, Path::new("/elsewhere/a")).is_err());
}

#[test]
fn undoing_a_commit_keeps_its_changes_staged() {
    let Some(git) = real_git() else {
        return;
    };
    let dir = crate::test_util::scratch("git-undo-commit");
    let root = std::fs::canonicalize(&dir).unwrap();
    let sh = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(&root).args(args).output();
        String::from_utf8(out.unwrap().stdout).unwrap()
    };
    init_repo(&root);
    let a = root.join("a.rs");
    std::fs::write(&a, "one\n").unwrap();
    let only = std::slice::from_ref(&a);
    git.stage(&root, only).unwrap();
    git.commit(&root, "first", false).unwrap();
    let first = git.last_commit(&root).unwrap();
    std::fs::write(&a, "two\n").unwrap();
    git.stage(&root, only).unwrap();
    git.commit(&root, "second\n\nbody", false).unwrap();
    let second = git.last_commit(&root).unwrap();
    assert_eq!(second.subject, "second");
    assert_eq!(second.message, "second\n\nbody");
    assert_eq!(second.local.len(), "2026-10-26 14:32".len());
    assert!(second.time > 0 && second.oid != first.oid);

    assert!(git.undo_commit(&root, &first.oid).is_err());
    assert_eq!(git.last_commit(&root).unwrap().oid, second.oid);

    git.undo_commit(&root, &second.oid).unwrap();
    assert_eq!(git.last_commit(&root).unwrap().oid, first.oid);
    assert_eq!(sh(&["diff", "--cached", "--name-only"]), "a.rs\n");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "two\n");

    git.undo_commit(&root, &first.oid).unwrap();
    assert_eq!(git.last_commit(&root), None);
    assert_eq!(sh(&["diff", "--cached", "--name-only"]), "a.rs\n");
    let _ = remove_repo(&dir);
}
