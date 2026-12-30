use super::{
    Change, GitError, Repository,
    diff::sections,
    git::TempFile,
    process::{read_bytes, read_text},
};
use nimbeam_git::git::operation_in_progress;
use nimbeam_locale::t;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::Path};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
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

/// The options that let git read paths from its input.
const LISTED: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

pub(super) fn selected(files: &[Selection]) -> Vec<u8> {
    let paths: Vec<_> = files.iter().map(|f| f.path.as_bytes()).collect();
    paths.join(&0)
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
            return Err(GitError::new(t!(
                "The commit would overwrite staged changes in {path}.",
                path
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
        let add = ["add", "-A", LISTED[0], LISTED[1]];
        read_text(&add, self.execute(&add, index, selected(files), None)?)?;
        let args = [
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
            "--submodule=short",
            "--full-index",
        ];
        let diff = read_bytes(&args, self.execute(&args, index, Vec::new(), None)?)?;
        if !matches_review(files, &diff) {
            return Err(GitError::new(t!(
                "The files changed. Review the changes again."
            )));
        }
        drop(diff);
        // Publish the locked index only after the hooks and signing succeed.
        let [real, _] = self.git_paths(0)?;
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
        let reset = ["reset", "-q", LISTED[0], LISTED[1], &tree];
        read_text(&reset, self.execute(&reset, lock, selected(files), None)?)?;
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
            .commit_with_index(Path::new(&self.cwd), message, Path::new(index))
            .map_err(GitError::new)?;
        // Takes the changes of the hooks into the index, which is published even without them.
        let _ = self.take_hooked(files, &staged, &tree, lock);
        guard.publish(&real)
    }

    /// Gives an index the files that differ between a tree and the last commit, except those that
    /// the user has staged and not selected.
    fn take_hooked(
        &self,
        files: &[Selection],
        staged: &str,
        tree: &str,
        index: &str,
    ) -> Result<(), GitError> {
        let args = ["diff", "--no-renames", "--name-only", "-z", tree, "HEAD"];
        let hooked = self.run(&args, "")?;
        let mut kept: HashSet<_> = staged.split('\0').collect();
        kept.insert("");
        for file in files {
            kept.remove(file.path.as_str());
        }
        let paths: Vec<_> = hooked.split('\0').filter(|p| !kept.contains(p)).collect();
        // Without a path the reset would take the whole index.
        if paths.is_empty() {
            return Ok(());
        }
        let reset = ["reset", "-q", LISTED[0], LISTED[1], "HEAD"];
        let input = paths.join("\0").into_bytes();
        read_text(&reset, self.execute(&reset, index, input, None)?)?;
        Ok(())
    }

    pub fn check_operation(&self) -> Result<(), GitError> {
        let dir = self.run(&["rev-parse", "--absolute-git-dir"], "")?;
        if operation_in_progress(Path::new(&dir)) {
            return Err(GitError::new(t!(
                "Finish the Git operation in progress first."
            )));
        }
        Ok(())
    }
}
