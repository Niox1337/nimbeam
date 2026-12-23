use super::{Preview, Selection, Untrusted, Worktree};
use crate::runtime::locate::search_dirs;
use nimbeam_git::git::{Git, Trust, find_root};
use nimbeam_git::shell::Shell;
use std::{
    env,
    ffi::OsString,
    fmt, fs,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        mpsc::{Receiver, Sender},
    },
};

pub(super) static SHARED_TRUST: LazyLock<Arc<Mutex<Trust>>> = LazyLock::new(Arc::default);

pub enum GitWork {
    Probe,
    Apply {
        text: String,
        reverse: bool,
    },
    End {
        thread: u64,
        number: u64,
        until: u64,
    },
    Capture {
        thread: u64,
        number: u64,
        until: u64,
    },
    Preview {
        thread: u64,
        number: u64,
    },
    Restore {
        preview: Preview,
        undo: u64,
    },
    Prune(u64),
    Create(String),
    Commit {
        head: String,
        branch: String,
        files: Vec<Selection>,
        message: String,
    },
    Push {
        head: String,
        branch: String,
    },
    Merge(Worktree),
    Remove(Worktree),
}

pub struct GitRequest {
    pub folder: String,
    pub work: GitWork,
    /// PATH supplied by the login shell, or None to use the inherited value.
    pub path: Option<String>,
}

#[derive(Debug)]
pub enum GitReply {
    Captured {
        thread: u64,
        until: u64,
        number: u64,
        error: String,
    },
    Applied,
    Ended(u64, String),
    Compared(Preview),
    Restored {
        undo: u64,
        error: String,
    },
    Pruned,
    Folder(bool),
    Created(Worktree),
    Committed(String),
    Pushed,
    Merged,
    Removed(String),
    Failed(String),
    /// The repository starts programs of its own and the user has not trusted it.
    Untrusted(Untrusted),
}

#[derive(Debug)]
pub struct GitError {
    message: String,
    io: bool,
    pub(super) untrusted: Option<Box<Untrusted>>,
}
impl GitError {
    pub(super) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            io: false,
            untrusted: None,
        }
    }
    pub(super) fn access(path: &str) -> Self {
        Self {
            message: format!("Git could not access {path}."),
            io: true,
            untrusted: None,
        }
    }
    pub fn is_io(&self) -> bool {
        self.io
    }
}
impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for GitError {}

#[derive(Clone)]
pub struct Repository {
    pub(super) git: Git,
    pub(super) cwd: String,
    pub(super) reader: bool,
}

fn build_shell(path: Option<&str>) -> Result<Shell, GitError> {
    let inherited = env::var("PATH").ok();
    let dirs = search_dirs(path.or(inherited.as_deref()));
    let mut vars: Vec<(OsString, OsString)> = env::vars_os()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            #[cfg(windows)]
            let name = std::borrow::Cow::<str>::Owned(name.to_ascii_uppercase());
            !matches!(name.as_ref(), "DEEPSEEK_API_KEY" | "PATH")
        })
        .collect();
    let joined = env::join_paths(dirs).map_err(|_| GitError::access("git"))?;
    vars.push(("PATH".into(), joined));
    Ok(Shell::with_vars(vars))
}

pub(super) fn git_command(folder: &str, path: Option<&str>) -> Result<Repository, GitError> {
    let shell = build_shell(path)?;
    let git = Git::find(&shell)
        .map_err(|err| GitError {
            message: err.to_string(),
            io: true,
            untrusted: None,
        })?
        .with_shared_trust(Arc::clone(&SHARED_TRUST));
    Ok(Repository {
        git,
        cwd: folder.to_owned(),
        reader: false,
    })
}

pub fn git_worker(requests: Receiver<GitRequest>, replies: Sender<GitReply>) {
    for GitRequest { folder, work, path } in requests {
        let result = git_command(&folder, path.as_deref()).and_then(|r| perform(r, &folder, &work));
        if let Err(GitError {
            untrusted: Some(repository),
            ..
        }) = &result
        {
            let _ = replies.send(GitReply::Untrusted((**repository).clone()));
        }
        let reply = match (work, result) {
            (GitWork::End { thread, .. }, result) => {
                GitReply::Ended(thread, result.err().map(|e| e.message).unwrap_or_default())
            }
            (GitWork::Capture { thread, until, .. }, Err(e)) => GitReply::Captured {
                thread,
                until,
                number: 0,
                error: e.message,
            },
            (_, Err(e)) => GitReply::Failed(e.message),
            (_, Ok(reply)) => reply,
        };
        let _ = replies.send(reply);
    }
}

