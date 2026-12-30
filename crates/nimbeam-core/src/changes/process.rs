use super::{GitError, Repository};
use nimbeam_git::{
    git::{OPERATION_TIMEOUT, find_root},
    process::{self, MAX_OUTPUT, Output, RunError},
};
use nimbeam_locale::t;
use std::{
    ffi::OsStr,
    io,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

pub(super) struct BytesOutput {
    pub stdout: Vec<u8>,
    pub truncated: bool,
}

impl Repository {
    fn build_command(&self, args: &[impl AsRef<OsStr>], index: &str) -> Command {
        let cwd = Path::new(&self.cwd);
        let mut cmd = if let Some(root) = find_root(cwd) {
            if self.asked {
                self.git.command_with_hooks(&root, cwd)
            } else {
                self.git.command_in(&root, cwd)
            }
        } else {
            let mut cmd = self.git.at(cwd);
            cmd.env("GIT_OPTIONAL_LOCKS", "0")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_EDITOR", ":")
                .env("GIT_SEQUENCE_EDITOR", ":")
                .args([
                    "-c",
                    "log.showSignature=false",
                    "-c",
                    "core.fsmonitor=false",
                ]);
            cmd
        };
        cmd.env("GIT_LITERAL_PATHSPECS", "1");
        if !index.is_empty() {
            cmd.env("GIT_INDEX_FILE", index);
        }
        if let Some((folder, known)) = &self.staging {
            cmd.env("GIT_OBJECT_DIRECTORY", folder)
                .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", known);
        }
        cmd.args(args).stderr(Stdio::piped());
        cmd
    }

    fn access_error(&self) -> GitError {
        GitError::access(&self.git.program().to_string_lossy())
    }

    pub(super) fn stream(
        &self,
        args: &[impl AsRef<OsStr>],
        index: &str,
        mut consume: impl FnMut(&[u8]) -> bool,
    ) -> Result<Option<ExitStatus>, GitError> {
        let mut cmd = self.build_command(args, index);
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopped);
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(4);
        let result = thread::scope(|scope| {
            let worker = scope.spawn(move || {
                let sink = Box::new(move |bytes: &[u8]| {
                    if tx.send(bytes.to_vec()).is_err() {
                        flag.store(true, Ordering::Relaxed);
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "stopped"));
                    }
                    Ok(())
                });
                process::run_streaming(&mut cmd, sink, OPERATION_TIMEOUT)
            });
            for chunk in rx {
                if !consume(&chunk) {
                    break;
                }
            }
            worker
                .join()
                .unwrap_or_else(|_| Err(RunError::Spawn(io::Error::other("stream worker failed"))))
        });
        match result {
            Ok((status, _)) => Ok(Some(status)),
            Err(_) if stopped.load(Ordering::Relaxed) => Ok(None),
            Err(RunError::Timeout) => Err(GitError::new(t!("Reading the changes took too long."))),
            Err(RunError::TooLarge) => {
                Err(GitError::new(t!("There are too many changes to read.")))
            }
            Err(RunError::Spawn(_)) => Err(self.access_error()),
        }
    }

    /// Runs git and returns what it wrote. More than `limit` bytes are marked as truncated, and
    /// without a limit they are an error.
    pub(super) fn output(
        &self,
        args: &[impl AsRef<OsStr>],
        index: &str,
        extra: bool,
        limit: Option<u64>,
    ) -> Result<BytesOutput, GitError> {
        let mut cmd = self.build_command(args, index);
        let cap = limit.map_or(MAX_OUTPUT, |limit| limit as usize);
        match process::run_limited(&mut cmd, OPERATION_TIMEOUT, cap) {
            Ok(out) => {
                if !(out.status.success() || extra && out.status.code() == Some(1)) {
                    let reason = String::from_utf8_lossy(&out.stderr);
                    let reason = reason.trim();
                    return Err(GitError::new(if reason.is_empty() {
                        t!("Could not read changes.")
                    } else {
                        reason
                    }));
                }
                Ok(BytesOutput {
                    stdout: out.stdout,
                    truncated: false,
                })
            }
            Err(RunError::TooLarge) if limit.is_some() => Ok(BytesOutput {
                stdout: Vec::new(),
                truncated: true,
            }),
            Err(RunError::TooLarge) => {
                Err(GitError::new(t!("There are too many changes to read.")))
            }
            Err(RunError::Timeout) => Err(GitError::new(t!("Reading the changes took too long."))),
            Err(RunError::Spawn(_)) => Err(self.access_error()),
        }
    }

    pub fn run(&self, args: &[&str], index: &str) -> Result<String, GitError> {
        self.run_timed(args, index, None)
    }

    pub(super) fn run_timed(
        &self,
        args: &[&str],
        index: &str,
        timeout: Option<Duration>,
    ) -> Result<String, GitError> {
        read_text(args, self.execute(args, index, Vec::new(), timeout)?)
    }

    /// Runs git with `input` and returns what it wrote, also when it failed.
    pub(super) fn execute(
        &self,
        args: &[&str],
        index: &str,
        input: Vec<u8>,
        timeout: Option<Duration>,
    ) -> Result<Output, GitError> {
        let mut cmd = self.build_command(args, index);
        let limit = timeout.unwrap_or(OPERATION_TIMEOUT);
        process::run(&mut cmd, input, limit).map_err(|e| match e {
            RunError::Spawn(_) | RunError::TooLarge => self.access_error(),
            RunError::Timeout => GitError::new(if timeout.is_some() {
                t!("Checkpoint timed out.").to_owned()
            } else {
                t!(
                    "Git could not finish {command}.",
                    command = args.first().copied().unwrap_or_default()
                )
            }),
        })
    }
}

/// The text a successful command wrote, or its message as an error.
pub(super) fn read_text(args: &[&str], out: Output) -> Result<String, GitError> {
    let mut stdout = String::from_utf8(read_bytes(args, out)?)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    if stdout.ends_with('\n') {
        stdout.pop();
    }
    Ok(stdout)
}

pub(super) fn read_bytes(args: &[&str], out: Output) -> Result<Vec<u8>, GitError> {
    if !out.status.success() {
        let text = String::from_utf8_lossy;
        let message = format!("{}\n{}", text(&out.stderr), text(&out.stdout));
        let message = message.trim();
        return Err(if message.is_empty() {
            GitError::new(t!(
                "Git could not finish {command}.",
                command = args.first().copied().unwrap_or_default()
            ))
        } else if message.starts_with("fatal: not a git repository") {
            GitError::new(t!("This folder is not a Git repository."))
        } else {
            GitError::new(message)
        });
    }
    Ok(out.stdout)
}
