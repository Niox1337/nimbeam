//! 与当前分支的上游同步：拉取上游新增的提交，推送本地新增的提交。

use super::*;

/// [`Git::sync`] 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Synced {
    Done(String),
    NeedsForce(usize),
}

/// 拉取前未提交的更改在拉取完成后的去向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carried {
    Restored,
    Conflicted,
    Kept,
}

/// 同一次预览读出的提交与远端位置，强制推送时按此位置校验。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransferPreview {
    pub subjects: Vec<String>,
    pub total: usize,
    pub expected: Option<String>,
}

/// 推送的目标，用来算出会送出哪些提交（见 [`Git::outgoing`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outgoing<'a> {
    Upstream,
    Publish,
    To { remote: &'a str, branch: &'a str },
}

/// 各项操作所需的最低 `git` 版本：`switch`、`restore` 与 `--end-of-options` 自该版本起齐备。
pub const MINIMUM_VERSION: (u32, u32) = (2, 24);
const FORCE_IF_INCLUDES: (u32, u32) = (2, 30);
const MERGE_AUTOSTASH: (u32, u32) = (2, 27);

fn rebase_value(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" | "merges" | "m" | "interactive" | "i" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// 从 `git version` 的输出读出主、次版本号。
pub(super) fn parse_version(output: &str) -> Option<(u32, u32)> {
    let number = output.trim().strip_prefix("git version ")?;
    let mut parts = number.split(['.', ' ']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

impl Git {
    /// 与当前分支的上游同步。
    pub fn sync(&self, root: &Path, force: bool, rebase: Option<bool>) -> Result<Synced, String> {
        self.require_trust(root)?;
        let cancel = Cancel::default();
        self.operate(root, &["fetch"])?;
        let behind = self.count(root, &["HEAD..@{upstream}"], &cancel)?;
        let ahead = self.count(root, &["@{upstream}..HEAD"], &cancel)?;
        if ahead > 0 && behind > 0 && self.rewritten(root, &cancel)? {
            if !force {
                return Ok(Synced::NeedsForce(behind));
            }
            let mut args = vec!["push".to_owned(), "--force-with-lease".to_owned()];
            if self.version(root, &cancel) >= Some(FORCE_IF_INCLUDES) {
                args.push("--force-if-includes".to_owned());
            }
            args.extend(self.push_target(root, &cancel));
            return self.operate(root, &args).map(Synced::Done);
        }
        let mut summary = String::new();
        if behind > 0 {
            summary = self.pull(root, rebase)?;
        }
        if self.count(root, &["@{upstream}..HEAD"], &cancel)? > 0 {
            let mut args = vec!["push".to_owned()];
            args.extend(self.push_target(root, &cancel));
            summary = self.operate(root, &args)?;
        }
        Ok(Synced::Done(summary))
    }

    /// 从上游拉取。
    pub fn pull(&self, root: &Path, rebase: Option<bool>) -> Result<String, String> {
        let configured = rebase.is_none().then(|| self.pull_rebases(root)).flatten();
        let mut args = vec!["pull"];
        match (rebase, configured) {
            (Some(true), _) => args.push("--rebase"),
            (Some(false), _) | (None, None) => args.push("--no-rebase"),
            (None, Some(_)) => {}
        }
        if rebase.or(configured) == Some(true) || self.merge_autostash(root) {
            args.push("--autostash");
        }
        self.operate(root, &args)
    }

    fn merge_autostash(&self, root: &Path) -> bool {
        self.version(root, &Cancel::default()) >= Some(MERGE_AUTOSTASH)
    }

    /// 把本地分支 `branch` 快进到它的上游。
    pub fn fast_forward(&self, root: &Path, branch: &str) -> Result<String, String> {
        let (remote, merge) = self.upstream(root, branch)?;
        let spec = format!("{merge}:refs/heads/{branch}");
        self.operate(root, &["fetch", "--end-of-options", &remote, &spec])
    }

    /// 把 `head`（`HEAD` 或一个提交号）推送到远程 `remote` 的分支 `branch`。
    pub fn push_to(
        &self,
        root: &Path,
        (head, remote, branch): (&str, &str, &str),
        tags: bool,
        track: bool,
        expected: Option<&str>,
    ) -> Result<String, String> {
        self.require_trust(root)?;
        if remote.starts_with('-') || branch.starts_with('-') {
            return Err("This repository has no remote configured".to_owned());
        }
        let target = match branch.starts_with("refs/") {
            true => branch.to_owned(),
            false => format!("refs/heads/{branch}"),
        };
        let spec = format!("{head}:{target}");
        let mut args = vec!["push"];
        if tags {
            args.push("--tags");
        }
        if track {
            args.push("--set-upstream");
        }
        let lease = expected.map(|oid| format!("--force-with-lease={target}:{oid}"));
        args.extend(lease.as_deref());
        args.extend(["--end-of-options", remote, &spec]);
        self.operate(root, &args)
    }

    /// 推送本地分支 `branch`（不必是当前分支）。
    pub fn push_branch(&self, root: &Path, branch: &str, publish: bool) -> Result<String, String> {
        let (remote, target) = self.branch_destination(root, branch, publish)?;
        let source = format!("refs/heads/{branch}");
        let track = publish && target == source;
        self.push_to(root, (&source, &remote, &target), false, track, None)
    }

    /// 推送本地分支 `branch` 时的（远程，完整的目标引用）。
    pub fn branch_destination(
        &self,
        root: &Path,
        branch: &str,
        publish: bool,
    ) -> Result<(String, String), String> {
        if branch.starts_with('-') {
            return Err("This repository has no remote configured".to_owned());
        }
        let cancel = Cancel::default();
        if publish {
            let remote = self.publish_target(root, Some(branch))?;
            let target = self.configured_push(root, &remote, Some(branch), &cancel);
            let target = target.unwrap_or_else(|| format!("refs/heads/{branch}"));
            return Ok((remote, target));
        }
        let config = self.sync_config(root, &cancel);
        SyncConfig::parse(&config, branch)
            .branch_target(branch)
            .ok_or_else(|| format!("\"{branch}\" has no upstream branch"))
    }

    /// 返回最新一条储藏的提交号；没有储藏时为 `None`。
    pub fn stash_tip(&self, root: &Path) -> Option<String> {
        let mut command = self.command(root);
        command.args(["rev-parse", "-q", "--verify", "refs/stash"]);
        let stdout = self
            .run(&mut command, STATUS_TIMEOUT, &Cancel::default())
            .ok()?;
        Some(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// 是否工作区中有未合并（冲突）的文件；`git` 运行失败时按没有处理。
    pub fn has_unmerged(&self, root: &Path) -> bool {
        let mut command = self.command(root);
        command.args(["diff", "--name-only", "--diff-filter=U", "--no-ext-diff"]);
        command.arg("--ignore-submodules=dirty");
        self.run(&mut command, STATUS_TIMEOUT, &Cancel::default())
            .is_ok_and(|names| !names.trim_ascii().is_empty())
    }

    /// 返回拉取完成后未提交的更改的去向；`before` 是拉取前的 [`Git::stash_tip`]。
    pub fn carried(&self, root: &Path, before: Option<&str>) -> Carried {
        if self.has_unmerged(root) {
            return Carried::Conflicted;
        }
        if self.stash_tip(root).as_deref() != before {
            return Carried::Kept;
        }
        Carried::Restored
    }

    /// 返回把 `head` 推送到 `target` 会送出的提交。
    pub fn outgoing(
        &self,
        root: &Path,
        target: Outgoing<'_>,
        head: &str,
        limit: usize,
    ) -> Result<TransferPreview, String> {
        if head.starts_with('-') {
            return Err("You're not on a branch. Check out a branch first".to_owned());
        }
        let (range, expected) = match target {
            Outgoing::Upstream => (vec![format!("@{{upstream}}..{head}")], String::new()),
            Outgoing::Publish => (
                [head, "--not", "--remotes"].map(String::from).into(),
                String::new(),
            ),
            Outgoing::To { remote, branch } => {
                if remote.starts_with('-') || branch.starts_with('-') {
                    return Err("This repository has no remote configured".to_owned());
                }
                let expected = self.tracking_tip(root, remote, branch)?;
                let range = if expected.is_empty() {
                    vec![head.into(), "--not".into(), format!("--remotes={remote}")]
                } else {
                    vec![format!("{expected}..{head}")]
                };
                (range, expected)
            }
        };
        self.subjects(root, &range, limit, expected)
    }

    /// 以完整引用名读取远程跟踪分支。
    pub fn tracking_tip(&self, root: &Path, remote: &str, branch: &str) -> Result<String, String> {
        let branch = match branch.strip_prefix("refs/heads/") {
            Some(name) => name,
            None if branch.starts_with("refs/") => {
                return Err("This repository has no remote configured".to_owned());
            }
            None => branch,
        };
        let tracking = format!("refs/remotes/{remote}/{branch}");
        let mut command = self.command(root);
        command.args([
            "for-each-ref",
            "--count=1",
            "--format=%(refname) %(objectname)",
            &tracking,
        ]);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, &Cancel::default())?;
        let line = String::from_utf8_lossy(&stdout);
        Ok(match line.trim().split_once(' ') {
            Some((name, oid)) if name == tracking => oid.to_owned(),
            _ => String::new(),
        })
    }

    fn subjects(
        &self,
        root: &Path,
        range: &[String],
        limit: usize,
        expected: String,
    ) -> Result<TransferPreview, String> {
        let cancel = Cancel::default();
        let total = self.count(root, range, &cancel)?;
        let mut command = self.command(root);
        let count = format!("--max-count={limit}");
        let args = ["log", "--no-show-signature", "--format=%s", &count];
        command.args(args).args(range);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, &cancel)?;
        let subjects = String::from_utf8_lossy(&stdout);
        Ok(TransferPreview {
            subjects: subjects.lines().map(str::to_owned).collect(),
            total,
            expected: Some(expected),
        })
    }

    /// 返回 `root` 所在系统中 `git` 的主、次版本号；读不出时为 `None`。
    pub fn version(&self, root: &Path, cancel: &Cancel) -> Option<(u32, u32)> {
        let mut command = self.command(root);
        command.arg("version");
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel).ok()?;
        parse_version(&String::from_utf8_lossy(&stdout))
    }

    fn count(
        &self,
        root: &Path,
        range: &[impl AsRef<OsStr>],
        cancel: &Cancel,
    ) -> Result<usize, String> {
        let mut command = self.command(root);
        command.args(["rev-list", "--count"]).args(range);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        Ok(String::from_utf8_lossy(&stdout).trim().parse().unwrap_or(0))
    }

    /// 返回拉取当前分支时配置的方式。
    pub fn pull_rebases(&self, root: &Path) -> Option<bool> {
        let cancel = Cancel::default();
        let branch = self.current_branch(root, &cancel).unwrap_or_default();
        let values = self.sync_config(root, &cancel);
        SyncConfig::parse(&values, &branch).pull_rebase
    }

    fn head_ref(&self, root: &Path, cancel: &Cancel) -> Result<String, String> {
        let mut command = self.command(root);
        command.args(["symbolic-ref", "--quiet", "HEAD"]);
        let branch = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        Ok(String::from_utf8_lossy(&branch)
            .trim_end_matches(['\n', '\r'])
            .to_owned())
    }

    /// 返回当前分支的名字；分离头指针时为 `None`。
    pub fn current_branch(&self, root: &Path, cancel: &Cancel) -> Option<String> {
        self.head_ref(root, cancel)
            .ok()?
            .strip_prefix("refs/heads/")
            .map(str::to_owned)
    }

    pub(super) fn push_target(&self, root: &Path, cancel: &Cancel) -> Vec<String> {
        let Some((remote, target)) = self.upstream_push(root, cancel) else {
            return Vec::new();
        };
        vec![
            "--end-of-options".to_owned(),
            remote,
            format!("HEAD:{target}"),
        ]
    }

    fn upstream_push(&self, root: &Path, cancel: &Cancel) -> Option<(String, String)> {
        let branch = self.current_branch(root, cancel)?;
        upstream_target(&self.sync_config(root, cancel), &branch)
    }

    fn sync_config(&self, root: &Path, cancel: &Cancel) -> String {
        let pattern = concat!(
            r"^(push\.default|remote\.(pushdefault|.*\.push)",
            r"|branch\..*\.(remote|merge|pushremote|rebase)|pull\.rebase)$"
        );
        let mut command = self.command(root);
        command.args(["config", "-z", "--get-regexp", pattern]);
        let stdout = self
            .run(&mut command, STATUS_TIMEOUT, cancel)
            .unwrap_or_default();
        String::from_utf8_lossy(&stdout).into_owned()
    }

    pub(super) fn configured_push(
        &self,
        root: &Path,
        remote: &str,
        branch: Option<&str>,
        cancel: &Cancel,
    ) -> Option<String> {
        let branch = match branch {
            Some(branch) => branch.to_owned(),
            None => self.current_branch(root, cancel)?,
        };
        let mut command = self.command(root);
        command.args(["config", "--get-all", &format!("remote.{remote}.push")]);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel).ok()?;
        refspec_target(String::from_utf8_lossy(&stdout).lines(), &branch)
    }

    /// 返回发布分支 `branch` 时使用的远程。
    pub fn publish_target(&self, root: &Path, branch: Option<&str>) -> Result<String, String> {
        let cancel = Cancel::default();
        let remotes = self.remotes(root, &cancel)?;
        let mut usable = remotes.iter().filter(|r| !r.starts_with('-'));
        let first = usable
            .next()
            .ok_or_else(|| "This repository has no remote configured".to_owned())?;
        if usable.next().is_none() {
            return Ok(first.clone());
        }
        let current;
        let branch = match branch {
            Some(branch) => branch,
            None => {
                current = self.current_branch(root, &cancel).unwrap_or_default();
                &current
            }
        };
        let config = self.sync_config(root, &cancel);
        SyncConfig::parse(&config, branch)
            .publish_remote(&remotes)
            .ok_or_else(|| "This repository has no remote configured".to_owned())
    }

    /// 返回推送当前分支实际推到的（远程，目标）。
    pub fn push_destination(&self, root: &Path, publish: Option<&str>) -> Option<(String, String)> {
        let cancel = Cancel::default();
        if let Some(remote) = publish {
            let target = self.configured_push(root, remote, None, &cancel)?;
            return short_destination(remote.to_owned(), target);
        }
        let branch = self.current_branch(root, &cancel)?;
        let values = self.sync_config(root, &cancel);
        let config = SyncConfig::parse(&values, &branch);
        let publish = if config.remote.is_none() {
            config.publish_remote(&self.remotes(root, &cancel).ok()?)
        } else {
            None
        };
        config.destination(&branch, publish.as_deref())
    }

    fn upstream(&self, root: &Path, branch: &str) -> Result<(String, String), String> {
        let values = self.sync_config(root, &Cancel::default());
        let config = SyncConfig::parse(&values, branch);
        let (Some(remote), Some(merge)) = (config.remote, config.merge) else {
            return Err(format!("\"{branch}\" has no upstream branch"));
        };
        if [branch, remote, merge].iter().any(|s| s.starts_with('-')) {
            return Err("This repository has no remote configured".to_owned());
        }
        Ok((remote.to_owned(), merge.to_owned()))
    }

    fn rewritten(&self, root: &Path, cancel: &Cancel) -> Result<bool, String> {
        let branch = self.head_ref(root, cancel)?;

        let mut command = self.command(root);
        command
            .args(["log", "--walk-reflogs", "--format=%H", "--end-of-options"])
            .arg(&branch)
            .arg("--");
        let history = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        let input: Vec<u8> = String::from_utf8_lossy(&history)
            .lines()
            .filter(|oid| !oid.is_empty())
            .flat_map(|oid| format!("^{oid}\n").into_bytes())
            .collect();

        let mut command = self.command(root);
        command
            .args(["rev-list", "--count", "@{upstream}", "^HEAD", "--stdin"])
            .stderr(Stdio::piped());
        match process::run(&mut command, input, STATUS_TIMEOUT, cancel) {
            Ok(output) if output.status.success() => {
                Ok(String::from_utf8_lossy(&output.stdout).trim() == "0")
            }
            Ok(output) => Err(failure(&output.stderr)),
            Err(e) => Err(describe(&e)),
        }
    }
}

pub(super) fn upstream_target(config: &str, branch: &str) -> Option<(String, String)> {
    let config = SyncConfig::parse(config, branch);
    let remote = config.remote?;
    let pushes_to = config.push_remote.or(config.push_default).unwrap_or(remote);
    if let Some(target) = config.configured(pushes_to, branch) {
        return (pushes_to != "." && !pushes_to.starts_with('-'))
            .then(|| (pushes_to.to_owned(), target));
    }
    let merge = config.merge?;
    let upstream = merge.strip_prefix("refs/heads/")?;
    (config.mode.is_none()
        && upstream != branch
        && pushes_to == remote
        && remote != "."
        && !remote.starts_with('-'))
    .then(|| (remote.to_owned(), merge.to_owned()))
}

fn short_destination(remote: String, target: String) -> Option<(String, String)> {
    let target = target
        .strip_prefix("refs/heads/")
        .map(str::to_owned)
        .unwrap_or(target);
    (remote != ".").then_some((remote, target))
}

struct SyncConfig<'a> {
    remote: Option<&'a str>,
    merge: Option<&'a str>,
    push_remote: Option<&'a str>,
    push_default: Option<&'a str>,
    pull_rebase: Option<bool>,
    mode: Option<&'a str>,
    specs: Vec<(&'a str, &'a str)>,
}

