//! `git` 模块的测试：信任检查，以及不受环境变量和配置影响的命令。

use super::*;
#[cfg(unix)]
use fixtures::fixture_command;
use fixtures::{init_repo, remove_repo, set_identity};
use std::ffi::OsString;

mod discover;
pub(super) mod fixtures;

fn trust(git: &Git, root: &Path, fingerprint: u64) {
    git.trust.lock().unwrap().record(root, fingerprint);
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
    let scoped = git.run(&mut command, SHOW_TIMEOUT).unwrap();
    let by_scope = git.config_by_scope(&root).unwrap();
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
        trust(&git, &root, git.inspect(&root).unwrap().fingerprint);
        std::fs::write(path, other).unwrap();
        git.inspect(&root).unwrap();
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

    let read = |args: &[&str]| git.run(git.command(&root).args(args), SHOW_TIMEOUT);
    let filtered = ["cat-file", "--filters", "HEAD:a.t"];
    read(&["status", "--porcelain"]).unwrap();
    assert_eq!(read(&filtered).unwrap(), b"hi\n");
    assert!(!marker.exists());
    let risks = git.untrusted(&root).expect("should be untrusted");
    assert_eq!(risks.filters, ["x"]);
    let refused = git.commit_with_index(&root, "m", &root.join(".git/index"));
    assert!(refused.unwrap_err().contains("Trust the repository first"));
    assert!(git.operate(&root, &["switch", "-c", "b"]).is_err());

    trust(&git, &root, risks.fingerprint);
    assert!(git.untrusted(&root).is_none());
    read(&filtered).unwrap();
    assert!(marker.exists());

    let hook = root.join(".git/hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    git.inspect(&root).unwrap();
    assert!(
        git.untrusted(&root)
            .is_some_and(|r| r.items.contains(&"hooks/pre-commit".to_owned()))
    );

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

    let mut command = git.command(&root);
    command.args(["log", "-1", "--format=%s", &oid]);
    assert_eq!(git.run(&mut command, SHOW_TIMEOUT).unwrap(), b"signed\n");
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
    assert!(git.push_branch(&root, "main", true).is_err());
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

    let mut command = git.command(&dir);
    command.args(["status", "--porcelain"]);
    assert_eq!(git.run(&mut command, SHOW_TIMEOUT).unwrap(), b"");
    assert_eq!(git.current_branch(&dir).as_deref(), Some("main"));
    let _ = remove_repo(&dir);
}
