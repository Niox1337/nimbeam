use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

#[derive(Debug, Clone)]
pub struct Shell(Arc<Vec<(OsString, OsString)>>);

impl Default for Shell {
    fn default() -> Self {
        Self::with_vars(std::env::vars_os().collect())
    }
}

impl Shell {
    /// 使用给定的环境变量创建，不运行登录 shell（测试用）。
    pub fn with_vars(vars: Vec<(OsString, OsString)>) -> Self {
        Self(Arc::new(vars))
    }

    /// 在 `PATH` 里找程序 `name`（Windows 上按 `PATHEXT` 补扩展名）；找不到时返回 `None`。
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        find_in_path(name, path_value(&self.0, cfg!(windows)))
    }

    /// 返回取到的环境中的 `PATH`。
    pub fn path_now(&self) -> Option<OsString> {
        path_value(&self.0, cfg!(windows)).map(OsStr::to_os_string)
    }

    /// 返回取到的环境变量。
    pub fn vars_now(&self) -> Arc<Vec<(OsString, OsString)>> {
        Arc::clone(&self.0)
    }

    /// 返回运行 `program` 的命令：环境换成用户 shell 的环境，并设置 `NO_COLOR=1`。
    pub fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .envs(self.0.iter().map(|(k, v)| (k, v)))
            .env("NO_COLOR", "1");
        command
    }
}

/// 返回环境 `vars` 中 `PATH` 的值。
///
/// Windows 上环境变量名不区分大小写，系统默认写作 `Path`；`ignore_case` 为真时按此比较。
fn path_value(vars: &[(OsString, OsString)], ignore_case: bool) -> Option<&OsStr> {
    vars.iter()
        .find(|(name, _)| {
            if ignore_case {
                name.eq_ignore_ascii_case("PATH")
            } else {
                name == "PATH"
            }
        })
        .map(|(_, value)| value.as_os_str())
}

/// 在 `path`（`PATH` 的值）中查找程序；只考虑绝对路径的目录。
pub fn find_in_path(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let names = file_names(name, std::env::var_os("PATHEXT").as_deref());
    std::env::split_paths(path?)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| is_executable(candidate))
}

pub fn file_names(name: &str, pathext: Option<&OsStr>) -> Vec<String> {
    if cfg!(not(windows)) || Path::new(name).extension().is_some() {
        return vec![name.to_owned()];
    }
    windows_names(name, pathext.map(OsStr::to_string_lossy).as_deref())
}

/// 按以 `;` 分隔的 `pathext` 生成文件名：忽略不以 `.` 开头的项，扩展名转为小写。
pub(super) fn windows_names(name: &str, pathext: Option<&str>) -> Vec<String> {
    pathext
        .unwrap_or(".COM;.EXE;.BAT;.CMD")
        .split(';')
        .filter(|ext| ext.starts_with('.'))
        .map(|ext| format!("{name}{}", ext.to_ascii_lowercase()))
        .collect()
}

/// 是否为可执行文件：Unix 上要求是普通文件且设置了执行权限位，其他平台只要求是普通文件。
pub fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    metadata.is_file()
}

#[cfg(test)]
mod tests;
