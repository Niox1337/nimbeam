use super::{
    commit::{check_paths, matches_review, selected},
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
fn literal_paths_survive_the_scan_and_the_argument_list() -> Result<(), GitError> {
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
    assert_eq!(
        selected(vec!["add", "-A"], &files),
        ["add", "-A", "--", name]
    );
    let changed = format!("{name}\0");
    assert!(check_paths(&files, "other\0", &changed).is_ok());
    assert!(check_paths(&files, &changed, &changed).is_err());
    assert!(check_paths(&files, "-a [1]\n b\0", &format!("-a [1]\n b\0{changed}")).is_err());
    Ok(())
}
