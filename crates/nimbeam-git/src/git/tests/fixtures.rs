//! 各 Git 测试共用的本地仓库。

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

pub(in crate::git) fn fixture_command(root: &Path) -> Command {
    static PROGRAM: LazyLock<(PathBuf, bool)> = LazyLock::new(|| {
        super::real_git().map_or_else(
            || (PathBuf::from("git"), false),
            |git| (git.program, git.msys),
        )
    });
    let (program, msys) = &*PROGRAM;
    let mut command = Command::new(program);
    command
        .arg("-C")
        .arg(root)
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"]);
    if *msys {
        let inherited = std::env::var_os("MSYS");
        command.env("MSYS", super::super::msys::options(inherited.as_deref()));
    }
    command
}

pub(in crate::git) fn init_repo(root: &Path) {
    let out = fixture_command(root)
        .args(["init", "-q", "-b", "main"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

pub(in crate::git) fn append_config(root: &Path, contents: &str) {
    OpenOptions::new()
        .append(true)
        .open(root.join(".git/config"))
        .unwrap()
        .write_all(contents.as_bytes())
        .unwrap();
}

pub(in crate::git) fn set_identity(root: &Path, name: &str, email: &str) {
    append_config(
        root,
        &format!("[user]\n\tname = {name}\n\temail = {email}\n[commit]\n\tgpgsign = false\n"),
    );
}

pub(in crate::git) fn remove_repo(root: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                remove_repo(&path)?;
            } else if kind.is_file() {
                let mut permissions = entry.metadata()?.permissions();
                if permissions.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    permissions.set_readonly(false);
                    fs::set_permissions(path, permissions)?;
                }
            }
        }
    }
    fs::remove_dir_all(root)
}
