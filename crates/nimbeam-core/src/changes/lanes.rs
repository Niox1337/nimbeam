use super::{GitError, GitReply, Repository, git::TempFile, process::read_text};
use crate::data_dir;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// A copy whose changes go into the project or into another copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub lane: usize,
    pub root: String,
    /// The commit with the last known content of the copy.
    pub head: String,
    /// The mark of the conflicts that were written to the files of the copy.
    pub mark: String,
}

/// Where the merged state goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Goal {
    /// The project folder. Of these copies, those without further changes are removed afterwards.
    Project(Vec<Source>),
    /// This copy, or a new one when there is none or it has further changes.
    Copy(Option<Source>),
}

/// Merges copies of the project into one state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyMerge {
    pub thread: u64,
    /// The commit with the last known content of the project, if there is one.
    pub trunk: String,
    /// Whether the current state of the project is part of the merge.
    pub project: bool,
    pub sources: Vec<Source>,
    pub goal: Goal,
}

/// A copy after a merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    pub root: String,
    /// The folder in the copy that matches the project folder.
    pub folder: String,
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeResult {
    Done(Option<Copied>),
    /// The files of a copy hold conflicts with this mark. An empty mark means the ones it had before.
    Conflict {
        lane: usize,
        files: Vec<String>,
        mark: String,
    },
    /// Copies cannot stand in for this folder.
    Unfit(String),
    Failed(String),
}

/// The commits the project and the copies hold now, and how the merge ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merged {
    pub thread: u64,
    pub trunk: String,
    pub heads: Vec<(usize, String)>,
    /// The folders of copies that are no longer used and stay because of further changes.
    pub kept: Vec<String>,
    pub result: MergeResult,
}

impl CopyMerge {
    pub(super) fn refused(&self, message: String) -> GitReply {
        GitReply::Joined(Merged {
            thread: self.thread,
            trunk: self.trunk.clone(),
            heads: vec![],
            kept: vec![],
            result: MergeResult::Failed(message),
        })
    }
}

/// The name of the copies of a thread, after the name of the repository.
fn copy_mark(thread: u64) -> String {
    format!("-{thread}-step")
}

fn copies_folder() -> Result<String, GitError> {
    let parent = format!("{}/worktrees", data_dir());
    fs::create_dir_all(&parent).map_err(|_| GitError::access(&parent))?;
    let place = fs::canonicalize(&parent).map_err(|_| GitError::access(&parent))?;
    let place = place.to_str().ok_or_else(|| GitError::access(&parent))?;
    Ok(crate::plain(place).to_owned())
}

/// Whether git can merge without a working tree, from the text of `git version`.
fn merges_trees(version: &str) -> bool {
    let mut numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse::<u64>().ok());
    (numbers.next(), numbers.next()) >= (Some(2), Some(38))
}

impl Repository {
    pub fn merge_copies(&self, work: &CopyMerge) -> Result<Merged, GitError> {
        let mut done = Merged {
            thread: work.thread,
            trunk: work.trunk.clone(),
            heads: vec![],
            kept: vec![],
            result: MergeResult::Done(None),
        };
        if let Some(reason) = self.unfit()? {
            done.result = MergeResult::Unfit(reason.into());
            return Ok(done);
        }
        self.require_trust()?;
        let prefix = self.run(&["rev-parse", "--show-prefix"], "")?;
        let top = self.at(self.run(&["rev-parse", "--show-toplevel"], "")?);
        let result = top.merge_all(work, &prefix, &mut done);
        done.result = result.unwrap_or_else(|e| MergeResult::Failed(e.to_string()));
        Ok(done)
    }

