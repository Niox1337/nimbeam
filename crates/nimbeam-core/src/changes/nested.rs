use super::{
    GitError, GitReply, GitWork, Preview, Report, Repository, RestoreFile, Sources, Worktree,
    checkpoint_ref, copies_folder, list_changes, worktree::unused,
};
use crate::remote::{Call, there};
use nimbeam_git::git::find_root;
use nimbeam_locale::t;
use std::{fs, path::Path, thread};

/// A folder with more repositories is a collection of projects.
const MOST: usize = 16;
const AT_ONCE: usize = 4;

/// The path of a folder below another one, which can be on a host.
pub fn below(folder: &str, name: &str) -> String {
    if name.is_empty() {
        return folder.into();
    }
    let path = winc_backend::join(Path::new(folder), name);
    path.to_string_lossy().into_owned()
}

/// The repositories below a folder that is in none itself.
pub fn repositories(folder: &str) -> Result<Vec<String>, GitError> {
    there(
        folder,
        || Call::Repositories,
        || super::reader(folder)?.parts(),
    )?
}

/// A repository below a folder and its changes.
pub type PartReport = (String, Result<Report, GitError>);

/// What has changed in each repository below a folder that is in none itself.
pub fn list_parts(
    folder: &str,
    sources: impl Fn(&str) -> Sources + Sync,
) -> Result<Vec<PartReport>, GitError> {
    let names = repositories(folder)?;
    let list = |name: &String| {
        let sources = Sources {
            space: space(name),
            ..sources(name)
        };
        let report = list_changes(&below(folder, name), &sources);
        (name.clone(), report)
    };
    Ok(at_once(&names, list))
}

/// What tells the checkpoints of a repository from those of the others in its folder.
fn space(name: &str) -> String {
    let hash = blake3::hash(name.as_bytes()).to_hex();
    format!("r{}/", &hash[..16])
}

/// Does the work for several repositories at the same time, in their order.
fn at_once<T: Send>(names: &[String], work: impl Fn(&String) -> T + Sync) -> Vec<T> {
    let mut all = Vec::new();
    for some in names.chunks(AT_ONCE) {
        thread::scope(|scope| {
            let jobs: Vec<_> = some.iter().map(|name| scope.spawn(|| work(name))).collect();
            all.extend(jobs.into_iter().filter_map(|job| job.join().ok()))
        })
    }
    all
}

fn find(folder: &Path, prefix: &str, deeper: bool, all: &mut Vec<String>) {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let folders = entries.filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir()));
    let mut names: Vec<_> = folders
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && name != "node_modules")
        .collect();
    names.sort();
    for name in names {
        if all.len() > MOST {
            return;
        }
        let path = folder.join(&name);
        let name = format!("{prefix}{name}");
        if path.join(".git").exists() {
            all.push(name)
        } else if deeper {
            find(&path, &format!("{name}/"), false, all)
        }
    }
}

/// Whether there is a file in a folder outside of these copies.
fn has_files(folder: &Path, copies: &[Worktree]) -> bool {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut entries = entries.filter(|e| {
        let path = e.path();
        e.file_name() != ".DS_Store" && !copies.iter().any(|c| Path::new(&c.path) == path)
    });
    entries.any(|e| {
        let folder = e.file_type().is_ok_and(|kind| kind.is_dir());
        !folder || has_files(&e.path(), copies)
    })
}

/// Removes a folder in which there are only empty folders.
fn remove_empty(folder: &Path) {
    let _ = fs::remove_file(folder.join(".DS_Store"));
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_empty(&entry.path())
        }
    }
    let _ = fs::remove_dir(folder);
}

impl Repository {
    /// The repositories below this folder, unless it is in one itself.
    pub(super) fn parts(&self) -> Result<Vec<String>, GitError> {
        let folder = Path::new(&self.cwd);
        let own = find_root(folder).is_some() && !self.ignored(0)?;
        if own || folder.parent().is_none() || std::env::home_dir().is_some_and(|h| h == folder) {
            return Ok(Vec::new());
        }
        let mut all = Vec::new();
        find(folder, "", true, &mut all);
        if all.len() > MOST {
            all.clear()
        }
        Ok(all)
    }

    /// One of the repositories below this folder.
    fn part(&self, name: &str) -> Self {
        Self {
            space: space(name),
            ..self.at(below(&self.cwd, name))
        }
    }

