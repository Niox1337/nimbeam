//! Git 模块的底层：找到系统里的 `git`，运行 `git status` 并解析结果，取文件在暂存区或提交里的内容。
//!
//! 只调用 `git` 命令，不链接 Git 的库，用户的 hooks、全局配置、凭据助手都仍然生效；界面线程不调用这
//! 里的函数。仓库自己的配置（`.git/config`、hooks）可能来自不可信的压缩包或共享盘，可以指定 `git`
//! 要运行的命令：用户信任该仓库（[`Git::trust`]）之前不运行 fsmonitor 和过滤器，会改动仓库的操作一
//! 律拒绝，依据见 [`Risks`]。

mod commit;
mod contents;
mod discover;
mod history;
mod line_counts;
mod locate;
mod msys;
pub mod output;
mod parse;
mod pathspec;
mod sync;
mod trust;
mod worktree;

pub use contents::{SubmoduleCommits, VersionContent};
pub use discover::{
    are_repositories, find_repositories, find_root, is_repository, nested_repositories,
    repository_presence, scan_repositories,
};
pub use line_counts::{LineCounts, UntrackedLines};
pub use locate::find_git_in_path;
pub use output::{on_output, output_since, output_snapshot, output_text};
pub use parse::parse_status;
pub use sync::{Carried, MINIMUM_VERSION, Outgoing, Synced, TransferPreview};
pub use trust::*;
pub use worktree::*;

use parse::*;
use pathspec::{merge_folders, nul_separated, path_batches};

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::hash::Fnv;
use crate::process::{self, Cancel, RunError};
use crate::shell::Shell;

/// `git status` 最长的运行时间（30 秒）。
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(30);
/// 取文件内容最长的运行时间（10 秒）。
pub const SHOW_TIMEOUT: Duration = Duration::from_secs(10);
/// 提交最长的运行时间（10 分钟）：提交前的 hooks 可能要运行测试、格式检查。
pub const COMMIT_TIMEOUT: Duration = Duration::from_secs(600);
/// 获取、拉取、推送、合并、变基这类操作最长的运行时间（10 分钟）。
pub const OPERATION_TIMEOUT: Duration = Duration::from_secs(600);
/// 检查 macOS 开发者工具是否已安装的最长时间（5 秒）。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// 决定 `git` 作用于哪个仓库、暂存区和对象库的环境变量，运行 `git` 时不从环境继承。
const REPOSITORY_ENV: [&str; 13] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// `HEAD` 指向的提交。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCommit {
    pub oid: String,
    pub subject: String,
    pub message: String,
    pub time: i64,
    pub local: String,
}

/// 提交时的选项，见 [`Git::commit_with`]。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommitOptions {
    pub amend: bool,
    pub sign_off: bool,
    pub no_verify: bool,
}

/// 一个分支。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub remote: bool,
    pub current: bool,
    pub upstream: Option<String>,
    pub gone: bool,
    pub oid: String,
    pub time: i64,
    pub local: String,
    pub ahead: u16,
    pub behind: u16,
}

impl Branch {
    /// 明确区分同名本地分支、远程分支和标签。
    pub fn full_ref(&self) -> String {
        let kind = if self.remote { "remotes" } else { "heads" };
        format!("refs/{kind}/{}", self.name)
    }
}

/// 一次提交改动的一个文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitFile {
    pub path: PathBuf,
    pub from: Option<PathBuf>,
    pub change: Change,
    pub lines: Option<(usize, usize)>,
}

/// 一个文件相对于某个版本的变化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Change {
    Deleted,
    Untracked,
    Added,
    Renamed,
    Modified,
    Conflicted,
}

impl Change {
    pub fn letter(self) -> char {
        match self {
            Change::Deleted => 'D',
            Change::Untracked => 'U',
            Change::Added => 'A',
            Change::Renamed => 'R',
            Change::Modified => 'M',
            Change::Conflicted => '!',
        }
    }

