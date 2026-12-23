use super::{GitError, GitReply, Repository, git::TempFile};
use std::{
    collections::HashSet,
    fs,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};

pub fn checkpoint_ref(thread: u64, number: u64) -> String {
    format!("refs/nimbeam/{thread}/{number}")
}
pub(super) fn end_ref(thread: u64, number: u64) -> String {
    format!("refs/nimbeam/{thread}/end-{number}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreKind {
    Added,
    Changed,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreFile {
    pub path: String,
    pub kind: RestoreKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub thread: u64,
    pub number: u64,
    pub count: u64,
    pub files: Vec<RestoreFile>,
    before: String,
    target: String,
    prefix: String,
}

/// Monotonic nanoseconds for checkpoint deadlines.
pub fn checkpoint_now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

impl Repository {
    fn within(&self, until: u64, args: &[&str], index: &str) -> Result<String, GitError> {
        if until == 0 {
            return self.run(args, index);
        }
        let now = checkpoint_now();
        if now >= until {
            return Err(GitError::new("Checkpoint timed out."));
        }
        self.run_timed(args, index, Some(Duration::from_nanos(until - now)))
    }

    fn snapshot(&self, index: &str, until: u64) -> Result<String, GitError> {
        let real = self.within(
            until,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
            "",
        )?;
        if Path::new(&real)
            .try_exists()
            .map_err(|_| GitError::access(&real))?
        {
            fs::copy(&real, index).map_err(|_| GitError::access(&real))?;
        } else {
            self.within(until, &["read-tree", "--empty"], index)?;
        }
        self.within(until, &["add", "-A", "--", "."], index)?;
        self.within(until, &["write-tree"], index)
    }

    fn pin(
        &self,
        tree: &str,
        thread: u64,
        number: u64,
        until: u64,
        end: bool,
    ) -> Result<(), GitError> {
        let commit = self.within(
            until,
            &[
                "-c",
                "user.name=Nimbeam",
                "-c",
                "user.email=nimbeam@localhost",
                "commit-tree",
                "--no-gpg-sign",
                tree,
                "-m",
                "Nimbeam checkpoint",
            ],
            "",
        )?;
        let name = if end {
            end_ref(thread, number)
        } else {
            checkpoint_ref(thread, number)
        };
        self.within(until, &["update-ref", "--no-deref", &name, &commit, ""], "")?;
        Ok(())
    }

    pub fn capture(
        &self,
        thread: u64,
        number: u64,
        until: u64,
        end: bool,
    ) -> Result<GitReply, GitError> {
        if self
            .within(until, &["rev-parse", "--is-inside-work-tree"], "")
            .unwrap_or_default()
            != "true"
        {
            return Ok(GitReply::Captured {
                thread,
                until,
                number: 0,
                error: String::new(),
            });
        }
        self.require_trust()?;
        let temp = TempFile::create()?;
        let _lock = TempFile {
            path: format!("{}.lock", temp.path),
        };
        let tree = self.snapshot(&temp.path, until)?;
        self.pin(&tree, thread, number, until, end)?;
        Ok(GitReply::Captured {
            thread,
            until,
            number,
            error: String::new(),
        })
    }

    /// Restore only if both trees still match the confirmed preview.
    pub fn compare(
        &self,
        thread: u64,
        number: u64,
        expected: Option<&Preview>,
        undo: u64,
    ) -> Result<GitReply, GitError> {
        let prefix = self.run(&["rev-parse", "--show-prefix"], "")?;
        let root = self.at(self.run(&["rev-parse", "--show-toplevel"], "")?);
        let temp = TempFile::create()?;
        let index = &temp.path;
        let before = self.snapshot(index, 0)?;
        let target = root.run(
            &[
                "rev-parse",
                "--verify",
                &format!("{}^{{tree}}", checkpoint_ref(thread, number)),
            ],
            "",
        )?;
        let mut args = vec![
            "diff",
            "--no-renames",
            "--no-relative",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=all",
        ];
        let folder = format!("./{prefix}");
        let mut names = args.clone();
        names.extend(["--name-status", "-z", &before, &target, "--", &folder]);
        let raw = root.run(&names, index)?;
        let mut fields = raw.split('\0');
        let mut files = Vec::new();
        while let Some(status) = fields.next() {
            let kind = match status {
                "" => break,
                "A" => RestoreKind::Added,
                "D" => RestoreKind::Removed,
                "M" | "T" => RestoreKind::Changed,
                _ => return Err(GitError::new("Could not identify a file change.")),
            };
            let path = fields
                .next()
                .ok_or_else(|| GitError::new("Missing file path."))?
                .to_owned();
            files.push(RestoreFile { path, kind });
        }
        let preview = Preview {
            thread,
            number,
            count: files.len() as u64,
            files,
            before,
            target,
            prefix,
        };
        if expected != Some(&preview) || preview.count == 0 {
            return Ok(GitReply::Compared(preview));
        }
        root.require_trust()?;
        let extra = root.run(
            &[
                "ls-files",
                "--others",
                "--directory",
                "--no-empty-directory",
                "-z",
                "--",
                &folder,
            ],
            index,
        )?;
        check_collisions(&preview.files, &extra)?;
        let patch = TempFile::create()?;
        let output = format!("--output={}", patch.path);
        args.extend([
            "--binary",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            &output,
            &preview.before,
            &preview.target,
            "--",
            &folder,
        ]);
        root.run(&args, index)?;
        let mut apply = vec![
            "apply",
            "--index",
            "--whitespace=nowarn",
            "--no-ignore-whitespace",
            "--check",
        ];
        let mut check = apply.clone();
        check.push(&patch.path);
        root.run(&check, index)?;
        root.pin(&preview.before, thread, undo, 0, false)?;
        apply.extend(["--apply", &patch.path]);
        let error = root
            .run(&apply, index)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        Ok(GitReply::Restored { undo, error })
    }

    pub fn prune(&self, thread: u64) -> Result<GitReply, GitError> {
        if self
            .run(&["rev-parse", "--is-inside-work-tree"], "")
            .unwrap_or_default()
            != "true"
        {
            return Ok(GitReply::Pruned);
        }
        let prefix = format!("refs/nimbeam/{thread}/");
        let refs = self.run(&["for-each-ref", "--format=%(refname)", &prefix], "")?;
        let names: Vec<_> = refs.lines().filter(|n| n.starts_with(&prefix)).collect();
        if !names.is_empty() {
            self.require_trust()?;
            for name in names {
                self.run(&["update-ref", "--no-deref", "-d", name], "")?;
            }
        }
        Ok(GitReply::Pruned)
    }
}

fn check_collisions(changed: &[RestoreFile], extra: &str) -> Result<(), GitError> {
    if extra.is_empty() {
        return Ok(());
    }
    let paths: HashSet<_> = changed.iter().map(|f| f.path.as_str()).collect();
    for name in extra.split('\0') {
        let mut path = name.strip_suffix('/').unwrap_or(name);
        while !path.is_empty() {
            if paths.contains(path) {
                return Err(GitError::new(format!(
                    "Restoring {path} would replace an ignored file."
                )));
            }
            path = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }
    Ok(())
}
