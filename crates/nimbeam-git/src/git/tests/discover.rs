//! 查找仓库的测试。

use super::*;

#[test]
fn incomplete_git_dir_without_head_is_not_a_repository() {
    let dir = crate::test_util::scratch("git-incomplete-dir");
    let parent_dot = dir.join(".git");
    std::fs::create_dir_all(&parent_dot).unwrap();
    std::fs::write(parent_dot.join("HEAD"), "ref: refs/heads/main\n").unwrap();

    let incomplete = dir.join("incomplete");
    std::fs::create_dir_all(incomplete.join(".git/info")).unwrap();
    std::fs::write(incomplete.join(".git/info/exclude"), "*.log\n").unwrap();

    let child = incomplete.join("sub");
    std::fs::create_dir_all(&child).unwrap();

    assert_eq!(are_repositories(&[&dir, &incomplete]), vec![true, false]);
    assert_eq!(find_root(&incomplete), Some(dir.clone()));
    assert_eq!(find_root(&child), Some(dir.clone()));

    let _ = std::fs::remove_dir_all(&dir);
}