    fn from_code(code: u8) -> Option<Change> {
        match code {
            b'M' | b'T' => Some(Change::Modified),
            b'A' | b'C' => Some(Change::Added),
            b'D' => Some(Change::Deleted),
            b'R' => Some(Change::Renamed),
            b'U' => Some(Change::Conflicted),
            _ => None,
        }
    }
}

/// 状态里的一个文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub from: Option<PathBuf>,
    pub staged: Option<Change>,
    pub unstaged: Option<Change>,
    pub is_dir: bool,
    pub is_submodule: bool,
}

impl Entry {
    pub fn untracked(&self) -> bool {
        self.unstaged == Some(Change::Untracked)
    }

    pub fn conflicted(&self) -> bool {
        self.staged == Some(Change::Conflicted) || self.unstaged == Some(Change::Conflicted)
    }

    pub fn unstaged_from(&self) -> Option<&PathBuf> {
        self.from
            .as_ref()
            .filter(|_| self.staged != Some(Change::Renamed))
    }

    pub fn staged_deletion(&self) -> bool {
        self.staged == Some(Change::Deleted) && self.unstaged.is_none()
    }

    pub fn shown(&self) -> Change {
        match (self.staged, self.unstaged) {
            (Some(a), Some(b)) => a.max(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => Change::Modified,
        }
    }
}

/// `HEAD` 指向哪里。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    Branch(String),
    Detached(String),
}

/// `git status` 最多读取的有变化的文件数（个）。
pub const STATUS_LIMIT: usize = 10_000;

/// 解决整个文件冲突时采用哪一侧的版本。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConflictSide {
    Ours,
    Theirs,
}

/// 一次 `git status` 的结果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub head: Option<Head>,
    pub oid: Option<String>,
    pub user_email: String,
    pub ahead: u32,
    pub behind: u32,
    pub entries: Vec<Entry>,
    pub line_counts: LineCounts,
    pub ignored: Vec<PathBuf>,
    pub operation: Option<Operation>,
    pub stopped_at: Option<String>,
    pub message: Option<String>,
    pub progress: Option<(u32, u32)>,
    pub rebase_head: Option<String>,
    pub truncated: bool,
    pub unmarked: HashSet<PathBuf>,
    pub git_dir: Option<PathBuf>,
    pub nested: Vec<PathBuf>,
}

/// 停下来等用户处理冲突的操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Operation {
    pub fn label(self) -> &'static str {
        match self {
            Operation::Merge => "Merge",
            Operation::Rebase => "Rebase",
            Operation::CherryPick => "Cherry-Pick",
            Operation::Revert => "Revert",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Operation::Merge => "merge",
            Operation::Rebase => "rebase",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
        }
    }

    fn stopped_at(self, git_dir: &Path) -> Option<String> {
        let name = match self {
            Operation::Merge => "MERGE_HEAD",
            Operation::CherryPick => "CHERRY_PICK_HEAD",
            Operation::Revert => "REVERT_HEAD",
            Operation::Rebase => return None,
        };
        std::fs::read_to_string(git_dir.join(name)).ok()
    }

    fn message(self, git_dir: &Path) -> Option<String> {
        if self == Operation::Rebase {
            return None;
        }
        let text = std::fs::read_to_string(git_dir.join("MERGE_MSG")).ok()?;
        if self == Operation::CherryPick {
            return Some(without_conflict_list(&text).trim().to_owned());
        }
        let kept: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        Some(kept.join("\n").trim().to_owned())
    }

    /// 从仓库目录 `git_dir` 里的标记文件看出正在进行的操作。
    pub fn detect(git_dir: &Path) -> Option<Operation> {
        let markers = [
            ("rebase-merge", true, Operation::Rebase),
            ("rebase-apply", true, Operation::Rebase),
            ("MERGE_HEAD", false, Operation::Merge),
            ("CHERRY_PICK_HEAD", false, Operation::CherryPick),
            ("REVERT_HEAD", false, Operation::Revert),
        ];
        for (name, dir, operation) in markers {
            if let Ok(meta) = std::fs::metadata(git_dir.join(name)) {
                let present = if dir { meta.is_dir() } else { meta.is_file() };
                if present {
                    return Some(operation);
                }
            }
        }
        let todo = std::fs::read(git_dir.join("sequencer/todo")).ok()?;
        match todo.split(|&b| b == b' ').next()? {
            b"pick" => Some(Operation::CherryPick),
            b"revert" => Some(Operation::Revert),
            _ => None,
        }
    }
}

