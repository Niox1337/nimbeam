//! 读取历史：提交的内容与文件、公共祖先，以及某个版本中的文件内容。

use super::*;

impl Git {
    /// 返回 `path` 在 `HEAD` 里的内容，见 [`Git::content_at`]。
    pub fn head_content(
        &self,
        root: &Path,
        path: &Path,
        cancel: &Cancel,
    ) -> Result<Option<Vec<u8>>, String> {
        self.content_at(root, "HEAD", path, cancel)
    }

    /// 返回 `path` 在暂存区中的内容，见 [`Git::content_at`]。
    pub fn index_content(
        &self,
        root: &Path,
        path: &Path,
        cancel: &Cancel,
    ) -> Result<Option<Vec<u8>>, String> {
        self.content_at(root, "", path, cancel)
    }

    /// 提交 `ancestor` 是否为 `descendant` 的祖先（或同一个提交）；查询失败时视为不是。
    pub fn is_ancestor(
        &self,
        root: &Path,
        ancestor: &str,
        descendant: &str,
        cancel: &Cancel,
    ) -> bool {
        let mut command = self.command(root);
        command.args(["merge-base", "--is-ancestor", ancestor, descendant]);
        self.run(&mut command, SHOW_TIMEOUT, cancel).is_ok()
    }

