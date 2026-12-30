use super::{
    diff_tests::{Result, TempDir, git, test_git},
    *,
};
use std::{fs, path::Path};

#[test]
fn restoring_and_undoing_a_subfolder_preserve_the_index_and_ignored_files() -> Result {
    let temp = TempDir::new()?;
    let dir = temp.0.to_str().ok_or("Invalid temporary path")?;
    let folder = format!("{dir}/sub [1]");
    fs::create_dir_all(&folder)?;
    let path = format!("{folder}/two 木");
    git(dir, &["init", "-q"])?;
    fs::write(format!("{dir}/.gitignore"), "ignored\n")?;
    fs::write(&path, "staged")?;
    git(dir, &["add", "."])?;
    let index = fs::read(format!("{dir}/.git/index"))?;
    fs::write(&path, "before")?;
    let repo = test_git(&folder);
    let changed = format!("{folder}/z\nname");
    fs::write(&changed, "one")?;
    repo.capture(7, 1, checkpoint_now() + 10_000_000_000, false)?;
    fs::write(&changed, "two")?;
    fs::remove_file(&path)?;
    let new = format!("{folder}/new");
    fs::write(&new, "after")?;
    fs::write(format!("{folder}/ignored"), "keep")?;
    fs::write(format!("{dir}/outside"), "keep")?;
    for n in 1..=2 {
        let GitReply::Compared(p) = repo.compare(7, n, None, 0)? else {
            return Err("Expected preview".into());
        };
        assert_eq!(p.count, 3);
        assert_eq!(p.files[2].kind, RestoreKind::Changed);
        assert_eq!(p.files[2].path, "sub [1]/z\nname");
        if n == 1 {
            assert_eq!(p.files[0].kind, RestoreKind::Removed);
            assert_eq!(p.files[0].path, "sub [1]/new");
            assert_eq!(p.files[1].kind, RestoreKind::Added);
            assert_eq!(p.files[1].path, "sub [1]/two 木");
            fs::write(&new, "later")?;
            assert!(
                matches!(repo.compare(7,n,Some(&p),n+1)?,GitReply::Compared(fresh) if fresh!=p&&fresh.files==p.files)
            );
            assert!(!Path::new(&path).try_exists()?);
            assert_eq!(fs::read_to_string(&new)?, "later");
            fs::write(&new, "after")?;
        }
        assert!(
            matches!(repo.compare(7,n,Some(&p),n+1)?,GitReply::Restored{error,..} if error.is_empty())
        );
        if n == 1 {
            assert_eq!(fs::read_to_string(&path)?, "before");
            assert!(!Path::new(&new).try_exists()?);
        } else {
            assert!(!Path::new(&path).try_exists()?);
            assert_eq!(fs::read_to_string(&new)?, "after");
        }
        assert_eq!(fs::read(format!("{dir}/.git/index"))?, index);
        assert_eq!(fs::read_to_string(format!("{dir}/outside"))?, "keep");
        assert_eq!(fs::read_to_string(format!("{folder}/ignored"))?, "keep");
    }
    Ok(())
}

#[test]
fn restoring_and_undoing_leave_files_alone_that_the_checkpoint_does_not_hold() -> Result {
    let temp = TempDir::new()?;
    let dir = temp.0.to_str().ok_or("Invalid temporary path")?;
    let write = |name: &str, text: &str| fs::write(format!("{dir}/{name}"), text);
    let read = |name: &str| fs::read_to_string(format!("{dir}/{name}"));
    git(dir, &["init", "-q"])?;
    git(dir, &["init", "-q", "nested"])?;
    write("nested/x", "own")?;
    write(".gitignore", ".env\n")?;
    write(".env", "secret")?;
    write("a", "before")?;
    let repo = test_git(dir);
    repo.capture(7, 1, 0, false)?;
    fs::remove_dir_all(format!("{dir}/nested/.git"))?;
    write(".gitignore", "")?;
    write("a", "after")?;
    write("new", "")?;
    for n in 1..=2 {
        let GitReply::Compared(p) = repo.compare(7, n, None, 0)? else {
            return Err("Expected preview".into());
        };
        let paths: Vec<_> = p.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, [".gitignore", "a", "new"]);
        assert!(
            matches!(repo.compare(7,n,Some(&p),n+1)?,GitReply::Restored{error,..} if error.is_empty())
        );
        assert_eq!(read("a")?, if n == 1 { "before" } else { "after" });
        assert_eq!(fs::exists(format!("{dir}/new"))?, n == 2);
        assert_eq!(read(".env")?, "secret");
        assert_eq!(read("nested/x")?, "own");
    }
    for item in fs::read_dir(format!("{dir}/.git/objects"))? {
        assert!(!item?.file_name().to_string_lossy().starts_with("tmp_"));
    }
    Ok(())
}