fn rebase_progress(git_dir: &Path) -> Option<(u32, u32)> {
    let number = |path: PathBuf| -> Option<u32> {
        let text = std::fs::read_to_string(path).ok()?;
        text.trim().parse().ok()
    };
    let layouts = [
        ("rebase-merge", "msgnum", "end"),
        ("rebase-apply", "next", "last"),
    ];
    layouts.into_iter().find_map(|(dir, at, total)| {
        let dir = git_dir.join(dir);
        Some((number(dir.join(at))?, number(dir.join(total))?))
    })
}

fn rebase_head(git_dir: &Path) -> Option<String> {
    let clean = |rel: &str| {
        let text = std::fs::read_to_string(git_dir.join(rel)).ok()?;
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    let branch = ["rebase-merge/head-name", "rebase-apply/head-name"]
        .into_iter()
        .find_map(clean)
        .and_then(|raw| {
            (raw != "detached HEAD")
                .then(|| raw.strip_prefix("refs/heads/").unwrap_or(&raw).to_owned())
        });
    let commit = [
        "REBASE_HEAD",
        "rebase-merge/stopped-sha",
        "rebase-apply/original-commit",
    ]
    .into_iter()
    .find_map(clean)
    .and_then(|oid| short_hash(&oid).map(str::to_owned));
    match (branch, commit) {
        (Some(branch), Some(commit)) => Some(format!("{branch} · {commit}")),
        (Some(branch), None) => Some(branch),
        (None, Some(commit)) => Some(commit),
        (None, None) => None,
    }
}

fn short_hash(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    is_commit_hash(trimmed).then(|| &trimmed[..trimmed.len().min(7)])
}

fn merge_target_from_message(message: &str) -> Option<String> {
    let line = message.lines().next()?.trim();
    let rest = line.strip_prefix("Merge ")?;
    let (_, after_quote) = rest.split_once('\'')?;
    let (target, _) = after_quote.split_once('\'')?;
    (!target.is_empty()).then(|| target.to_owned())
}

/// 仓库 `root` 的 `.git` 目录：工作树和子模块里 `.git` 是一个内容为 `gitdir: <路径>` 的文件。
pub fn git_dir(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let target = text.trim().strip_prefix("gitdir:")?.trim();
    Some(root.join(target))
}

/// 仓库共用的 `git` 目录：工作树（`git worktree`）的 `.git` 文件指向它自己的目录，hooks、
/// 各工作树的记录（`worktrees/`）在那里的 `commondir` 所指的目录里。
pub fn git_common_dir(root: &Path) -> Option<PathBuf> {
    let dir = git_dir(root)?;
    Some(trust::common_dir(&dir).unwrap_or(dir))
}

impl Status {
    pub fn conflict_targets(&self) -> [Option<String>; 2] {
        let head_label = || match &self.head {
            Some(Head::Branch(name)) if !name.is_empty() => Some(name.clone()),
            Some(Head::Detached(short)) if !short.is_empty() => Some(format!("HEAD · {short}")),
            _ => self
                .oid
                .as_deref()
                .and_then(short_hash)
                .map(|s| format!("HEAD · {s}")),
        };
        let stopped = || {
            self.stopped_at
                .as_deref()
                .and_then(short_hash)
                .map(str::to_owned)
        };
        match self.operation {
            Some(Operation::Rebase) => {
                let ours = self
                    .oid
                    .as_deref()
                    .and_then(short_hash)
                    .map(|s| format!("HEAD · {s}"))
                    .or_else(|| Some("HEAD".to_owned()));
                [ours, self.rebase_head.clone()]
            }
            Some(Operation::Merge) => {
                let theirs = self
                    .message
                    .as_deref()
                    .and_then(merge_target_from_message)
                    .or_else(stopped);
                [head_label(), theirs]
            }
            Some(Operation::CherryPick | Operation::Revert) => [head_label(), stopped()],
            None => [head_label(), None],
        }
    }

    pub fn decorations(&self, root: &Path) -> HashMap<PathBuf, Change> {
        let mut map: HashMap<PathBuf, Change> = HashMap::new();
        for entry in &self.entries {
            let shown = entry.shown();
            map.insert(entry.path.clone(), shown);
            if shown == Change::Deleted {
                continue;
            }
            for dir in entry.path.ancestors().skip(1) {
                if dir == root || !dir.starts_with(root) {
                    break;
                }
                match map.entry(dir.to_path_buf()) {
                    std::collections::hash_map::Entry::Occupied(slot) if *slot.get() >= shown => {
                        break;
                    }
                    std::collections::hash_map::Entry::Occupied(mut slot) => {
                        slot.insert(shown);
                    }
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(shown);
                    }
                }
            }
        }
        map
    }
}