fn perform(mut repo: Repository, folder: &str, work: &GitWork) -> Result<GitReply, GitError> {
    use GitWork::*;
    if matches!(
        work,
        Create(_) | Commit { .. } | Push { .. } | Merge(_) | Remove(_)
    ) {
        repo.cwd = repo.run(&["rev-parse", "--show-toplevel"], "")?;
    }
    Ok(match work {
        Apply { text, reverse } => {
            repo.apply(text, *reverse)?;
            GitReply::Applied
        }
        End {
            thread,
            number,
            until,
        }
        | Capture {
            thread,
            number,
            until,
        } => repo.capture(*thread, *number, *until, matches!(work, End { .. }))?,
        Preview { thread, number } => repo.compare(*thread, *number, None, 0)?,
        Restore { preview, undo } => {
            repo.compare(preview.thread, preview.number, Some(preview), *undo)?
        }
        Prune(thread) => repo.prune(*thread)?,
        Create(name) => GitReply::Created(repo.create_copy(folder, name)?),
        Commit {
            head,
            branch,
            files,
            message,
        } => {
            repo.commit(head, branch, files, message)?;
            GitReply::Committed(message.clone())
        }
        Push { head, branch } => {
            repo.check_head(head, branch)?;
            repo.push(branch)?;
            GitReply::Pushed
        }
        Merge(copy) => repo.finish_copy(copy, false)?,
        Remove(copy) => repo.finish_copy(copy, true)?,
        Probe => GitReply::Folder(
            repo.run(&["rev-parse", "--is-inside-work-tree"], "")
                .as_deref()
                .is_ok_and(|s| s == "true"),
        ),
    })
}

impl Repository {
    pub(super) fn at(&self, cwd: String) -> Self {
        Self {
            git: self.git.clone(),
            cwd,
            reader: self.reader,
        }
    }

    pub(super) fn trust_root(&self) -> PathBuf {
        let cwd = Path::new(&self.cwd);
        find_root(cwd).unwrap_or_else(|| cwd.to_path_buf())
    }

    /// Return the underlying git client.
    pub fn git(&self) -> &Git {
        &self.git
    }

    pub fn check_head(&self, head: &str, branch: &str) -> Result<(), GitError> {
        if self.run(&["branch", "--show-current"], "")? != branch
            || self
                .run(&["rev-parse", "-q", "--verify", "HEAD"], "")
                .unwrap_or_default()
                != head
        {
            return Err(GitError::new(
                "The branch changed. Review the changes again.",
            ));
        }
        Ok(())
    }

    pub fn push(&self, branch: &str) -> Result<(), GitError> {
        self.require_trust()?;
        let root = self.trust_root();
        let has_upstream = self.git.branch_destination(&root, branch, false).is_ok();
        self.git
            .push_branch(&root, branch, !has_upstream)
            .map(|_| ())
            .map_err(GitError::new)
    }

    pub fn apply(&self, text: &str, reverse: bool) -> Result<(), GitError> {
        let root = self.at(self.run(&["rev-parse", "--show-toplevel"], "")?);
        root.require_trust()?;
        let patch = TempFile::create()?;
        fs::write(&patch.path, text).map_err(|_| GitError::access(&patch.path))?;
        let mut args = vec![
            "apply",
            "--check",
            "--apply",
            "--whitespace=nowarn",
            "--no-ignore-whitespace",
        ];
        if reverse {
            args.push("-R");
        }
        args.push(&patch.path);
        root.run(&args, "")?;
        Ok(())
    }
}

pub(super) struct TempFile {
    pub path: String,
}
impl TempFile {
    pub fn create() -> Result<Self, GitError> {
        use std::hash::{BuildHasher, RandomState};
        let base = env::temp_dir();
        let seed = RandomState::new().hash_one(std::process::id());
        for n in 0..64 {
            let name = format!(
                ".nimbeam-tmp-{}-{}",
                std::process::id(),
                seed.wrapping_add(n)
            );
            let path = base.join(name);
            let path = path
                .to_str()
                .ok_or_else(|| GitError::access(&path.to_string_lossy()))?;
            let mut opts = fs::OpenOptions::new();
            opts.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(path) {
                Ok(_) => {
                    return Ok(Self {
                        path: path.to_owned(),
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(GitError::access(path)),
            }
        }
        Err(GitError::access(&base.to_string_lossy()))
    }

    pub fn publish(mut self, destination: &str) -> Result<(), GitError> {
        fs::rename(&self.path, destination).map_err(|_| GitError::access(&self.path))?;
        self.path.clear();
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.path.is_empty() {
            let _ = fs::remove_file(&self.path);
        }
    }
}
