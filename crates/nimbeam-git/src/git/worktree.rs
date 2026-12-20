//! 工作树（`git worktree`）：同一个仓库在几个目录里各签出一个分支。
//!
//! 列出工作树、算出新建工作树的目录，并在移除之前检查里面未提交的改动。

use super::*;

/// 仓库的一个工作树及其签出状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: Option<Head>,
    pub oid: Option<String>,
    pub locked: bool,
    pub prunable: bool,
}

impl Worktree {
    pub fn branch(&self) -> Option<&str> {
        match &self.head {
            Some(Head::Branch(name)) => Some(name),
            _ => None,
        }
    }
}

/// 移除工作树之前的检查结果（[`Git::check_worktree`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WorktreeCheck {
    pub changed: usize,
    pub untracked: usize,
    pub merged: bool,
    pub unreachable: usize,
}

/// 返回仓库的名字：主工作树的目录名，裸仓库去掉 `.git` 后缀。
pub fn repo_name(main: &Path) -> String {
    let name = main
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| main.display().to_string());
    name.strip_suffix(".git").unwrap_or(&name).to_owned()
}

/// 返回新建工作树的目录：`folder` 下的 `<仓库名>/<分支名>`；没有 `folder` 时放在主工作树旁。
pub fn worktree_dir(
    main: &Path,
    folder: Option<&str>,
    home: Option<&Path>,
    branch: &str,
) -> PathBuf {
    let anchor = worktree_anchor(main);
    let inner = main.strip_prefix(&anchor).unwrap_or(Path::new(""));
    let mut name: Vec<String> = (inner.components())
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    name.push(branch.to_owned());
    unique_dir(&worktree_parent(&anchor, folder, home), &name.join("-"))
}

/// 返回新建工作树放在哪个仓库旁边：主工作树 `main`；它是子模块时是最外层的那个仓库。
pub fn worktree_anchor(main: &Path) -> PathBuf {
    let real = |p: PathBuf| std::fs::canonicalize(&p).unwrap_or(p);
    let mut anchor = main.to_path_buf();
    while let Some(outer) = anchor.parent().and_then(find_root) {
        let own = git_common_dir(&anchor).map(real);
        let store = real(outer.join(".git"));
        if !own.is_some_and(|dir| dir.starts_with(&store)) {
            break;
        }
        anchor = outer;
    }
    anchor
}

/// 返回新建工作树所在的上层目录。
pub fn worktree_parent(main: &Path, folder: Option<&str>, home: Option<&Path>) -> PathBuf {
    let repo = repo_name(main);
    let configured = folder.and_then(|folder| match folder.strip_prefix("~/") {
        Some(rest) => home.map(|home| home.join(rest)),
        None => Some(main.join(folder)),
    });
    match configured {
        Some(dir) => dir.join(repo),
        None => main
            .parent()
            .unwrap_or(main)
            .join(format!("{repo}.worktrees")),
    }
}

/// 返回 `parent` 下给分支 `branch` 用的目录：分支名里的 `/` 换成 `-`，同名的文件或目录已存在时加后缀。
pub fn unique_dir(parent: &Path, branch: &str) -> PathBuf {
    let name = branch.replace('/', "-");
    let mut dir = parent.join(&name);
    let mut n = 2;
    while std::fs::symlink_metadata(&dir).is_ok() {
        dir = parent.join(format!("{name}-{n}"));
        n += 1;
    }
    dir
}

fn respell(path: &Path, alias: &Path, real: &Path) -> Option<PathBuf> {
    let tail = path.strip_prefix(real).ok()?;
    Some(alias.join(tail))
}

impl Git {
    /// 返回仓库 `root` 的所有工作树，主工作树在最前面。
    pub fn worktrees(&self, root: &Path, cancel: &Cancel) -> Result<Vec<Worktree>, String> {
        if !git_common_dir(root).is_some_and(|d| d.join("worktrees").is_dir()) {
            return Ok(Vec::new());
        }
        let mut command = self.command(root);
        command
            .args(["worktree", "list", "--porcelain", "-z"])
            .stderr(Stdio::piped());
        let output = process::run(&mut command, Vec::new(), STATUS_TIMEOUT, cancel)
            .map_err(|e| describe(&e))?;
        let mut worktrees = match output.status.code() {
            Some(0) => parse_worktrees(&output.stdout, b'\0'),
            Some(129) => {
                let mut command = self.command(root);
                command.args(["worktree", "list", "--porcelain"]);
                parse_worktrees(&self.run(&mut command, STATUS_TIMEOUT, cancel)?, b'\n')
            }
            _ => return Err(failure(&output.stderr)),
        };
        for worktree in &mut worktrees {
            worktree.path = root.join(&worktree.path);
            if let Ok(real) = std::fs::canonicalize(&worktree.path) {
                worktree.path = real;
            }
        }
        self.main_checkout(root, &mut worktrees, cancel);
        if let Ok(real) = std::fs::canonicalize(root)
            && real != root
        {
            for worktree in &mut worktrees {
                if let Some(path) = respell(&worktree.path, root, &real) {
                    worktree.path = path;
                }
            }
        }
        Ok(worktrees)
    }

