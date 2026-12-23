use super::{GitError, GitReply, Repository};
use crate::{archive::archived, data_dir, timeline_dir};
use nimbeam_git::process::Cancel;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Worktree {
    pub origin: String,
    pub path: String,
    pub base: String,
    pub branch: String,
}

pub fn copy_name(prompt: &str) -> String {
    let mut name = String::new();
    let mut gap = false;
    for c in prompt.chars() {
        if !c.is_alphanumeric() {
            gap = !name.is_empty();
            continue;
        }
        if gap {
            name.push('-');
        }
        gap = false;
        name.push(c.to_lowercase().next().unwrap_or(c));
        if name.len() >= 36 {
            break;
        }
    }
    if name.is_empty() {
        "thread".into()
    } else {
        name
    }
}

impl Repository {
    pub fn create_copy(&self, folder: &str, name: &str) -> Result<Worktree, GitError> {
        self.require_trust()?;
        let base = self.run(&["symbolic-ref", "HEAD"], "")?;
        let head = self.run(&["rev-parse", "--verify", "HEAD"], "")?;
        let parent = format!("{}/worktrees", data_dir());
        fs::create_dir_all(&parent).map_err(|_| GitError::access(&parent))?;
        let repo = Path::new(&self.cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("repository");
        let resolved = fs::canonicalize(&parent).map_err(|_| GitError::access(&parent))?;
        let resolved = resolved.to_str().ok_or_else(|| GitError::access(&parent))?;
        let place = format!("{resolved}/{repo}-{name}");
        let mut path = place.clone();
        let mut branch = format!("nimbeam/{name}");
        let mut n = 1u64;
        while Path::new(&path)
            .try_exists()
            .map_err(|_| GitError::access(&path))?
            || !self.run(&["branch", "--list", &branch], "")?.is_empty()
        {
            n += 1;
            path = format!("{place}-{n}");
            branch = format!("nimbeam/{name}-{n}");
        }
        self.run(&["worktree", "add", "-b", &branch, "--", &path, &head], "")?;
        Ok(Worktree {
            origin: folder.to_owned(),
            path,
            base,
            branch,
        })
    }

    pub fn clean(&self, branch: &str, removing: bool) -> Result<(), GitError> {
        if self.run(&["symbolic-ref", "HEAD"], "")? != branch {
            return Err(GitError::new(format!(
                "Switch {} back to {branch} first.",
                self.cwd
            )));
        }
        let mut args = vec![
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ];
        if removing {
            args.push("--ignored=matching");
        }
        if !self.run(&args, "")?.is_empty() {
            return Err(GitError::new(if removing {
                "The copy still has changes or ignored files.".to_owned()
            } else {
                format!("There are changes in {}.", self.cwd)
            }));
        }
        self.check_operation()
    }

    pub fn finish_copy(&self, copy: &Worktree, remove: bool) -> Result<GitReply, GitError> {
        self.require_trust()?;
        let mut origin = self.at(copy.origin.clone());
        origin.cwd = origin.run(&["rev-parse", "--show-toplevel"], "")?;
        origin.require_trust()?;
        let cancel = Cancel::default();
        let copy_common = self
            .git
            .common_dir(Path::new(&self.cwd), &cancel)
            .and_then(|p| fs::canonicalize(&p).map_err(|_| p.display().to_string()))
            .map_err(GitError::new)?;
        let origin_common = origin
            .git
            .common_dir(Path::new(&origin.cwd), &cancel)
            .and_then(|p| fs::canonicalize(&p).map_err(|_| p.display().to_string()))
            .map_err(GitError::new)?;
        if self.cwd != copy.path
            || !copy.branch.starts_with("nimbeam/")
            || copy_common != origin_common
        {
            return Err(GitError::new(
                "This copy no longer belongs to the original repository.",
            ));
        }
        let branch = format!("refs/heads/{}", copy.branch);
        self.clean(&branch, remove)?;
        let tip = self.run(&["rev-parse", "--verify", "HEAD"], "")?;
        if remove {
            let (threads, skipped) = archived(&timeline_dir());
            if skipped {
                return Err(GitError::new("Could not check all archived threads."));
            }
            for t in threads {
                if t.folder == copy.path
                    || t.folder
                        .strip_prefix(&copy.path)
                        .is_some_and(|s| s.starts_with('/'))
                {
                    return Err(GitError::new("An archived thread uses this copy."));
                }
            }
            if !origin
                .git
                .is_ancestor(Path::new(&origin.cwd), &tip, &copy.base, &cancel)
            {
                return Err(GitError::new(
                    "Merge the copy into its original branch first.",
                ));
            }
            origin.run(&["worktree", "remove", "--", &copy.path], "")?;
            let warning = match origin.run(&["update-ref", "-d", &branch, &tip], "") {
                Ok(text) => text,
                Err(e) if e.is_io() => format!("Git could not remove {}.", copy.branch),
                Err(e) => e.to_string(),
            };
            return Ok(GitReply::Removed(warning));
        }
        origin.clean(&copy.base, false)?;
        let head = origin.run(&["rev-parse", "--verify", "HEAD"], "")?;
        origin.run(&["merge-tree", "--write-tree", &head, &tip], "")?;
        if let Err(e) = origin.run(
            &[
                "merge",
                "--ff",
                "--no-autostash",
                "--no-overwrite-ignore",
                "--no-edit",
                &tip,
            ],
            "",
        ) {
            if !e.is_io()
                && origin
                    .run(&["rev-parse", "-q", "--verify", "MERGE_HEAD"], "")
                    .unwrap_or_default()
                    == tip
            {
                origin.run(&["merge", "--abort"], "")?;
            }
            return Err(e);
        }
        Ok(GitReply::Merged)
    }
}
