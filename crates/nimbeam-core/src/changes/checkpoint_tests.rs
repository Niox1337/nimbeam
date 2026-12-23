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
