//! 查找目录所在的仓库。只查文件系统（各目录的 `.git`），不运行 `git`。

use std::path::{Path, PathBuf};

/// 从 `dir` 往上找仓库的根目录。
///
/// `.git` 是文件（工作树和子模块）即算；是目录时其中须有 `HEAD` 文件，只有 `info/exclude`
/// 这类残缺的 `.git` 目录不算，`git` 同样跳过它们继续往上找。
pub fn find_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|dir| {
            let dot = dir.join(".git");
            dot.is_file() || dot.join("HEAD").is_file()
        })
        .map(Path::to_path_buf)
}