#[test]
fn a_completed_run_excludes_edits_made_before_the_next_prompt() -> Result {
    let temp = TempDir::new()?;
    let dir = temp.0.to_str().ok_or("Invalid temporary path")?;
    git(dir, &["init", "-q"])?;
    let repo = test_git(dir);
    repo.capture(7, 1, 0, false)?;
    fs::write(format!("{dir}/one"), "agent\n")?;
    repo.capture(7, 1, 0, true)?;
    fs::write(format!("{dir}/two"), "user\n")?;
    repo.capture(7, 2, 0, false)?;
    let report = repo.list_changes(&Sources {
        thread: 7,
        last: 2,
        prompts: vec![2, 1],
        scope: Scope::Prompt(1),
        ..Default::default()
    })?;
    assert_eq!(report.scope, Scope::Prompt(1));
    assert_eq!(report.checkpoints, [2, 1]);
    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.changes[0].path, "one");
    assert_eq!(report.changes[0].added, 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn only_a_commit_starts_the_programs_of_a_repository() -> Result {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new()?;
    let place = temp.0.to_str().ok_or("Invalid temporary path")?;
    let (dir, ran) = (format!("{place}/work"), temp.0.join("ran"));
    let sub = format!("{dir}/sub");
    let program = format!("{place}/program");
    let text = format!("#!/bin/sh\necho \"$0\" >> '{}'\ncat\n", ran.display());
    let commit = |dir: &str| {
        let name = ["-c", "user.name=a", "-c", "user.email=a@b.c"];
        let rest = ["commit", "-q", "--no-gpg-sign", "--allow-empty", "-m", "a"];
        git(dir, &["add", "."])?;
        git(dir, &[&name[..], &rest].concat())
    };
    let install = |path: &str| {
        fs::write(path, &text)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
    };
    fs::create_dir_all(&sub)?;
    git(&sub, &["init", "-q"])?;
    fs::write(format!("{sub}/a"), "a")?;
    commit(&sub)?;
    git(&dir, &["init", "-q"])?;
    fs::write(format!("{dir}/a"), "a")?;
    commit(&dir)?;
    let repo = test_git(&dir);
    repo.capture(7, 1, 0, false)?;
    commit(&sub)?;

    install(&program)?;
    fs::create_dir_all(format!("{dir}/.git/hooks"))?;
    install(&format!("{dir}/.git/hooks/post-index-change"))?;
    git(&dir, &["config", "hook.x=y.command", &program])?;
    git(&dir, &["config", "hook.x=y.event", "post-index-change"])?;
    git(&dir, &["config", "filter.x=y.clean", &program])?;
    git(&dir, &["config", "diff.submodule", "diff"])?;
    git(&sub, &["config", "core.fsmonitor", &program])?;
    git(&sub, &["config", "diff.external", &program])?;
    git(&sub, &["config", "filter.x.clean", &program])?;
    fs::write(format!("{sub}/.gitattributes"), "* filter=x\n")?;
    let branch = git(&dir, &["symbolic-ref", "HEAD"])?;
    fs::write(format!("{dir}/.gitattributes"), "* filter=x=y\n")?;
    fs::write(format!("{dir}/a"), "b")?;
    fs::write(format!("{sub}/a"), "b")?;
    let look = || -> Result {
        let report = repo.list_changes(&Sources::default())?;
        for file in &report.changes {
            repo.load_change(&report.comparison, file)?;
        }
        assert!(matches!(repo.compare(7, 1, None, 0)?, GitReply::Compared(p) if p.count == 2));
        assert!(repo.clean(branch.trim(), false).is_err());
        Ok(())
    };
    look()?;
    assert!(!ran.exists(), "{}", fs::read_to_string(&ran)?);

    git(&dir, &["config", "--unset", "filter.x=y.clean"])?;
    let seen = repo
        .require_trust()
        .unwrap_err()
        .untrusted
        .ok_or("trusted")?;
    trust_all(&[(seen.root, seen.fingerprint)]);
    look()?;
    git(&dir, &["add", "sub"])?;
    repo.capture(7, 2, 0, false)?;
    assert!(!ran.exists(), "{}", fs::read_to_string(&ran)?);
    let index = format!("{dir}/.git/index");
    let _ = repo
        .git
        .commit_with_index(Path::new(&dir), "b", Path::new(&index));
    assert!(ran.exists());
    Ok(())
}
