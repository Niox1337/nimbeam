use super::{GitError, Repository};
use nimbeam_git::{
    git::{OPERATION_TIMEOUT, find_root},
    process::{self, Cancel, MAX_OUTPUT, RunError},
};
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
            self.git.command_in(&root, cwd, false)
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
        if self.reader {
            cmd.env("GIT_OPTIONAL_LOCKS", "0");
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
        mut consume: impl FnMut(&[u8]) -> bool,
    ) -> Result<Option<ExitStatus>, GitError> {
        let mut cmd = self.build_command(args, "");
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
                process::run_streaming(&mut cmd, None, sink, OPERATION_TIMEOUT, &Cancel::default())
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
            Err(RunError::Timeout | RunError::Cancelled | RunError::TooLarge) => Ok(None),
            Err(RunError::Spawn(_)) => Err(self.access_error()),
        }
    }

    pub(super) fn output(
        &self,
        args: &[impl AsRef<OsStr>],
        extra: bool,
        limit: u64,
    ) -> Result<BytesOutput, GitError> {
        let mut cmd = self.build_command(args, "");
        let cap = limit.min(MAX_OUTPUT as u64) as usize;
        match process::run_limited(
            &mut cmd,
            Vec::new(),
            OPERATION_TIMEOUT,
            &Cancel::default(),
            cap,
        ) {
            Ok(out) => {
                if !(out.status.success() || extra && out.status.code() == Some(1)) {
                    let reason = String::from_utf8_lossy(&out.stderr);
                    let reason = reason.trim();
                    return Err(GitError::new(if reason.is_empty() {
                        "Could not read changes."
                    } else {
                        reason
                    }));
                }
                Ok(BytesOutput {
                    stdout: out.stdout,
                    truncated: false,
                })
            }
            Err(RunError::TooLarge | RunError::Timeout | RunError::Cancelled) => Ok(BytesOutput {
                stdout: Vec::new(),
                truncated: true,
            }),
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
        let mut cmd = self.build_command(args, index);
        let limit = timeout.unwrap_or(OPERATION_TIMEOUT);
        let out = match process::run(&mut cmd, Vec::new(), limit, &Cancel::default()) {
            Ok(out) => out,
            Err(RunError::Spawn(_) | RunError::TooLarge) => return Err(self.access_error()),
            Err(RunError::Timeout) => {
                return Err(GitError::new(if timeout.is_some() {
                    "Checkpoint timed out.".to_owned()
                } else {
                    format!(
                        "Git could not finish {}.",
                        args.first().copied().unwrap_or_default()
                    )
                }));
            }
            Err(RunError::Cancelled) => {
                return Err(GitError::new(format!(
                    "Git could not finish {}.",
                    args.first().copied().unwrap_or_default()
                )));
            }
        };
        let mut stdout = String::from_utf8(out.stdout)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        if !out.status.success() {
            let message = format!("{}\n{stdout}", String::from_utf8_lossy(&out.stderr));
            let message = message.trim();
            return Err(if message.is_empty() {
                GitError::new(format!(
                    "Git could not finish {}.",
                    args.first().copied().unwrap_or_default()
                ))
            } else {
                GitError::new(message)
            });
        }
        if stdout.ends_with('\n') {
            stdout.pop();
        }
        Ok(stdout)
    }
}