    fn unfit(&self) -> Result<Option<&'static str>, GitError> {
        if !self.tracked(0)? {
            return Ok(Some("this folder is not in a Git repository"));
        }
        if !merges_trees(&self.run(&["version"], "")?) {
            return Ok(Some("copies need Git 2.38 or newer"));
        }
        let top = self.at(self.run(&["rev-parse", "--show-toplevel"], "")?);
        let modules = top.run(&["ls-files", "--stage"], "")?;
        let module = modules.lines().any(|line| line.starts_with("160000 "));
        Ok(module.then_some("the repository has submodules"))
    }

    fn merge_all(
        &self,
        work: &CopyMerge,
        prefix: &str,
        done: &mut Merged,
    ) -> Result<MergeResult, GitError> {
        let mut sources = work.sources.clone();
        for source in &mut sources {
            source.head = self.at(source.root.clone()).record(&source.head)?;
            done.heads.push((source.lane, source.head.clone()));
            let files = self.marked(&source.head, &source.mark)?;
            if !files.is_empty() {
                return Ok(MergeResult::Conflict {
                    lane: source.lane,
                    files,
                    mark: String::new(),
                });
            }
        }
        let head = |copy: &Source| {
            let source = sources.iter().find(|s| s.lane == copy.lane);
            source.unwrap_or(copy).head.clone()
        };
        let clear = |copies: &[Source], done: &mut Merged| {
            let left = copies.iter().filter(|c| !self.remove(&c.root, &head(c)));
            done.kept.extend(left.map(|c| c.root.clone()));
            Ok(MergeResult::Done(None))
        };
        if let Goal::Project(copies) = &work.goal
            && sources.is_empty()
        {
            return clear(copies, done);
        }
        // A file that changes during the merge stops it before anything is written.
        for last in [false, true] {
            let mut all = String::new();
            if work.project {
                done.trunk = self.record(&done.trunk)?;
                all.clone_from(&done.trunk)
            }
            for source in &sources {
                let (head, files) = self.join(&all, &source.head)?;
                if files.is_empty() {
                    all = head;
                    continue;
                }
                self.at(source.root.clone()).show(&head)?;
                done.heads.push((source.lane, head));
                return Ok(MergeResult::Conflict {
                    lane: source.lane,
                    files,
                    mark: all,
                });
            }
            match &work.goal {
                Goal::Copy(copy) => {
                    let mut old = copy.as_ref().filter(|c| Path::new(&c.root).is_dir());
                    if let Some(copy) = old.take_if(|c| !self.holds(&c.root, &head(c))) {
                        done.kept.push(copy.root.clone())
                    }
                    let root = old.map_or("", |c| &c.root);
                    let copied = self.place(work.thread, root, prefix, all)?;
                    return Ok(MergeResult::Done(Some(copied)));
                }
                Goal::Project(copies) => match self.write(&done.trunk, &all) {
                    Ok(()) => {
                        done.trunk = all;
                        return clear(copies, done);
                    }
                    Err(e) if last || self.record(&done.trunk)? == done.trunk => return Err(e),
                    Err(_) => {}
                },
            }
        }
        Ok(MergeResult::Done(None))
    }

    /// The commit with the files of this folder now. It is `head` when nothing has changed.
    fn record(&self, head: &str) -> Result<String, GitError> {
        let temp = TempFile::create()?;
        let _lock = TempFile {
            path: format!("{}.lock", temp.path),
        };
        let [real, objects] = self.git_paths(0)?;
        let (staged, staging) = self.staged(&objects)?;
        let tree = staged.snapshot(&real, &temp.path, 0)?.tree;
        staging.keep()?;
        if head.is_empty() {
            return self.commit_tree(&tree, &[], "", 0);
        }
        if self.run(&["rev-parse", &format!("{head}^{{tree}}")], "")? == tree {
            return Ok(head.into());
        }
        self.commit_tree(&tree, &[head], "", 0)
    }

    /// The files of a commit that still hold conflicts with this mark.
    fn marked(&self, head: &str, mark: &str) -> Result<Vec<String>, GitError> {
        if mark.is_empty() {
            return Ok(vec![]);
        }
        let line = format!("<<<<<<< {mark}");
        let args = ["grep", "-l", "-z", "-F", "-e", &line, head];
        let out = self.execute(&args, "", Vec::new(), None)?;
        if out.status.code() == Some(1) {
            return Ok(vec![]);
        }
        let text = read_text(&args, out)?;
        let names = text.split('\0').filter(|name| !name.is_empty());
        let inside = |name: &str| name.split_once(':').map_or(name, |(_, n)| n).to_owned();
        Ok(names.map(inside).collect())
    }

    /// A commit with the changes of both, and the files in which they conflict.
    fn join(&self, ours: &str, theirs: &str) -> Result<(String, Vec<String>), GitError> {
        if ours.is_empty() {
            return Ok((theirs.into(), vec![]));
        }
        let args = [
            "merge-tree",
            "--write-tree",
            "--name-only",
            "-z",
            ours,
            theirs,
        ];
        let out = self.execute(&args, "", Vec::new(), None)?;
        let clean = out.status.success();
        if !clean && out.status.code() != Some(1) {
            read_text(&args, out)?;
            return Err(GitError::new("Git could not merge the copies."));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut parts = text.split('\0');
        let tree = parts.next().unwrap_or_default().trim();
        let files = parts.take_while(|name| !name.is_empty());
        let files: Vec<_> = files.map(str::to_owned).collect();
        if !clean && files.is_empty() {
            return Err(GitError::new("Git could not merge the copies."));
        }
        let files = if clean { vec![] } else { files };
        Ok((self.commit_tree(tree, &[ours, theirs], "", 0)?, files))
    }

    /// Writes what differs between two states to the folder. The index of the user stays as it is.
    fn write(&self, from: &str, to: &str) -> Result<(), GitError> {
        let temp = TempFile::create()?;
        let _lock = TempFile {
            path: format!("{}.lock", temp.path),
        };
        self.run(&["read-tree", from], &temp.path)?;
        let refresh = ["update-index", "-q", "--refresh"];
        self.execute(&refresh, &temp.path, Vec::new(), None)?;
        self.run(&["read-tree", "-m", "-u", from, to], &temp.path)?;
        Ok(())
    }

    /// Gives a copy the files of a commit.
    fn show(&self, head: &str) -> Result<(), GitError> {
        self.run(&["update-ref", "--no-deref", "HEAD", head], "")?;
        self.run(&["reset", "-q", "--hard", head], "")?;
        self.run(&["clean", "-fdq"], "")?;
        Ok(())
    }

    fn place(
        &self,
        thread: u64,
        root: &str,
        prefix: &str,
        head: String,
    ) -> Result<Copied, GitError> {
        let root = if root.is_empty() {
            let name = Path::new(&self.cwd).file_name().and_then(|s| s.to_str());
            let name = name.unwrap_or("repository");
            let base = Path::new(&copies_folder()?).join(format!("{name}{}", copy_mark(thread)));
            let base = base.to_string_lossy().into_owned();
            let free = (1u64..).map(|n| format!("{base}{n}"));
            let mut free = free.filter(|path| fs::symlink_metadata(path).is_err());
            let root = free.next().unwrap_or(base);
            self.run(
                &["worktree", "add", "-f", "--detach", "--", &root, &head],
                "",
            )?;
            root
        } else {
            self.at(root.into()).show(&head)?;
            root.into()
        };
        let mut folder = PathBuf::from(&root);
        folder.extend(prefix.split('/').filter(|name| !name.is_empty()));
        fs::create_dir_all(&folder).map_err(|_| GitError::access(&root))?;
        Ok(Copied {
            folder: folder.to_string_lossy().into_owned(),
            root,
            head,
        })
    }

    /// Whether the files of a copy are the ones of this commit.
    fn holds(&self, root: &str, head: &str) -> bool {
        let now = self.at(root.into()).record(head);
        now.is_ok_and(|now| now == head)
    }

    /// Removes a copy that has the files of this commit and nothing else. Returns whether it is gone.
    fn remove(&self, root: &str, head: &str) -> bool {
        let there = || Path::new(root).exists();
        if there() {
            if !self.holds(root, head) {
                return false;
            }
            // Git compares the files with the commit once more right before it removes them.
            let copy = self.at(root.into());
            let moved = copy.run(&["update-ref", "--no-deref", "HEAD", head], "");
            if moved
                .and_then(|_| copy.run(&["reset", "-q", head], ""))
                .is_err()
            {
                return false;
            }
        }
        let all = "status.showUntrackedFiles=normal";
        let _ = self.run(&["-c", all, "worktree", "remove", "--", root], "");
        !there()
    }

    /// Removes a copy whose changes are all in this folder.
    fn remove_merged(&self, root: &str) -> Result<(), GitError> {
        let copy = self.at(root.into());
        let line = copy.run(&["log", "-1", "--format=%H %ce"], "")?;
        // The changes before a commit of someone else are not known.
        let Some(base) = line.strip_suffix(" nimbeam@localhost") else {
            return Ok(());
        };
        let head = copy.record(base)?;
        let now = self.record(base)?;
        let (all, files) = self.join(&now, &head)?;
        let tree = |commit: &str| self.run(&["rev-parse", &format!("{commit}^{{tree}}")], "");
        if files.is_empty() && tree(&all)? == tree(&now)? {
            self.remove(root, &head);
        }
        Ok(())
    }

    /// Removes the copies the steps of a thread have left, unless they have changes of their own.
    pub(super) fn remove_copies(&self, thread: u64) -> Result<(), GitError> {
        let list = self.run(&["worktree", "list", "--porcelain"], "")?;
        let top = self.at(self.run(&["rev-parse", "--show-toplevel"], "")?);
        let parent = copies_folder()?;
        let mark = copy_mark(thread);
        for root in list.lines().filter_map(|l| l.strip_prefix("worktree ")) {
            let path = Path::new(root);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.parent() == Some(Path::new(&parent)) && name.contains(&mark) {
                self.require_trust()?;
                let _ = top.remove_merged(root);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::merges_trees;

    #[test]
    fn copies_need_a_git_that_merges_trees() {
        assert!(merges_trees("git version 2.38.0") && merges_trees("git version 3.0.1"));
        assert!(merges_trees("git version 2.50.1 (Apple Git-155)"));
        assert!(!merges_trees("git version 2.37.9.windows.1") && !merges_trees("git version"));
    }
}
