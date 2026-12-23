use super::{Change, GitError, Repository, diff::sections, git::TempFile};
use nimbeam_git::git::{CommitOptions, Operation};
use std::{collections::HashSet, fs, path::Path};

#[derive(Clone, Debug)]
pub struct Selection {
    pub(super) path: String,
    pub(super) fingerprint: String,
}

impl Change {
    pub fn selection(&self) -> Selection {
        Selection {
            path: self.path.clone(),
            fingerprint: self.fingerprint.clone(),
        }
    }
}

pub(super) fn selected<'a>(mut args: Vec<&'a str>, files: &'a [Selection]) -> Vec<&'a str> {
    args.push("--");
    args.extend(files.iter().map(|f| f.path.as_str()));
    args
}

pub(super) fn matches_review(files: &[Selection], diff: &[u8]) -> bool {
    if files.is_empty() {
        return false;
    }
    let mut wanted: HashSet<_> = files
        .iter()
        .map(|f| f.fingerprint.as_str())
        .filter(|s| !s.is_empty())
        .collect();
    let mut unread = files.len() - wanted.len();
    for (file, _) in sections(diff) {
        let fingerprint = blake3::hash(file).to_hex();
        if wanted.remove(fingerprint.as_str()) {
            continue;
        }
        if unread == 0 {
            return false;
        }
        unread -= 1;
    }
    unread == 0 && wanted.is_empty()
}

pub(super) fn check_paths(
    files: &[Selection],
    staged: &str,
    changed: &str,
) -> Result<(), GitError> {
    let mut allowed: HashSet<_> = files.iter().map(|f| f.path.as_str()).collect();
    for path in staged.split('\0') {
        allowed.remove(path);
    }
    for path in changed.split('\0') {
        if !path.is_empty() && !allowed.contains(path) {
            return Err(GitError::new(format!(
                "The commit would overwrite staged changes in {path}."
            )));
        }
    }
    Ok(())
}

impl Repository {
    pub fn commit(
        &self,
        head: &str,
        branch: &str,
        files: &[Selection],
        message: &str,
    ) -> Result<(), GitError> {
        self.require_trust()?;
        self.check_head(head, branch)?;
        self.check_operation()?;
        let temp = TempFile::create()?;
        let index = &temp.path;
        self.run(
            &["read-tree", if head.is_empty() { "--empty" } else { head }],
            index,
        )?;
        self.run(&selected(vec!["add", "-A"], files), index)?;
        let mut diff = self.run(
            &[
                "-c",
                "core.quotepath=off",
                "-c",
                "diff.suppressBlankEmpty=false",
                "--no-pager",
                "diff",
                "--cached",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-relative",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "-U3",
                "--no-renames",
                "--full-index",
            ],
            index,
        )?;
        diff.push('\n');
        if !matches_review(files, diff.as_bytes()) {
            return Err(GitError::new(
                "The files changed. Review the changes again.",
            ));
        }
        drop(diff);
        // Publish the locked index only after the hooks and signing succeed.
        let real = self.run(
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
            "",
        )?;
        let lock = format!("{real}.lock");
        fs::File::create_new(&lock).map_err(|_| GitError::access(&lock))?;
        let guard = TempFile { path: lock };
        let lock = &guard.path;
        let tree = self.run(&["write-tree"], index)?;
        if Path::new(&real)
            .try_exists()
            .map_err(|_| GitError::access(&real))?
        {
            let bytes = fs::read(&real).map_err(|_| GitError::access(&real))?;
            fs::write(lock, bytes).map_err(|_| GitError::access(lock))?;
        } else {
            self.run(&["read-tree", "--empty"], lock)?;
        }
        let before = self.run(&["write-tree"], lock)?;
        self.run(&selected(vec!["reset", "-q", &tree], files), lock)?;
        let staged = self.run(
            &["diff", "--cached", "--no-renames", "--name-only", "-z"],
            "",
        )?;
        let changed = self.run(
            &[
                "diff",
                "--cached",
                "--no-renames",
                "--name-only",
                "-z",
                &before,
            ],
            lock,
        )?;
        check_paths(files, &staged, &changed)?;
        self.check_head(head, branch)?;
        self.git
            .commit_with_index(
                Path::new(&self.cwd),
                message,
                CommitOptions::default(),
                Some(Path::new(index)),
            )
            .map_err(GitError::new)?;
        guard.publish(&real)
    }

    pub fn check_operation(&self) -> Result<(), GitError> {
        let dir = self.run(&["rev-parse", "--absolute-git-dir"], "")?;
        if Operation::detect(Path::new(&dir)).is_some() {
            return Err(GitError::new("Finish the Git operation in progress first."));
        }
        Ok(())
    }
}