    /// 返回 `a`、`b` 两个提交的分叉点（最近的公共祖先）。
    pub fn merge_base(
        &self,
        root: &Path,
        a: &str,
        b: &str,
        cancel: &Cancel,
    ) -> Result<String, String> {
        let mut command = self.command(root);
        command.args(["merge-base", a, b]);
        let stdout = self
            .run(&mut command, SHOW_TIMEOUT, cancel)
            .map_err(|_| "No fork point between the two branches was found".to_owned())?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// 返回 `tip` 相对 `base` 落后和领先的提交数；`git` 运行失败时返回 `None`。
    pub fn divergence(
        &self,
        root: &Path,
        base: &str,
        tip: &str,
        cancel: &Cancel,
    ) -> Option<(u32, u32)> {
        let mut command = self.command(root);
        command.args(["rev-list", "--left-right", "--count"]);
        command.arg(format!("{base}...{tip}"));
        let stdout = self.run(&mut command, SHOW_TIMEOUT, cancel).ok()?;
        let text = String::from_utf8_lossy(&stdout);
        let mut counts = text.split_whitespace().map(str::parse::<u32>);
        Some((counts.next()?.ok()?, counts.next()?.ok()?))
    }

    /// 提交 `oid` 的完整说明。
    pub fn commit_message(
        &self,
        root: &Path,
        oid: &str,
        cancel: &Cancel,
    ) -> Result<String, String> {
        let mut command = self.command(root);
        command.args(["show", "-s", "--format=%B", "--end-of-options", oid]);
        let stdout = self.run(&mut command, SHOW_TIMEOUT, cancel)?;
        Ok(String::from_utf8_lossy(&stdout).trim_end().to_owned())
    }

    /// 返回提交 `oid` 相对于 `parent`（根提交传 `None`）改动的文件及各文件的增删行数，按路径排序。
    pub fn commit_files(
        &self,
        root: &Path,
        parent: Option<&str>,
        oid: &str,
        cancel: &Cancel,
    ) -> Result<Vec<CommitFile>, String> {
        let mut files = self.diff_tree(root, parent, oid, &[], cancel)?;
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// 返回版本 `rev` 与当前工作区之间改动的文件及各文件的增删行数，按路径排序。
    pub fn worktree_diff_files(
        &self,
        root: &Path,
        rev: &str,
        cancel: &Cancel,
    ) -> Result<Vec<CommitFile>, String> {
        let mut command = self.command(root);
        command.args([
            "diff",
            "-M",
            "-l200",
            "-z",
            "--raw",
            "--numstat",
            "--ignore-submodules=dirty",
            "--end-of-options",
            rev,
            "--",
        ]);
        let stdout = self.run(&mut command, SHOW_TIMEOUT, cancel)?;
        let mut files = parse_diff_tree(&stdout, root);
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// 返回版本 `old`（`None` 为空树）到 `new` 之间，`paths` 这几个文件的改动及增删行数。
    pub fn files_between(
        &self,
        root: &Path,
        old: Option<&str>,
        new: &str,
        paths: &[PathBuf],
        cancel: &Cancel,
    ) -> Result<Vec<CommitFile>, String> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let old = match old {
            Some(old) => old.to_owned(),
            None => self.empty_tree(root, cancel)?,
        };
        let mut files = Vec::new();
        for batch in super::pathspec::path_batches(root, paths) {
            files.extend(self.diff_tree(root, Some(&old), new, &batch, cancel)?);
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// 空树的对象号。不写死：SHA-1 和 SHA-256 的仓库里空树的对象号不同。
    pub fn empty_tree(&self, root: &Path, cancel: &Cancel) -> Result<String, String> {
        let mut command = self.command(root);
        command.args(["hash-object", "-t", "tree", "--stdin"]);
        let stdout = self.run(&mut command, SHOW_TIMEOUT, cancel)?;
        let oid = String::from_utf8_lossy(&stdout).trim().to_owned();
        if oid.is_empty() {
            return Err("git hash-object returned no object id".to_owned());
        }
        Ok(oid)
    }

    fn diff_tree(
        &self,
        root: &Path,
        parent: Option<&str>,
        oid: &str,
        specs: &[OsString],
        cancel: &Cancel,
    ) -> Result<Vec<CommitFile>, String> {
        let mut command = self.command(root);
        command.args([
            "diff-tree",
            "-r",
            "-M",
            "-l200",
            "-z",
            "--no-commit-id",
            "--raw",
            "--numstat",
        ]);
        match parent {
            Some(parent) => command.args(["--end-of-options", parent, oid]),
            None => command.args(["--root", "--end-of-options", oid]),
        };
        command.arg("--").args(specs);
        let stdout = self.run(&mut command, SHOW_TIMEOUT, cancel)?;
        Ok(parse_diff_tree(&stdout, root))
    }

    /// 文件 `path` 在版本 `rev`（提交号、分支名；空字符串是暂存区）里的内容，套用检出时的转换；
    /// 该版本里没有该文件时为 `None`。
    pub fn content_at(
        &self,
        root: &Path,
        rev: &str,
        path: &Path,
        cancel: &Cancel,
    ) -> Result<Option<Vec<u8>>, String> {
        let relative = slash_path(root, path)?;
        let mut command = self.command(root);
        command
            .args(["cat-file", "--filters", "--end-of-options"])
            .arg(joined_arg(&[OsStr::new(rev), OsStr::new(":"), &relative]))
            .env("LC_ALL", "C")
            .stderr(Stdio::piped());
        match process::run(&mut command, Vec::new(), SHOW_TIMEOUT, cancel) {
            Ok(output) if output.status.success() => Ok(Some(output.stdout)),
            Ok(output) if output.status.code() == Some(128) && absent(&output.stderr, rev) => {
                Ok(None)
            }
            Ok(output)
                if output.status.code() == Some(128)
                    && unnamed(&output.stderr, rev)
                    && self.has_version(root, rev, cancel) =>
            {
                Ok(None)
            }
            Ok(output) => Err(failure(&output.stderr)),
            Err(e) => Err(describe(&e)),
        }
    }

    /// 版本 `rev` 是否存在；暂存区（空字符串）和还没有提交过的 `HEAD` 也算存在。
    pub(super) fn has_version(&self, root: &Path, rev: &str, cancel: &Cancel) -> bool {
        if rev.is_empty() || rev == "HEAD" {
            return true;
        }
        if rev.starts_with('-') {
            return false;
        }
        let mut command = self.command(root);
        command.args(["rev-parse", "--verify", "--quiet"]);
        command.arg(format!("{rev}^{{tree}}"));
        self.run(&mut command, SHOW_TIMEOUT, cancel).is_ok()
    }
}