    /// Does the work in every one of these repositories.
    pub(super) fn each<T: Send>(
        &self,
        names: &[String],
        work: impl Fn(&Self) -> Result<T, GitError> + Sync,
    ) -> Result<Vec<(String, T)>, GitError> {
        let one = |name: &String| {
            let done = work(&self.part(name));
            let done = done.map_err(|e| e.within(name))?;
            Ok((name.clone(), done))
        };
        at_once(names, one).into_iter().collect()
    }

    pub(super) fn perform_parts(
        &self,
        names: &[String],
        work: &GitWork,
    ) -> Result<GitReply, GitError> {
        use GitWork::*;
        Ok(match work {
            Probe => GitReply::Folder(true),
            Capture {
                thread,
                number,
                until,
            } => {
                self.each(names, |r| r.capture(*thread, *number, *until, false))?;
                GitReply::Captured {
                    thread: *thread,
                    until: *until,
                    number: *number,
                    error: String::new(),
                }
            }
            End {
                thread,
                number,
                until,
            } => {
                self.each(names, |r| r.capture(*thread, *number, *until, true))?;
                GitReply::Ended(*thread, String::new())
            }
            Prune(thread) => {
                self.each(names, |r| r.prune(*thread))?;
                GitReply::Pruned(String::new())
            }
            Preview { thread, number } => {
                GitReply::Compared(self.compare_parts(names, *thread, *number)?)
            }
            Restore { preview, undo } => self.restore_parts(names, preview, *undo)?,
            Create(name) => GitReply::Created(self.copy_parts(names, name, false)?),
            Fork(name) => GitReply::Created(self.copy_parts(names, name, true)?),
            _ => unreachable!(),
        })
    }

    fn compare_parts(
        &self,
        names: &[String],
        thread: u64,
        number: u64,
    ) -> Result<Preview, GitError> {
        let known = |r: &Self| {
            let name = checkpoint_ref(thread, &r.space, number);
            r.run(&["rev-parse", "-q", "--verify", &name], "").is_ok()
        };
        // A repository that is newer than the checkpoint stays as it is.
        let found = self.each(names, |r| {
            let compared = known(r).then(|| r.compare(thread, number, None, 0));
            compared.transpose()
        })?;
        if found.iter().all(|(_, reply)| reply.is_none()) {
            return Err(GitError::new(t!("The checkpoint is gone.")));
        }
        let mut all = Preview::of(thread, number);
        for (name, reply) in found {
            if let Some(GitReply::Compared(part)) = reply
                && part.count > 0
            {
                all.count += part.count;
                all.files.extend(part.files.iter().map(|f| RestoreFile {
                    path: format!("{name}/{}", f.path),
                    kind: f.kind,
                }));
                all.parts.push((name, part))
            }
        }
        Ok(all)
    }

    fn restore_parts(
        &self,
        names: &[String],
        expected: &Preview,
        undo: u64,
    ) -> Result<GitReply, GitError> {
        let (thread, number) = (expected.thread, expected.number);
        let now = self.compare_parts(names, thread, number)?;
        if now != *expected || now.count == 0 {
            return Ok(GitReply::Compared(now));
        }
        let names: Vec<_> = now.parts.iter().map(|(name, _)| name.clone()).collect();
        self.each(&names, Self::require_trust)?;
        for (k, (name, part)) in now.parts.iter().enumerate() {
            let repo = self.part(name);
            let done = repo.compare(thread, number, Some(part), undo);
            let done = done.and_then(|reply| match reply {
                GitReply::Restored { error, .. } => Ok(error),
                _ => Err(GitError::new(t!("The files changed. Try again."))),
            });
            match done.map_err(|e| e.within(name)) {
                Ok(error) if error.is_empty() => {}
                Ok(error) => {
                    let error = format!("{name}: {error}");
                    return Ok(GitReply::Restored { undo, error });
                }
                Err(e) if k == 0 => return Err(e),
                Err(e) => {
                    let error = e.to_string();
                    return Ok(GitReply::Restored { undo, error });
                }
            }
        }
        Ok(GitReply::Restored {
            undo,
            error: String::new(),
        })
    }