    fn main_checkout(&self, root: &Path, worktrees: &mut [Worktree], cancel: &Cancel) {
        let common = git_common_dir(root).and_then(|d| std::fs::canonicalize(d).ok());
        let Some(main) = (worktrees.first_mut())
            .filter(|w| w.head.is_some() && common.as_ref() == Some(&w.path))
        else {
            return;
        };
        let mut command = self.command(&main.path);
        command.args(["rev-parse", "--show-toplevel"]);
        let Ok(top) = self.run(&mut command, STATUS_TIMEOUT, cancel) else {
            return;
        };
        let top = root.join(String::from_utf8_lossy(&top).trim());
        main.path = std::fs::canonicalize(&top).unwrap_or(top);
    }

    /// 移除工作树 `worktree` 之前检查：里面有多少未提交的改动，签出的分支是否已合并到仓库 `root` 的 `HEAD`。
    pub fn check_worktree(
        &self,
        root: &Path,
        worktree: &Worktree,
        cancel: &Cancel,
    ) -> Result<WorktreeCheck, String> {
        self.require_trust(root)?;
        let mut command = self.command(&worktree.path);
        command.args([
            "--no-optional-locks",
            "status",
            "--porcelain",
            "-z",
            "--no-renames",
        ]);
        command.args(["--untracked-files=all", "--ignore-submodules=dirty"]);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        let mut check = WorktreeCheck::default();
        for entry in stdout.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            if entry.starts_with(b"??") {
                check.untracked += 1;
            } else {
                check.changed += 1;
            }
        }
        match worktree.branch() {
            Some(branch) => check.merged = self.deletable(root, branch, cancel)?,
            None => {
                let mut command = self.command(&worktree.path);
                command.args(["rev-list", "--count", "HEAD", "--not"]);
                command.args(["--branches", "--tags", "--remotes"]);
                let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
                check.unreachable = String::from_utf8_lossy(&stdout).trim().parse().unwrap_or(0);
            }
        }
        Ok(check)
    }

    fn deletable(&self, root: &Path, branch: &str, cancel: &Cancel) -> Result<bool, String> {
        let full = format!("refs/heads/{branch}");
        let mut command = self.command(root);
        command.args([
            "for-each-ref",
            "--format=%(refname)%00%(upstream)%00%(upstream:track)",
        ]);
        command.arg(&full);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        let text = String::from_utf8_lossy(&stdout);
        let upstream = text.lines().find_map(|line| {
            let mut fields = line.split('\0');
            let (name, upstream, track) = (fields.next()?, fields.next()?, fields.next()?);
            (name == full && !upstream.is_empty() && track != "[gone]").then(|| upstream.to_owned())
        });
        let target = upstream.unwrap_or_else(|| "HEAD".to_owned());
        let mut command = self.command(root);
        command
            .arg("for-each-ref")
            .arg(format!("--merged={target}"));
        command.arg("--format=%(refname)").arg(&full);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        Ok(String::from_utf8_lossy(&stdout).lines().any(|r| r == full))
    }
}

/// 解析 `git worktree list --porcelain` 的输出，返回各工作树及其签出状态。
pub(super) fn parse_worktrees(output: &[u8], terminator: u8) -> Vec<Worktree> {
    let mut worktrees = Vec::new();
    let mut current: Option<(Worktree, Option<String>)> = None;
    for field in output.split(|&b| b == terminator) {
        let field = String::from_utf8_lossy(field);
        let (key, value) = field.split_once(' ').unwrap_or((&field, ""));
        match key {
            "worktree" => {
                worktrees.extend(current.take().map(finish));
                let worktree = Worktree {
                    path: PathBuf::from(value),
                    head: None,
                    oid: None,
                    locked: false,
                    prunable: false,
                };
                current = Some((worktree, None));
            }
            _ => {
                let Some((worktree, oid)) = current.as_mut() else {
                    continue;
                };
                match key {
                    "HEAD" => *oid = Some(value.to_owned()),
                    "branch" => {
                        let name = value.strip_prefix("refs/heads/").unwrap_or(value);
                        worktree.head = Some(Head::Branch(name.to_owned()));
                    }
                    "locked" => worktree.locked = true,
                    "prunable" => worktree.prunable = true,
                    _ => {}
                }
            }
        }
    }
    worktrees.extend(current.map(finish));
    worktrees
}

fn finish((mut worktree, oid): (Worktree, Option<String>)) -> Worktree {
    let oid = oid.filter(|o| !o.is_empty() && o.bytes().any(|b| b != b'0'));
    if worktree.head.is_none()
        && let Some(oid) = &oid
    {
        worktree.head = Some(Head::Detached(oid.chars().take(7).collect()));
    }
    worktree.oid = oid;
    worktree
}

#[cfg(test)]
mod tests;