/// 找不到可用的 `git` 的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    NotInstalled,
    NotFound(String),
    NoDeveloperTools,
}

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unavailable::NotInstalled => f.write_str("Git not found. Install Git, or check PATH"),
            Unavailable::NotFound(program) => {
                write!(f, "The configured Git program \"{program}\" was not found")
            }
            Unavailable::NoDeveloperTools => {
                f.write_str("Command Line Developer Tools aren't installed")
            }
        }
    }
}

/// 系统里可用的 `git`。
#[derive(Debug, Clone)]
pub struct Git {
    program: PathBuf,
    msys: bool,
    shell: Shell,
    trust: Arc<Mutex<Trust>>,
}

#[derive(Default)]
struct Control {
    cancel: Cancel,
    watch: Option<process::Watch>,
}

impl Git {
    /// Share an existing trust table across Git instances.
    #[must_use]
    pub fn with_shared_trust(mut self, trust: Arc<Mutex<Trust>>) -> Self {
        self.trust = trust;
        self
    }

    /// Return the resolved path of the git executable.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// 在仓库 `root` 里运行 `git status`。
    pub fn status(&self, root: &Path, cancel: &Cancel) -> Result<Status, String> {
        let (_, email) = self.inspect_with(root, cancel)?;
        let mut command = self.command(root);
        command.args([
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
            "--ignored=matching",
            "--ignore-submodules=dirty",
        ]);
        let dir = git_dir(root);
        let operation = dir.as_deref().and_then(Operation::detect);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        let mut status = parse_status(&stdout, root)
            .ok_or_else(|| "Couldn't read the output of git status".to_owned())?;
        if operation == Some(Operation::Rebase)
            && let Some(dir) = dir.as_deref()
        {
            status.progress = rebase_progress(dir);
            status.rebase_head = rebase_head(dir);
        }
        if let Some((dir, operation)) = dir.as_deref().zip(operation) {
            status.stopped_at = operation.stopped_at(dir);
            status.message = operation.message(dir);
        }
        status.user_email = email;
        (status.git_dir, status.operation) = (dir, operation);
        status.nested = nested_repositories(&mut status.entries);
        Ok(status)
    }

    pub fn continue_operation(&self, root: &Path, operation: Operation) -> Result<String, String> {
        self.operate(root, &[operation.command(), "--continue"])
    }

    pub fn skip_operation(&self, root: &Path, operation: Operation) -> Result<String, String> {
        self.operate(root, &[operation.command(), "--skip"])
    }