    /// Creates a folder with a copy of every repository.
    fn copy_parts(&self, names: &[String], name: &str, fork: bool) -> Result<Worktree, GitError> {
        let own = Path::new(&self.cwd).file_name().and_then(|s| s.to_str());
        let base = format!("{}-{name}", own.unwrap_or("folder"));
        let parent = copies_folder()?;
        let mut free = (1u64..).map(|n| match n {
            1 => below(&parent, &base),
            n => below(&parent, &format!("{base}-{n}")),
        });
        let path = loop {
            let path = free.next().unwrap_or_default();
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(GitError::access(&path)),
            }
        };
        let mut copy = Worktree {
            origin: self.cwd.clone(),
            path,
            base: String::new(),
            branch: String::new(),
            inside: String::new(),
            repos: Vec::new(),
        };
        for part in names {
            let origin = below(&self.cwd, part);
            let repo = self.at(origin.clone());
            let place = below(&copy.path, part);
            let above = Path::new(&place).parent().map(fs::create_dir_all);
            let made = match above {
                Some(Err(_)) => Err(GitError::access(&place)),
                _ if fork => repo.fork_copy(&origin, name, Some(&place)),
                _ => repo.create_copy(&origin, name, Some(&place)),
            };
            match made {
                Ok(made) => copy.repos.push(made),
                Err(e) => {
                    for made in &copy.repos {
                        self.at(made.origin.clone()).discard_copy(made)
                    }
                    remove_empty(Path::new(&copy.path));
                    return Err(e.within(part));
                }
            }
        }
        copy.branch = copy.repos[0].branch.clone();
        Ok(copy)
    }

    /// Merges or removes the copies of all repositories of a folder, once every one of them can be.
    /// If one cannot be merged after all, the others go back to where they were.
    pub(super) fn finish_parts(&self, copy: &Worktree, remove: bool) -> Result<GitReply, GitError> {
        let folder = Path::new(&copy.path);
        if remove {
            unused(&copy.path)?;
            if has_files(folder, &copy.repos) {
                return Err(GitError::new(t!(
                    "The copy has files outside of its repositories."
                )));
            }
        }
        let mut told = Vec::new();
        let mut results = Vec::new();
        for check in [true, false] {
            let mut merged: Vec<(Self, String, String)> = Vec::new();
            for part in &copy.repos {
                if remove && !Path::new(&part.path).exists() {
                    continue;
                }
                let name = Path::new(&part.path).strip_prefix(folder);
                let name = name.map_or(&*part.path, |n| n.to_str().unwrap_or_default());
                let mut repo = self.at(part.path.clone());
                let origin = self.at(part.origin.clone());
                // The branch and its commit.
                let place = |r: &Self| {
                    let args = ["rev-parse", "HEAD", "--symbolic-full-name", "HEAD"];
                    r.run(&args, "")
                };
                let head = |r: &Self| r.run(&["rev-parse", "-q", "--verify", "HEAD"], "");
                let before = head(&origin);
                let top = repo.run(&["rev-parse", "--show-toplevel"], "");
                let done = top.and_then(|top| {
                    repo.cwd = top;
                    repo.finish_copy(part, remove, check)
                });
                match done.map_err(|e| e.within(name)) {
                    Ok(GitReply::Removed(warning)) if !warning.is_empty() => told.push(warning),
                    Ok(GitReply::Merged) if !check => {
                        let after = place(&origin)?;
                        results.push((name.to_owned(), true));
                        merged.push((origin, before?, after))
                    }
                    Ok(GitReply::Unchanged) if !check => results.push((name.to_owned(), false)),
                    Ok(_) => {}
                    Err(e) => {
                        let mut told = e.to_string();
                        for (origin, before, after) in &merged {
                            let back = place(origin).and_then(|now| match now == *after {
                                true => origin.run(&["reset", "-q", "--keep", before], ""),
                                false => Err(GitError::new(t!(
                                    "The branch changed. Review the changes again."
                                ))),
                            });
                            if let Err(back) = back {
                                told = format!("{told}\n{back}")
                            }
                        }
                        return Err(match merged.is_empty() {
                            true => e,
                            false => GitError::new(told),
                        });
                    }
                }
            }
        }
        if !remove {
            return Ok(match results.as_slice() {
                [(_, true)] => GitReply::Merged,
                [(_, false)] => GitReply::Unchanged,
                _ => GitReply::MergedParts(results),
            });
        }
        remove_empty(folder);
        Ok(GitReply::Removed(told.join("\n")))
    }
}
