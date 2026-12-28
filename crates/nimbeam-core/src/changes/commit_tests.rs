use super::{
    commit::{check_paths, matches_review, selected},
    diff_tests::{Result as TestResult, TempDir, git, test_git},
    scan::scan_report,
    *,
};

#[test]
fn only_the_selected_version_may_enter_a_commit() {
    let first = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-a\n+b\n";
    let other = "diff --git a/b b/b\nnew file mode 100644\n";
    let mut selected = vec![read_diff(first.as_bytes(), false)[0].selection()];
    assert!(matches_review(&selected, first.as_bytes()));
    let changed = first.replace("+b", "+c");
    assert!(!matches_review(&selected, changed.as_bytes()));
    let both = format!("{first}{other}");
    assert!(!matches_review(&selected, both.as_bytes()));
    selected.push(Selection {
        path: "b".into(),
        fingerprint: String::new(),
    });
    assert!(matches_review(&selected, both.as_bytes()));
    assert!(!matches_review(
        &selected,
        format!("{changed}{other}").as_bytes()
    ));
}

#[test]
fn literal_paths_survive_the_scan_and_the_list_for_git() -> Result<(), GitError> {
    let name = "-a [1]\n b/c";
    let mut report = Report {
        head: "abc".into(),
        branch: "feature".into(),
        ahead: 2,
        ..Default::default()
    };
    scan_report(&format!("3\t2\t{name}\0"), &mut report)?;
    assert_eq!(report.head, "abc");
    assert_eq!(report.branch, "feature");
    assert_eq!(report.ahead, 2);
    assert_eq!(report.changes.len(), 1);
    assert_eq!((report.changes[0].added, report.changes[0].removed), (3, 2));
    let files = [report.changes[0].selection()];
    assert_eq!(selected(&files), name.as_bytes());
    let changed = format!("{name}\0");
    assert!(check_paths(&files, "other\0", &changed).is_ok());
    assert!(check_paths(&files, &changed, &changed).is_err());
    assert!(check_paths(&files, "-a [1]\n b\0", &format!("-a [1]\n b\0{changed}")).is_err());
    Ok(())
}

#[test]
fn a_branch_that_follows_the_default_branch_is_pushed_under_its_own_name() -> TestResult {
    let temp = TempDir::new()?;
    let dir = temp.0.to_str().ok_or("path")?;
    git(dir, &["init", "-q", "--bare", "remote"])?;
    git(dir, &["init", "-q", "-b", "main", "work"])?;
    let (work, remote) = (format!("{dir}/work"), format!("{dir}/remote"));
    let commit = |text| {
        let name = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let rest = ["commit", "-q", "--allow-empty", "-m", text];
        git(&work, &[&name[..], &rest[..]].concat())
    };
    commit("one")?;
    git(&work, &["remote", "add", "origin", &remote])?;
    git(&work, &["push", "-q", "-u", "origin", "main"])?;
    git(
        &work,
        &["checkout", "-q", "-b", "topic", "--track", "origin/main"],
    )?;
    commit("two")?;
    let main = git(&remote, &["rev-parse", "main"])?;
    let repo = test_git(&work);
    let to = repo.push_target("topic").ok_or("target")?;
    repo.push("topic", &to)?;
    assert_eq!(git(&remote, &["rev-parse", "main"])?, main);
    assert_eq!(
        git(&remote, &["rev-parse", "topic"])?,
        git(&work, &["rev-parse", "HEAD"])?
    );
    Ok(())
}
