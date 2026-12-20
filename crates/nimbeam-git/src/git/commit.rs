//! 暂存、提交和回滚。
//!
//! [`Git::unstage`]、[`Git::stage_content`] 改写暂存区，[`Git::commit`] 提交暂存区的内容，
//! [`Git::rollback`] 把文件恢复为 `HEAD` 中的版本，[`Git::discard_unstaged`] 把工作区恢复为暂存区
//! 中的版本，[`Git::update_submodules`] 把子模块工作区更新为暂存区记录的提交。路径过多时各命令
//! 分批运行（[`path_batches`]）。

use std::io::ErrorKind;

use super::*;

fn is_absent(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

impl Git {
    /// 把已跟踪的 `paths` 在工作区中恢复为暂存区中的版本（`git restore --worktree`）。
    pub fn discard_unstaged(&self, root: &Path, paths: &[PathBuf]) -> Result<(), String> {
        keep_files_in_the_way(root, paths)?;
        self.restore_worktree(root, None, paths)
    }

    /// 把 `paths` 恢复为版本 `rev` 中的内容到工作区，不修改暂存区。
    pub fn restore_from(&self, root: &Path, rev: &str, paths: &[PathBuf]) -> Result<(), String> {
        self.restore_worktree(root, Some(rev), paths)
    }

    fn restore_worktree(
        &self,
        root: &Path,
        source: Option<&str>,
        paths: &[PathBuf],
    ) -> Result<(), String> {
        self.require_trust(root)?;
        if paths.is_empty() {
            return Ok(());
        }
        let source = source.map(|rev| format!("--source={rev}"));
        for batch in path_batches(root, paths) {
            let mut command = self.command(root);
            command.arg("restore");
            if let Some(source) = &source {
                command.arg(source);
            }
            command.args(["--worktree", "--"]).args(batch);
            self.run(&mut command, OPERATION_TIMEOUT, &Cancel::default())?;
        }
        Ok(())
    }

    /// 回滚已跟踪的 `paths`：暂存区和工作区都恢复成 `HEAD` 里的内容（`git restore`）。
    pub fn rollback(
        &self,
        root: &Path,
        paths: &[PathBuf],
        added: &[PathBuf],
    ) -> Result<(), String> {
        self.require_trust(root)?;
        keep_files_in_the_way(root, paths)?;
        let cancel = Cancel::default();
        if !added.is_empty() {
            let sparse = self.sparse(root).then_some("--sparse");
            for batch in path_batches(root, added) {
                let mut command = self.command(root);
                command
                    .args(["rm", "--cached", "--quiet"])
                    .args(sparse)
                    .arg("--")
                    .args(batch);
                self.run(&mut command, OPERATION_TIMEOUT, &cancel)?;
            }
        }
        if !paths.is_empty() {
            for batch in path_batches(root, paths) {
                let mut command = self.command(root);
                let restore = ["restore", "--source=HEAD", "--staged", "--worktree", "--"];
                command.args(restore).args(batch);
                self.run(&mut command, OPERATION_TIMEOUT, &cancel)?;
            }
        }
        Ok(())
    }

    /// 将冲突文件 `paths` 整份采用 `side` 一侧的版本，并更新暂存区标记为已解决。
    pub fn resolve_conflicts(
        &self,
        root: &Path,
        paths: &[PathBuf],
        side: ConflictSide,
    ) -> Result<String, String> {
        self.require_trust(root)?;
        if paths.is_empty() {
            return Ok(String::new());
        }
        let target_stage = match side {
            ConflictSide::Ours => b"2",
            ConflictSide::Theirs => b"3",
        };
        let flag = match side {
            ConflictSide::Ours => "--ours",
            ConflictSide::Theirs => "--theirs",
        };
        let cancel = Cancel::default();
        let to_path = parse::path_in(root);
        let mut unmerged = HashSet::new();
        let mut present = HashSet::new();
        let mut submodules: HashMap<PathBuf, String> = HashMap::new();
        for batch in path_batches(root, paths) {
            let mut command = self.command(root);
            command
                .args(["ls-files", "--unmerged", "-z", "--"])
                .args(batch);
            let out = self.run(&mut command, STATUS_TIMEOUT, &cancel)?;
            for record in out.split(|&b| b == 0).filter(|r| !r.is_empty()) {
                let Some(tab) = record.iter().position(|&b| b == b'\t') else {
                    continue;
                };
                let mut parts = record[..tab].split(|&b| b == b' ');
                let (Some(mode), Some(oid), Some(stage)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                let abs = to_path(&record[tab + 1..]);
                unmerged.insert(abs.clone());
                if stage == target_stage {
                    if mode == b"160000" {
                        submodules.insert(abs, String::from_utf8_lossy(oid).into_owned());
                    } else {
                        present.insert(abs);
                    }
                }
            }
        }
        let mut checkout = Vec::new();
        let mut sub_updates = Vec::new();
        let mut remove = Vec::new();
        let mut seen = HashSet::new();
        for path in paths {
            if !unmerged.contains(path) || !seen.insert(path) {
                continue;
            }
            if present.contains(path) {
                checkout.push(path.clone());
            } else if submodules.contains_key(path) {
                sub_updates.push(path.clone());
            } else {
                remove.push(path.clone());
            }
        }
        if !checkout.is_empty() {
            for batch in path_batches(root, &checkout) {
                let mut args: Vec<OsString> = ["checkout", flag, "--"].map(OsString::from).into();
                args.extend(batch);
                self.operate(root, &args)?;
            }
            self.stage(root, &checkout)?;
        }
        if !sub_updates.is_empty() {
            for path in &sub_updates {
                if let Some(oid) = submodules.get(path) {
                    let rel = slash_path(root, path)?;
                    let info = joined_arg(&[
                        OsStr::new("160000,"),
                        OsStr::new(oid),
                        OsStr::new(","),
                        rel.as_os_str(),
                    ]);
                    let args: [OsString; 3] = ["update-index".into(), "--cacheinfo".into(), info];
                    self.operate(root, &args)?;
                }
            }
            self.update_submodules(root, &sub_updates)?;
        }
        if !remove.is_empty() {
            let sparse = self.sparse(root).then_some("--sparse");
            for batch in path_batches(root, &remove) {
                let mut args: Vec<OsString> = ["rm", "-f", "--quiet", "--ignore-unmatch"]
                    .map(OsString::from)
                    .into();
                if let Some(sparse) = sparse {
                    args.push(OsString::from(sparse));
                }
                args.push(OsString::from("--"));
                args.extend(batch);
                self.operate(root, &args)?;
            }
        }
        Ok(String::new())
    }

    pub(super) fn sparse(&self, root: &Path) -> bool {
        let cancel = Cancel::default();
        git_dir(root).is_some_and(|dir| dir.join("info/sparse-checkout").exists())
            && self.require_trust(root).is_ok()
            && self.turned_on(root, "core.sparseCheckout", &cancel)
            && self.version(root, &cancel) >= Some((2, 34))
    }

    pub(super) fn stage_sparse(&self, root: &Path, paths: &[PathBuf]) -> Result<String, String> {
        let (mut gone, mut present) = (Vec::new(), Vec::new());
        for path in paths {
            if std::fs::symlink_metadata(path).is_err_and(|e| is_absent(&e)) {
                gone.push(path.clone());
            } else {
                present.push(path.clone());
            }
        }
        let mut said = String::new();
        if !gone.is_empty() {
            for batch in path_batches(root, &gone) {
                let mut command = self.command(root);
                command
                    .args(["ls-files", "--deleted", "-z", "--"])
                    .args(batch);
                let deleted = self.run(&mut command, STATUS_TIMEOUT, &Cancel::default())?;
                if !deleted.is_empty() {
                    let args = ["update-index", "--force-remove", "-z", "--stdin"];
                    said = self.operate_fed(root, &args, deleted)?;
                }
            }
        }
        if !present.is_empty() {
            for batch in path_batches(root, &present) {
                let mut args: Vec<OsString> = ["add", "--all", "--sparse", "--"]
                    .map(OsString::from)
                    .into();
                args.extend(batch);
                said = self.operate(root, &args)?;
            }
        }
        Ok(said)
    }

    /// 把已删除的文件 `paths` 移出暂存区。
    pub fn stage_deletions(&self, root: &Path, paths: &[PathBuf]) -> Result<(), String> {
        let (mut gone, mut present) = (Vec::new(), Vec::new());
        for path in paths {
            let absent = match std::fs::symlink_metadata(path) {
                Ok(metadata) => metadata.is_dir(),
                Err(e) => is_absent(&e),
            };
            if absent {
                gone.push(slash_path(root, path)?);
            } else {
                present.push(path.clone());
            }
        }
        if !present.is_empty() {
            self.stage(root, &present)?;
        }
        if !gone.is_empty() {
            let args = ["update-index", "--force-remove", "-z", "--stdin"];
            self.operate_fed(root, &args, nul_separated(&gone))?;
        }
        Ok(())
    }

    /// 把子模块 `paths` 的工作区更新为父仓库暂存区记录的 gitlink 提交。
    pub fn update_submodules(&self, root: &Path, paths: &[PathBuf]) -> Result<(), String> {
        self.require_trust(root)?;
        if paths.is_empty() {
            return Ok(());
        }
        let cancel = Cancel::default();
        for batch in path_batches(root, paths) {
            let mut command = self.command(root);
            command
                .args(["submodule", "update", "--checkout", "--"])
                .args(batch);
            self.run(&mut command, OPERATION_TIMEOUT, &cancel)?;
        }
        Ok(())
    }

    /// 提交暂存区的内容，返回新提交号的前 7 位。
    pub fn commit(&self, root: &Path, message: &str, amend: bool) -> Result<String, String> {
        let options = CommitOptions {
            amend,
            ..CommitOptions::default()
        };
        self.commit_with(root, message, options)
    }

    /// 按 `options` 提交暂存区的内容，返回新提交号的前 7 位。
    pub fn commit_with(
        &self,
        root: &Path,
        message: &str,
        options: CommitOptions,
    ) -> Result<String, String> {
        self.commit_with_index(root, message, options, None)
    }

    /// Run a commit using an optional custom index file and return the short commit id.
    pub fn commit_with_index(
        &self,
        root: &Path,
        message: &str,
        options: CommitOptions,
        index: Option<&Path>,
    ) -> Result<String, String> {
        let CommitOptions {
            amend,
            sign_off,
            no_verify,
        } = options;
        self.require_trust(root)?;
        let mut command = self.command(root);
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        command.args(["commit", "--file=-", "--cleanup=whitespace"]);
        if amend {
            command.arg("--amend");
        }
        if sign_off {
            command.arg("--signoff");
        }
        if no_verify {
            command.arg("--no-verify");
        }
        self.run_commit(root, &mut command, message)?;
        self.short_head(root)
    }

    /// 把 `paths` 移出暂存区：暂存区中恢复成 `HEAD` 里的内容，工作区里的文件不变。
    pub fn unstage(&self, root: &Path, paths: &[PathBuf]) -> Result<(), String> {
        self.require_trust(root)?;
        if paths.is_empty() {
            return Ok(());
        }
        let cancel = Cancel::default();
        let born = self.born(root, &cancel);
        let sparse = (!born && self.sparse(root)).then_some("--sparse");
        for batch in path_batches(root, paths) {
            let mut command = self.command(root);
            if born {
                command.args(["reset", "--quiet", "--"]);
            } else {
                let args = ["rm", "--cached", "--force", "--quiet", "-r"];
                command
                    .args(args)
                    .args(sparse)
                    .args(["--ignore-unmatch", "--"]);
            }
            command.args(batch);
            self.run(&mut command, OPERATION_TIMEOUT, &cancel)?;
        }
        Ok(())
    }

    /// 返回这次提交会新增的行（不含开头的 `+`）。
    pub fn added_lines(
        &self,
        root: &Path,
        staged: bool,
        paths: &[PathBuf],
    ) -> Result<Vec<String>, String> {
        let cancel = Cancel::default();
        let mut added = Vec::new();
        for batch in path_batches(root, paths) {
            let mut command = self.command(root);
            command.args(["diff", "--no-color", "--no-ext-diff", "--unified=0"]);
            command.args(["--no-textconv", "--ignore-submodules=dirty"]);
            command.arg(if staged { "--cached" } else { "HEAD" });
            command.arg("--").args(batch);
            let stdout = self.run(&mut command, STATUS_TIMEOUT, &cancel)?;
            added.extend(added_in_diff(&String::from_utf8_lossy(&stdout)).map(str::to_owned));
        }
        Ok(added)
    }

    /// 仓库是否已经有提交（`HEAD` 指向一个提交）。
    pub(super) fn born(&self, root: &Path, cancel: &Cancel) -> bool {
        let mut command = self.command(root);
        command.args(["rev-parse", "--verify", "--quiet", "HEAD"]);
        self.run(&mut command, SHOW_TIMEOUT, cancel).is_ok()
    }

    /// 是否工作区里的文件 `path` 与暂存区中的内容相同。
    pub fn matches_index(&self, root: &Path, path: &Path) -> bool {
        let Ok(relative) = slash_path(root, path) else {
            return false;
        };
        let mut command = self.command(root);
        command.args(["--literal-pathspecs", "diff", "--quiet", "--no-ext-diff"]);
        command
            .arg("--ignore-submodules=dirty")
            .arg("--")
            .arg(relative);
        self.run(&mut command, STATUS_TIMEOUT, &Cancel::default())
            .is_ok()
    }

    /// 把 `content` 登记为文件 `path` 在暂存区中的内容，工作区里的文件不变。
    pub fn stage_content(&self, root: &Path, path: &Path, content: Vec<u8>) -> Result<(), String> {
        self.stage_contents(root, [(path, content)])
    }

    /// 依次登记各个文件的内容（见 [`Git::stage_content`]），仓库的设置只读一次。
    pub fn stage_contents<'a>(
        &self,
        root: &Path,
        files: impl IntoIterator<Item = (&'a Path, Vec<u8>)>,
    ) -> Result<(), String> {
        self.require_trust(root)?;
        let tracked = std::cell::OnceCell::new();
        (files.into_iter())
            .try_for_each(|(path, content)| self.stage_one(root, path, content, &tracked))
    }

    fn stage_one(
        &self,
        root: &Path,
        path: &Path,
        content: Vec<u8>,
        tracked: &std::cell::OnceCell<bool>,
    ) -> Result<(), String> {
        let cancel = Cancel::default();
        let relative = slash_path(root, path)?;
        let mut command = self.hash_object(root, &relative, &content, &cancel);
        command.stderr(Stdio::piped());
        let oid = match process::run(&mut command, content, STATUS_TIMEOUT, &cancel) {
            Ok(output) if output.status.success() => {
                String::from_utf8_lossy(&output.stdout).trim().to_owned()
            }
            Ok(output) => return Err(failure(&output.stderr)),
            Err(e) => return Err(describe(&e)),
        };
        let mode = self.file_mode(root, path, &relative, tracked, &cancel)?;
        let mut command = self.command(root);
        command
            .args(["update-index", "--add", "--cacheinfo"])
            .arg(joined_arg(&[
                OsStr::new(&format!("{mode},{oid},")),
                &relative,
            ]));
        self.run(&mut command, OPERATION_TIMEOUT, &cancel)?;
        Ok(())
    }

    fn hash_object(
        &self,
        root: &Path,
        relative: &OsStr,
        content: &[u8],
        cancel: &Cancel,
    ) -> Command {
        let kept = content
            .windows(2)
            .any(|w| w == b"\r\n")
            .then(|| self.stored_crlf(root, relative, cancel))
            .flatten();
        let mut command = self.command(root);
        match kept.as_deref() {
            Some("") => _ = command.args(["-c", "core.autocrlf=false"]),
            Some(text)
                if text.starts_with("text=auto") && !self.has_filter(root, relative, cancel) =>
            {
                command.args(["hash-object", "-w", "--stdin", "--no-filters"]);
                return command;
            }
            _ => {}
        }
        command
            .args(["hash-object", "-w", "--stdin"])
            .arg(joined_arg(&[OsStr::new("--path="), relative]));
        command
    }

    fn stored_crlf(&self, root: &Path, relative: &OsStr, cancel: &Cancel) -> Option<String> {
        let mut command = self.command(root);
        command
            .args(["--literal-pathspecs", "ls-files", "--eol", "--"])
            .arg(relative);
        let stdout = self.run(&mut command, SHOW_TIMEOUT, cancel).ok()?;
        let line = String::from_utf8_lossy(&stdout);
        let (columns, _) = line.split_once('\t')?;
        let (index, attributes) = columns.split_once("attr/")?;
        (index.starts_with("i/crlf") || index.starts_with("i/mixed"))
            .then(|| attributes.trim().to_owned())
    }

    fn has_filter(&self, root: &Path, relative: &OsStr, cancel: &Cancel) -> bool {
        let mut command = self.command(root);
        command
            .args(["check-attr", "-z", "filter", "ident"])
            .args(["working-tree-encoding", "--"])
            .arg(relative);
        self.run(&mut command, SHOW_TIMEOUT, cancel)
            .map_or(true, |stdout| {
                (stdout.split(|b| *b == 0).skip(2).step_by(3))
                    .any(|value| !matches!(value, b"unspecified" | b"unset"))
            })
    }

    /// 运行 `git commit`，提交信息由标准输入传入。
    pub(super) fn run_commit(
        &self,
        root: &Path,
        command: &mut Command,
        message: &str,
    ) -> Result<(), String> {
        command.stderr(Stdio::piped());
        let live = output::begin(root, &["commit"]);
        let watch: process::Watch = {
            let live = Arc::clone(&live);
            Arc::new(move |bytes: &[u8]| output::feed(&live, bytes))
        };
        let (input, cancel) = (message.as_bytes().to_vec(), Cancel::default());
        match process::run_watched(command, input, COMMIT_TIMEOUT, &cancel, Some(watch)) {
            Ok(output) => {
                let mut text = output.stderr;
                text.extend_from_slice(&output.stdout);
                output::finish(&live, output.status.code(), &text);
                if output.status.success() {
                    Ok(())
                } else {
                    Err(failure(&text))
                }
            }
            Err(e) => {
                let reason = describe(&e);
                output::finish(&live, None, reason.as_bytes());
                Err(reason)
            }
        }
    }

    fn short_head(&self, root: &Path) -> Result<String, String> {
        let mut command = self.command(root);
        command.args(["rev-parse", "--short", "HEAD"]);
        let oid = self.run(&mut command, SHOW_TIMEOUT, &Cancel::default())?;
        Ok(String::from_utf8_lossy(&oid).trim().to_owned())
    }

    /// 返回 `HEAD` 指向的提交；还没有提交过、`git` 运行失败时为 `None`。
    pub fn last_commit(&self, root: &Path) -> Option<LastCommit> {
        let mut command = self.command(root);
        command.args([
            "log",
            "-1",
            "--date=format-local:%Y-%m-%d %H:%M",
            "--format=%H%x00%ct%x00%ad%x00%B",
        ]);
        let stdout = self
            .run(&mut command, SHOW_TIMEOUT, &Cancel::default())
            .ok()?;
        let text = String::from_utf8_lossy(&stdout);
        let mut fields = text.splitn(4, '\0');
        let oid = fields.next()?.trim().to_owned();
        let time = fields.next()?.trim().parse().ok()?;
        let local = fields.next()?.to_owned();
        let message = fields.next()?.trim_end().to_owned();
        let subject = message.lines().next().unwrap_or_default().to_owned();
        (!oid.is_empty()).then_some(LastCommit {
            oid,
            subject,
            message,
            time,
            local,
        })
    }

    /// 撤销 `HEAD` 指向的提交 `oid`：分支退回上一个提交，这次提交的改动留在暂存区，工作区不动。
    pub fn undo_commit(&self, root: &Path, oid: &str) -> Result<(), String> {
        self.require_trust(root)?;
        let cancel = Cancel::default();
        let parents = self.parents(root, oid, &cancel)?;
        let mut command = self.command(root);
        command.args(["update-ref", "-m", "reset: undo commit"]);
        match parents.first() {
            Some(parent) => command.args(["HEAD", parent, oid]),
            None => command.args(["-d", "HEAD", oid]),
        };
        self.run(&mut command, SHOW_TIMEOUT, &cancel)?;
        Ok(())
    }

    pub(super) fn parents(
        &self,
        root: &Path,
        oid: &str,
        cancel: &Cancel,
    ) -> Result<Vec<String>, String> {
        let mut command = self.command(root);
        command.args(["cat-file", "commit", "--end-of-options", oid]);
        let stdout = self.run(&mut command, SHOW_TIMEOUT, cancel)?;
        Ok(commit_parents(&String::from_utf8_lossy(&stdout)))
    }

    /// 返回上一次提交的完整提交信息；还没有提交过、`git` 运行失败时为空字符串。
    pub fn last_message(&self, root: &Path) -> String {
        let mut command = self.command(root);
        command.args(["log", "-1", "--format=%B"]);
        match self.run(&mut command, SHOW_TIMEOUT, &Cancel::default()) {
            Ok(stdout) => String::from_utf8_lossy(&stdout).trim_end().to_owned(),
            Err(_) => String::new(),
        }
    }
}

/// 确认仓库 `root` 中恢复 `paths` 不会删除清单以外的文件。
fn keep_files_in_the_way(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    let restored: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let parents: HashSet<&Path> = (paths.iter())
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|at| *at != root && at.starts_with(root) && !restored.contains(at))
        .collect();
    let blocking = parents
        .into_iter()
        .filter(|at| std::fs::symlink_metadata(at).is_ok_and(|info| !info.is_dir()))
        .min();
    match blocking {
        Some(at) => {
            let name = at
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| at.display().to_string());
            Err(format!(
                "\"{name}\" is where a folder has to be restored. Move it somewhere else first."
            ))
        }
        None => Ok(()),
    }
}

