use super::{GitError, GitReply, Repository, below, copies_folder};
use crate::{archive::archived, timeline_dir};
use nimbeam_locale::t;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Worktree {
    pub origin: String,
    pub path: String,
    pub base: String,
    pub branch: String,
    /// The folder of the project below the root of the repository.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub inside: String,
    /// The copies of the repositories below a folder that is in none itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<Worktree>,
}

impl Worktree {
    /// The folder of the project in the copy.
    pub fn folder(&self) -> String {
        below(&self.path, &self.inside)
    }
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

/// Refuses when an archived thread of this computer uses the copy.
pub(super) fn unused(copy: &str) -> Result<(), GitError> {
    let (threads, skipped) = archived(&timeline_dir());
    if skipped {
        return Err(GitError::new(t!("Could not check all archived threads.")));
    }
    if threads
        .iter()
        .any(|t| Path::new(&t.folder).starts_with(copy))
    {
        return Err(GitError::new(t!("An archived thread uses this copy.")));
    }
    Ok(())
}

impl Repository {
    /// Creates a copy at `place`, or in the folder for copies.
    pub fn create_copy(
        &self,
        folder: &str,
        name: &str,
        place: Option<&str>,
    ) -> Result<Worktree, GitError> {
        self.require_trust()?;
        let base = self.run(&["symbolic-ref", "HEAD"], "")?;
        let head = self.run(&["rev-parse", "--verify", "HEAD"], "")?;
        let repo = Path::new(&self.cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("repository");
        let fixed = place.is_some();
        let place = match place {
            Some(place) => place.to_owned(),
            None => below(&copies_folder()?, &format!("{repo}-{name}")),
        };
        let mut path = place.clone();
        let mut branch = format!("nimbeam/{name}");
        let mut n = 1u64;
        while !fixed
            && Path::new(&path)
                .try_exists()
                .map_err(|_| GitError::access(&path))?
            || !self.run(&["branch", "--list", &branch], "")?.is_empty()
        {
            n += 1;
            if !fixed {
                path = format!("{place}-{n}")
            }
            branch = format!("nimbeam/{name}-{n}");
        }
        let add = ["worktree", "add", "-b", &branch, "--", &path, &head];
        self.asked().run(&add, "")?;
        Ok(Worktree {
            origin: folder.to_owned(),
            path,
            base,
            branch,
            inside: String::new(),
            repos: Vec::new(),
        })
    }

    pub fn clean(&self, branch: &str, removing: bool) -> Result<(), GitError> {
        if self.run(&["symbolic-ref", "HEAD"], "")? != branch {
            return Err(GitError::new(t!(
                "Switch {folder} back to {branch} first.",
                folder = self.cwd,
                branch
            )));
        }
        // Git stays out of the repositories inside this one, whose settings can name programs to start.
        let mut args = vec![
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--ignore-submodules=dirty",
        ];
        if removing {
            args.push("--ignored=matching");
        }
        if !self.run(&args, "")?.is_empty() {
            return Err(GitError::new(if removing {
                t!("The copy still has changes or ignored files.").to_owned()
            } else {
                t!("There are changes in {folder}.", folder = self.cwd)
            }));
        }
        self.check_operation()
    }

    /// Merges or removes a copy, or only finds out whether that is possible.
    pub fn finish_copy(
        &self,
        copy: &Worktree,
        remove: bool,
        check: bool,
    ) -> Result<GitReply, GitError> {
        self.require_trust()?;
        let mut origin = self.asked().at(copy.origin.clone());
        origin.cwd = origin.run(&["rev-parse", "--show-toplevel"], "")?;
        origin.require_trust()?;
        let copy_common = self
            .git
            .common_dir(Path::new(&self.cwd))
            .and_then(|p| fs::canonicalize(&p).map_err(|_| p.display().to_string()))
            .map_err(GitError::new)?;
        let origin_common = origin
            .git
            .common_dir(Path::new(&origin.cwd))
            .and_then(|p| fs::canonicalize(&p).map_err(|_| p.display().to_string()))
            .map_err(GitError::new)?;
        // Git writes paths of Windows with other separators.
        if Path::new(&self.cwd) != Path::new(&copy.path)
            || !copy.branch.starts_with("nimbeam/")
            || copy_common != origin_common
        {
            return Err(GitError::new(t!(
                "This copy no longer belongs to the original repository."
            )));
        }
        let branch = format!("refs/heads/{}", copy.branch);
        self.clean(&branch, remove)?;
        let tip = self.run(&["rev-parse", "--verify", "HEAD"], "")?;
        if remove {
            unused(&copy.path)?;
            if !origin
                .git
                .is_ancestor(Path::new(&origin.cwd), &tip, &copy.base)
            {
                return Err(GitError::new(t!(
                    "Merge the copy into its original branch first."
                )));
            }
            if check {
                return Ok(GitReply::Removed(String::new()));
            }
            origin.run(&["worktree", "remove", "--", &copy.path], "")?;
            let warning = match origin.run(&["update-ref", "-d", &branch, &tip], "") {
                Ok(text) => text,
                Err(e) if e.is_io() => t!("Git could not remove {branch}.", branch = copy.branch),
                Err(e) => e.to_string(),
            };
            return Ok(GitReply::Removed(warning));
        }
        origin.clean(&copy.base, false)?;
        if check {
            return Ok(GitReply::Merged);
        }
        if origin
            .git
            .is_ancestor(Path::new(&origin.cwd), &tip, &copy.base)
        {
            return Ok(GitReply::Unchanged);
        }
        if let Err(e) = origin.run(
            &[
                "-c",
                "merge.autostash=false",
                "merge",
                "--ff",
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
