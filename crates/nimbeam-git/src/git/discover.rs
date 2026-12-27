//! 查找仓库：目录所在的仓库、目录下面的仓库，以及读状态时夹在未跟踪的文件里的嵌套仓库。
//!
//! 只查文件系统（各目录的 `.git`），不运行 `git`。

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

fn is_absent(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// 判断 `candidates` 中的各目录是不是仓库的根目录，结果与 `candidates` 一一对应。
///
/// `.git` 是文件（工作树和子模块）即算；是目录时其中须有 `HEAD` 文件，只有 `info/exclude`
/// 这类残缺的 `.git` 目录不算，`git` 同样跳过它们继续往上找。
pub fn are_repositories<P: AsRef<Path>>(candidates: &[P]) -> Vec<bool> {
    repository_presence(candidates)
        .into_iter()
        .map(|present| present == Some(true))
        .collect()
}

/// 按 [`are_repositories`] 的规则检查仓库。无法确定时返回 `None`，以便保留已知仓库。
pub fn repository_presence<P: AsRef<Path>>(candidates: &[P]) -> Vec<Option<bool>> {
    candidates
        .iter()
        .map(|dir| {
            let dot = dir.as_ref().join(".git");
            let pair = [std::fs::metadata(dot.join("HEAD")), std::fs::metadata(dot)];
            if pair.iter().any(|m| m.as_ref().is_ok_and(|m| m.is_file())) {
                Some(true)
            } else if pair
                .iter()
                .any(|m| m.as_ref().is_err_and(|e| !is_absent(e)))
            {
                None
            } else {
                Some(false)
            }
        })
        .collect()
}

/// 从 `dir` 往上找仓库的根目录：第一个是仓库根目录的目录（见 [`are_repositories`]）。
///
/// 只查文件系统，不运行 `git`。
pub fn find_root(dir: &Path) -> Option<PathBuf> {
    let ancestors: Vec<&Path> = dir.ancestors().collect();
    let found = are_repositories(&ancestors);
    (ancestors.into_iter().zip(found))
        .find(|(_, is_repo)| *is_repo)
        .map(|(dir, _)| dir.to_path_buf())
}