impl<'a> SyncConfig<'a> {
    fn parse(config: &'a str, branch: &str) -> Self {
        let prefix = format!("branch.{branch}.");
        let (mut rebase, mut pull) = (None, None);
        let (mut remote, mut merge, mut push_remote, mut push_default) = (None, None, None, None);
        let (mut mode, mut specs) = (None, Vec::new());
        for (name, value) in config.split('\0').filter_map(|e| e.split_once('\n')) {
            match name {
                "push.default" => mode = Some(value),
                "remote.pushdefault" => push_default = Some(value),
                "pull.rebase" => pull = Some(value),
                _ if name.starts_with(&prefix) => match &name[prefix.len()..] {
                    "pushremote" => push_remote = Some(value),
                    "remote" => remote = Some(value),
                    "merge" => merge = Some(value),
                    "rebase" => rebase = Some(value),
                    _ => {}
                },
                _ => {
                    let pushed = name
                        .strip_prefix("remote.")
                        .and_then(|n| n.strip_suffix(".push"));
                    specs.extend(pushed.map(|remote| (remote, value)));
                }
            }
        }
        Self {
            remote,
            merge,
            push_remote,
            push_default,
            pull_rebase: rebase.or(pull).and_then(rebase_value),
            mode,
            specs,
        }
    }

