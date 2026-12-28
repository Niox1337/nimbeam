//! 在 `PATH` 中查找程序的测试：只考虑绝对路径的目录、Windows 上按 `PATHEXT` 补扩展名。

#[cfg(unix)]
use super::*;
#[cfg(unix)]
use crate::test_util::scratch;

/// 验证 `PATH` 中相对路径的目录被忽略：其含义随当前目录而变，可能指向项目自带的同名程序。
/// 查找与清单给出相同的结果。
#[cfg(unix)] // 用不带扩展名的脚本冒充工具；Windows 上程序要带 PATHEXT 中的扩展名
#[test]
fn relative_path_directories_are_ignored() {
    let root = scratch("relative-path");
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let tool = bin.join("prettier");
    crate::test_util::write_script(&tool, "#!/bin/sh\ncat");
    // 从当前目录出发、指向同一目录的相对路径。
    let cwd = std::env::current_dir().unwrap();
    let up = "../".repeat(cwd.components().count() - 1);
    let relative = Path::new(&up).join(bin.strip_prefix("/").unwrap());
    assert!(relative.join("prettier").is_file());
    let cases = [
        (std::env::join_paths([&relative]).unwrap(), None),
        (std::env::join_paths([&relative, &bin]).unwrap(), Some(tool)),
    ];
    for (path, expected) in cases {
        assert_eq!(find_in_path("prettier", Some(&path)), expected, "{path:?}");
    }
    std::fs::remove_dir_all(root).unwrap();
}