    pub fn abort_operation(&self, root: &Path, operation: Operation) -> Result<String, String> {
        self.operate(root, &[operation.command(), "--abort"])
    }

    /// 本地和远程分支，本地的在前，各自按名字排列。
    pub fn branches(&self, root: &Path, cancel: &Cancel) -> Result<Vec<Branch>, String> {
        let mut command = self.command(root);
        command.args([
            "for-each-ref",
            "--format=%(refname)%00%(HEAD)%00%(upstream:short)%00%(objectname)\
             %00%(committerdate:unix)%00%(committerdate:format-local:%Y-%m-%d %H:%M)\
             %00%(upstream:track,nobracket)",
            "refs/heads",
            "refs/remotes",
        ]);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        Ok(parse_branches(&String::from_utf8_lossy(&stdout)))
    }

    /// 返回仓库配置的远程名。
    pub fn remotes(&self, root: &Path, cancel: &Cancel) -> Result<Vec<String>, String> {
        let mut command = self.command(root);
        command.arg("remote");
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        Ok(String::from_utf8_lossy(&stdout)
            .lines()
            .map(str::trim)
            .filter(|remote| !remote.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// 返回 `root` 所在仓库的公共 Git 目录。
    pub fn common_dir(&self, root: &Path, cancel: &Cancel) -> Result<PathBuf, String> {
        let mut command = self.command(root);
        command.args(["rev-parse", "--git-common-dir"]);
        let stdout = self.run(&mut command, STATUS_TIMEOUT, cancel)?;
        Ok(root.join(String::from_utf8_lossy(&stdout).trim()))
    }

    /// 在仓库 `root` 里运行会改动仓库的 `git` 操作 `args`，返回 `git` 的结论。
    pub fn operate<S: AsRef<OsStr>>(&self, root: &Path, args: &[S]) -> Result<String, String> {
        self.operate_fed(root, args, Vec::new())
    }

    fn operate_fed<S: AsRef<OsStr>>(
        &self,
        root: &Path,
        args: &[S],
        input: Vec<u8>,
    ) -> Result<String, String> {
        if let Err(refused) = self.require_trust(root) {
            output::record(root, args, None, refused.as_bytes());
            return Err(refused);
        }
        self.run_prepared(root, args, input, OPERATION_TIMEOUT, |_| {})
    }

    /// 把 `paths` 的当前状态加入暂存区（`git add --all`），已删除的文件记为删除。
    pub fn stage(&self, root: &Path, paths: &[PathBuf]) -> Result<String, String> {
        if self.sparse(root) {
            return self.stage_sparse(root, paths);
        }
        let mut said = String::new();
        for batch in path_batches(root, paths) {
            let mut args: Vec<OsString> = ["add", "--all", "--"].map(OsString::from).into();
            args.extend(batch);
            said = self.operate(root, &args)?;
        }
        Ok(said)
    }

    /// 储藏 `paths` 的改动（含未跟踪的文件）。
    pub fn stash_paths(
        &self,
        root: &Path,
        message: &str,
        paths: &[PathBuf],
    ) -> Result<String, String> {
        let mut args: Vec<OsString> = ["stash", "push", "--include-untracked"]
            .map(OsString::from)
            .into();
        if !message.is_empty() {
            args.extend(["--message", message].map(OsString::from));
        }
        let mut batches = path_batches(root, paths);
        if batches.len() > 1 {
            let status = self.status(root, &Cancel::default())?;
            let changed: Vec<PathBuf> = (status.entries.into_iter())
                .flat_map(|e| std::iter::once(e.path).chain(e.from))
                .collect();
            batches = path_batches(root, &merge_folders(root, paths, &changed));
        }
        if let [batch] = &batches[..] {
            args.push("--".into());
            args.extend(batch.iter().cloned());
            return self.operate(root, &args);
        }
        if cfg!(windows) {
            return Err("Too many files are selected to stash at once on Windows. Select whole folders, or stash in several parts.".to_owned());
        }
        let specs: Vec<OsString> = batches.into_iter().flatten().collect();
        args.extend(["--pathspec-from-file=-", "--pathspec-file-nul"].map(OsString::from));
        self.operate_fed(root, &args, nul_separated(&specs))
    }

    fn run_prepared<S: AsRef<OsStr>>(
        &self,
        root: &Path,
        args: &[S],
        input: Vec<u8>,
        timeout: Duration,
        prepare: impl FnOnce(&mut Command),
    ) -> Result<String, String> {
        self.run_controlled(root, args, input, timeout, prepare, Control::default())
    }

    fn run_controlled<S: AsRef<OsStr>>(
        &self,
        root: &Path,
        args: &[S],
        input: Vec<u8>,
        timeout: Duration,
        prepare: impl FnOnce(&mut Command),
        control: Control,
    ) -> Result<String, String> {
        let online = online(args.iter().map(AsRef::as_ref));
        let mut command = self.command_with(root, online);
        prepare(&mut command);
        command.args(args).stderr(Stdio::piped());
        let live = output::begin(root, args);
        let watch: process::Watch = {
            let live = Arc::clone(&live);
            let extra = control.watch;
            Arc::new(move |bytes: &[u8]| {
                output::feed(&live, bytes);
                if let Some(extra) = &extra {
                    extra(bytes);
                }
            })
        };
        let cancel = &control.cancel;
        match process::run_watched(&mut command, input, timeout, cancel, Some(watch)) {
            Ok(output) => {
                let mut text = output.stderr;
                text.extend_from_slice(&output.stdout);
                output::finish(&live, output.status.code(), &text);
                if output.status.success() {
                    Ok(summary(&text))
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

    /// 推送当前分支。
    pub fn push(&self, root: &Path, has_upstream: bool) -> Result<String, String> {
        self.require_trust(root)?;
        if has_upstream {
            let mut args = vec!["push".to_owned()];
            args.extend(self.push_target(root, &Cancel::default()));
            return self.operate(root, &args);
        }
        let remote = self.publish_target(root, None)?;
        self.publish(root, &remote)
    }

    /// 发布当前分支：推到远程 `remote` 上同名的分支，并设为上游（`push -u`）。
    pub fn publish(&self, root: &Path, remote: &str) -> Result<String, String> {
        self.require_trust(root)?;
        if remote.starts_with('-') {
            return Err("This repository has no remote configured".to_owned());
        }
        if let Some(target) = self.configured_push(root, remote, None, &Cancel::default()) {
            let spec = format!("HEAD:{target}");
            return self.operate(root, &["push", "--end-of-options", remote, &spec]);
        }
        self.operate(
            root,
            &["push", "--set-upstream", "--end-of-options", remote, "HEAD"],
        )
    }

    /// Build a read-safe git command in `root` with untrusted protections applied.
    pub fn command(&self, root: &Path) -> Command {
        self.command_with(root, false)
    }

    /// Build a git command in `root`, keeping network protocols when `online` is true.
    pub fn command_with(&self, root: &Path, online: bool) -> Command {
        self.command_in(root, root, online)
    }

    /// Build a git command running in `cwd` with trust evaluated for repository `root`.
    pub fn command_in(&self, root: &Path, cwd: &Path, online: bool) -> Command {
        let mut command = self.at(cwd);
        command
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", ":")
            .env("GIT_SEQUENCE_EDITOR", ":")
            .args(["-c", "log.showSignature=false"]);
        if let Some(risks) = self.untrusted(root) {
            command.args(["-c", "core.fsmonitor=false"]);
            for name in &risks.filters {
                for key in ["clean", "smudge", "process"] {
                    command.arg("-c").arg(format!("filter.{name}.{key}="));
                }
            }
            if !online {
                command
                    .env("GIT_NO_LAZY_FETCH", "1")
                    .env("GIT_ALLOW_PROTOCOL", "none");
            }
        }
        command
    }

    /// 返回在仓库 `root` 中运行 `git` 的命令，调用方继续追加 `git` 的参数。
    pub fn at(&self, root: &Path) -> Command {
        let mut command = self.shell.command(&self.program);
        if self.msys {
            msys::set_options(&mut command);
        }
        if !root.as_os_str().is_empty() {
            command.arg("-C").arg(root);
        }
        for name in REPOSITORY_ENV {
            command.env_remove(name);
        }
        command
    }

    fn file_mode(
        &self,
        root: &Path,
        path: &Path,
        relative: &OsStr,
        tracked: &std::cell::OnceCell<bool>,
        cancel: &Cancel,
    ) -> Result<&'static str, String> {
        #[cfg(unix)]
        if let Ok(meta) = std::fs::metadata(path)
            && *tracked.get_or_init(|| self.enabled(root, "core.fileMode", cancel))
        {
            use std::os::unix::fs::PermissionsExt;
            return Ok(if meta.permissions().mode() & 0o111 != 0 {
                "100755"
            } else {
                "100644"
            });
        }
        #[cfg(not(unix))]
        let _ = (path, tracked);
        let mut command = self.command(root);
        command
            .args(["--literal-pathspecs", "ls-files", "--stage", "--"])
            .arg(relative);
        let entry = self.run(&mut command, SHOW_TIMEOUT, cancel)?;
        Ok(match entry.get(..7) {
            Some(b"100755 ") => "100755",
            Some(b"120000 ") if !self.enabled(root, "core.symlinks", cancel) => "120000",
            _ => "100644",
        })
    }

    fn enabled(&self, root: &Path, key: &str, cancel: &Cancel) -> bool {
        let mut command = self.command(root);
        command.args(["config", "--type=bool", "--get", key]);
        self.run(&mut command, SHOW_TIMEOUT, cancel)
            .map_or(true, |value| value.trim_ascii() != b"false")
    }

    fn turned_on(&self, root: &Path, key: &str, cancel: &Cancel) -> bool {
        let mut command = self.command(root);
        command.args(["config", "--type=bool", "--get", key]);
        self.run(&mut command, SHOW_TIMEOUT, cancel)
            .is_ok_and(|value| value.trim_ascii() == b"true")
    }

    pub fn run(
        &self,
        command: &mut Command,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<Vec<u8>, String> {
        command.stderr(Stdio::piped());
        match process::run(command, Vec::new(), timeout, cancel) {
            Ok(output) if output.status.success() => Ok(output.stdout),
            Ok(output) => Err(failure(&output.stderr)),
            Err(e) => Err(describe(&e)),
        }
    }
}

/// 字符串是否符合完整或缩写提交号的格式。
pub fn is_commit_hash(text: &str) -> bool {
    (4..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `path` 相对仓库根目录 `root` 的路径，用 `/` 分隔（`git` 的路径分隔符总是 `/`）。
pub(crate) fn slash_path(root: &Path, path: &Path) -> Result<OsString, String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "File isn't in a Git repository".to_owned())?;
    Ok(slashed(relative))
}

fn slashed(relative: &Path) -> OsString {
    let mut out = OsString::new();
    for (i, part) in relative.components().enumerate() {
        if i > 0 {
            out.push("/");
        }
        out.push(part.as_os_str());
    }
    out
}

fn joined_arg(parts: &[&OsStr]) -> OsString {
    parts.iter().fold(OsString::new(), |mut out, part| {
        out.push(part);
        out
    })
}

const ONLINE: [&str; 6] = ["fetch", "pull", "push", "clone", "ls-remote", "remote"];

fn online<'a>(args: impl IntoIterator<Item = &'a OsStr>) -> bool {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "-c" {
            args.next();
            continue;
        }
        if arg.to_string_lossy().starts_with('-') {
            continue;
        }
        return ONLINE.iter().any(|command| arg == *command);
    }
    false
}

#[cfg(test)]
mod tests;
