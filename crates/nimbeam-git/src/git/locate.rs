//! 查找本机的 `git` 程序：在 `PATH` 里找，或使用设置的程序（`git.path`）。

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use super::{Git, PROBE_TIMEOUT, Unavailable};
use crate::process::{self, Cancel};
use crate::shell::{self, Shell};

impl Git {
    /// 在用户 shell 的 `PATH` 里找 `git`，确认它能用。
    ///
    /// # Errors
    ///
    /// 找不到，或者 macOS 上找到的是没装开发者工具时的占位程序，返回 [`Unavailable`]。
    pub fn find(shell: &Shell) -> Result<Git, Unavailable> {
        Git::find_with(shell, None)
    }

    /// 同 [`Git::find`]，`program` 是设置的 `git` 程序（`git.path`）：完整路径，或在 `PATH` 里
    /// 查找的程序名；为 `None` 或空白时在 `PATH` 里找 `git`。
    ///
    /// # Errors
    ///
    /// 同 [`Git::find`]；设置的程序不存在或不能运行时返回 [`Unavailable::NotFound`]。
    pub fn find_with(shell: &Shell, program: Option<&str>) -> Result<Git, Unavailable> {
        let custom = program.map(str::trim).filter(|text| !text.is_empty());
        let found = match custom {
            Some(text) => {
                let found = locate_program(shell, text);
                found.ok_or_else(|| Unavailable::NotFound(text.to_owned()))?
            }
            None => shell.find("git").ok_or(Unavailable::NotInstalled)?,
        };
        let mut program = found;
        if cfg!(target_os = "macos") && program == Path::new("/usr/bin/git") {
            program = developer_tools_git().ok_or(Unavailable::NoDeveloperTools)?;
        }
        #[cfg(windows)]
        if program
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
            && program.to_string_lossy().contains(['"', '%', '\r', '\n'])
        {
            return Err(Unavailable::NotFound(
                program.to_string_lossy().into_owned(),
            ));
        }
        let msys = cfg!(windows) && super::msys::linked(&program);
        Ok(Git {
            program,
            msys,
            shell: shell.clone(),
            trust: Arc::default(),
        })
    }
}

/// Resolve a git executable in the supplied PATH without invoking the macOS stub.
pub fn find_git_in_path(path: Option<&OsStr>) -> Option<PathBuf> {
    let program = shell::find_in_path("git", path)?;
    if cfg!(target_os = "macos") && program == Path::new("/usr/bin/git") {
        return developer_tools_git();
    }
    Some(program)
}

/// 查找设置的 `git` 程序 `text`：含路径分隔符时是文件的路径（开头的 `~/` 指用户的主目录），
/// 否则是在 `PATH` 里查找的程序名。文件不存在时返回 `None`。
fn locate_program(shell: &Shell, text: &str) -> Option<PathBuf> {
    if !text.contains(['/', '\\']) {
        return shell.find(text);
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let path = match (text.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(text),
    };
    path.is_file().then_some(path)
}

/// macOS 上已安装命令行开发者工具时返回其中的 `git` 路径，否则返回 `None`。
///
/// 直接调用开发者工具目录内的程序，跳过 `/usr/bin/git` 占位入口每次启动时的转发开销。
fn developer_tools_git() -> Option<PathBuf> {
    static CACHED: Mutex<Option<PathBuf>> = Mutex::new(None);
    if let Some(path) = CACHED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
    {
        return Some(path);
    }
    let mut command = Command::new("/usr/bin/xcode-select");
    command
        .env_remove("DEEPSEEK_API_KEY")
        .arg("-p")
        .stderr(Stdio::null());
    let output = process::run(&mut command, Vec::new(), PROBE_TIMEOUT, &Cancel::default()).ok()?;
    if !output.status.success() {
        return None;
    }
    let dir = String::from_utf8_lossy(&output.stdout);
    let direct = Path::new(dir.trim()).join("usr/bin/git");
    let resolved = if direct.is_file() {
        direct
    } else {
        PathBuf::from("/usr/bin/git")
    };
    *CACHED.lock().unwrap_or_else(PoisonError::into_inner) = Some(resolved.clone());
    Some(resolved)
}