pub(super) fn commit_parents(commit: &str) -> Vec<String> {
    commit
        .lines()
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.strip_prefix("parent "))
        .map(|oid| oid.trim().to_owned())
        .collect()
}

pub(super) fn added_in_diff(diff: &str) -> impl Iterator<Item = &str> {
    let mut in_hunk = false;
    diff.lines().filter_map(move |line| {
        if line.starts_with("diff ") {
            in_hunk = false;
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk {
            return line.strip_prefix('+');
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_from_restores_single_file_to_worktree_without_staging() {
        let Ok(git) = Git::find(&Shell::default()) else {
            return;
        };
        let dir = crate::test_util::scratch("restore-from");
        let root = dir.as_path();
        let run = |args: &[&str]| {
            let out = std::process::Command::new(&git.program)
                .current_dir(root)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {:?}", out.stderr);
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        run(&["init"]);
        run(&["config", "user.name", "Test"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "commit.gpgsign", "false"]);
        std::fs::write(root.join("a.txt"), "v1\n").unwrap();
        std::fs::write(root.join("b.txt"), "keep\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "first"]);
        let first = run(&["rev-parse", "HEAD"]);

        std::fs::write(root.join("a.txt"), "v2\n").unwrap();
        std::fs::write(root.join("b.txt"), "updated\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "second"]);

        git.restore_from(root, &first, &[root.join("a.txt")])
            .unwrap();
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "v1\n");
        assert_eq!(
            std::fs::read_to_string(root.join("b.txt")).unwrap(),
            "updated\n"
        );
        assert!(run(&["diff", "--cached", "--name-only"]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
