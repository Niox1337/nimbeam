//! Git 模块的底层：找到系统里的 `git`，在仓库里运行它的命令。
//!
//! 只调用 `git` 命令，不链接 Git 的库，用户的 hooks、全局配置、凭据助手都仍然生效；界面线程不调用这
//! 里的函数。仓库自己的配置（`.git/config`、hooks）可能来自不可信的压缩包或共享盘，可以指定 `git`
//! 要运行的命令：用户信任该仓库（[`Git::trust`]）之前不运行 fsmonitor 和过滤器，会改动仓库的操作一
//! 律拒绝，依据见 [`Risks`]。hooks 只由用户要求的操作（提交、推送、切换）运行。

mod commit;
mod discover;
mod history;
mod locate;
mod msys;
mod parse;
mod sync;
mod trust;

pub use discover::{are_repositories, find_root};

pub use locate::find_git_in_path;

pub use trust::*;

use parse::*;

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::hash::Fnv;
use crate::process::{self, RunError};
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

/// 停下来等用户处理冲突的操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Operation {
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

    /// 返回仓库配置的远程名。
    pub fn remotes(&self, root: &Path) -> Result<Vec<String>, String> {
        let mut command = self.command(root);
        command.arg("remote");
        let stdout = self.run(&mut command, STATUS_TIMEOUT)?;
        Ok(String::from_utf8_lossy(&stdout)
            .lines()
            .map(str::trim)
            .filter(|remote| !remote.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// 返回 `root` 所在仓库的公共 Git 目录。
    pub fn common_dir(&self, root: &Path) -> Result<PathBuf, String> {
        let mut command = self.command(root);
        command.args(["rev-parse", "--git-common-dir"]);
        let stdout = self.run(&mut command, STATUS_TIMEOUT)?;
        Ok(root.join(String::from_utf8_lossy(&stdout).trim()))
    }

    /// 在仓库 `root` 里运行会改动仓库的 `git` 操作 `args`。
    fn operate<S: AsRef<OsStr>>(&self, root: &Path, args: &[S]) -> Result<(), String> {
        self.require_trust(root)?;
        let online = online(args.iter().map(AsRef::as_ref));
        let mut command = self.build(root, root, online, true);
        command.args(args);
        self.finish(&mut command, Vec::new(), OPERATION_TIMEOUT)
    }

    /// 运行 `command` 到结束，失败时返回原因。
    fn finish(
        &self,
        command: &mut Command,
        input: Vec<u8>,
        timeout: Duration,
    ) -> Result<(), String> {
        command.stderr(Stdio::piped());
        let output = process::run(command, input, timeout).map_err(|e| describe(&e))?;
        if output.status.success() {
            return Ok(());
        }
        let mut text = output.stderr;
        text.extend_from_slice(&output.stdout);
        Err(failure(&text))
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
    /// It starts no hooks.
    pub fn command_in(&self, root: &Path, cwd: &Path, online: bool) -> Command {
        self.build(root, cwd, online, false)
    }

    /// Build a command as [`Git::command_in`] does, with the hooks of a trusted repository.
    pub fn command_with_hooks(&self, root: &Path, cwd: &Path) -> Command {
        self.build(root, cwd, false, true)
    }

    fn build(&self, root: &Path, cwd: &Path, online: bool, hooks: bool) -> Command {
        let mut command = self.at(cwd);
        command
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", ":")
            .env("GIT_SEQUENCE_EDITOR", ":")
            .args(["-c", "log.showSignature=false"]);
        let (risks, trusted) = self.known_risks(root);
        if !hooks || !trusted {
            // 文件之下不可能再有文件，以 `git` 程序自身为目录时找不到任何钩子。
            let mut path = OsString::from("core.hooksPath=");
            path.push(&self.program);
            command.arg("-c").arg(path);
            for name in &risks.hooks {
                set_config(&mut command, ["hook.", ".enabled"], name, "false");
            }
            if !trusted || risks.monitored() {
                command.args(["-c", "core.fsmonitor=false"]);
            }
        }
        if !trusted {
            for name in &risks.filters {
                for key in [".clean", ".smudge", ".process"] {
                    set_config(&mut command, ["filter.", key], name, "");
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

    pub fn run(&self, command: &mut Command, timeout: Duration) -> Result<Vec<u8>, String> {
        command.stderr(Stdio::piped());
        match process::run(command, Vec::new(), timeout) {
            Ok(output) if output.status.success() => Ok(output.stdout),
            Ok(output) => Err(failure(&output.stderr)),
            Err(e) => Err(describe(&e)),
        }
    }
}

/// 给 `command` 加上一项配置，`name` 写在键的两段之间。`-c` 在第一个 `=` 处分开键和值，名字里有
/// `=` 时改用环境变量传递。
fn set_config(command: &mut Command, [start, end]: [&str; 2], name: &OsStr, value: &str) {
    let mut key = OsString::from(start);
    key.push(name);
    key.push(end);
    if !name.as_encoded_bytes().contains(&b'=') {
        key.push("=");
        key.push(value);
        command.arg("-c").arg(key);
        return;
    }
    let count = command
        .get_envs()
        .find_map(|(name, value)| (name == "GIT_CONFIG_COUNT").then_some(value?.to_str()?))
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or(0);
    command
        .env(format!("GIT_CONFIG_KEY_{count}"), key)
        .env(format!("GIT_CONFIG_VALUE_{count}"), value)
        .env("GIT_CONFIG_COUNT", (count + 1).to_string());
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