    fn publish_remote(&self, remotes: &[String]) -> Option<String> {
        let mut usable = remotes.iter().filter(|name| !name.starts_with('-'));
        [
            self.push_remote,
            self.push_default,
            self.remote,
            Some("origin"),
        ]
        .into_iter()
        .flatten()
        .find_map(|name| usable.clone().find(|r| r.as_str() == name))
        .or_else(|| usable.next())
        .cloned()
    }

    fn branch_target(&self, branch: &str) -> Option<(String, String)> {
        let remote = self.remote?;
        let pushes_to = self.push_remote.or(self.push_default).unwrap_or(remote);
        if pushes_to.starts_with('-') {
            return None;
        }
        let same = || format!("refs/heads/{branch}");
        let target = match (self.configured(pushes_to, branch), self.mode) {
            (Some(target), _) => target,
            _ if pushes_to != remote => same(),
            (None, Some("current" | "matching")) => same(),
            (None, Some("nothing")) => return None,
            (None, _) => self.merge?.to_owned(),
        };
        Some((pushes_to.to_owned(), target))
    }

    fn destination(&self, branch: &str, publish: Option<&str>) -> Option<(String, String)> {
        if branch.is_empty() || branch.starts_with('-') {
            return None;
        }
        let (remote, target) = if self.remote.is_some() {
            self.branch_target(branch)?
        } else {
            let remote = publish?;
            let target = self
                .configured(remote, branch)
                .unwrap_or_else(|| format!("refs/heads/{branch}"));
            (remote.to_owned(), target)
        };
        short_destination(remote, target)
    }

    fn configured(&self, remote: &str, branch: &str) -> Option<String> {
        let own = self.specs.iter().filter(|(r, _)| *r == remote);
        refspec_target(own.map(|(_, spec)| *spec), branch)
    }
}

pub(super) fn refspec_target<'a>(
    specs: impl IntoIterator<Item = &'a str>,
    branch: &str,
) -> Option<String> {
    let full = format!("refs/heads/{branch}");
    specs.into_iter().find_map(|spec| {
        let spec = spec.trim_ascii();
        let (src, dst) = spec.strip_prefix('+').unwrap_or(spec).split_once(':')?;
        if src.is_empty() || src.starts_with('^') || dst.is_empty() {
            return None;
        }
        match (src.split_once('*'), dst.split_once('*')) {
            (Some((head, tail)), Some((before, after))) => {
                let name = full.strip_prefix(head)?.strip_suffix(tail)?;
                Some(format!("{before}{name}{after}"))
            }
            (None, None) => ["HEAD", "@", branch, &full]
                .contains(&src)
                .then(|| dst.to_owned()),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests;
