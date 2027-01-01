use super::{
    GitError, GitReply, Repository,
    git::{TempFile, git_command},
    process::{read_bytes, read_text},
};
use crate::remote::{Call, there};
use nimbeam_locale::t;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};

/// `space` tells the repositories of one folder apart, which can be worktrees that share their refs.
pub fn checkpoint_ref(thread: u64, space: &str, number: u64) -> String {
    format!("refs/nimbeam/{thread}/{space}{number}")
}
pub(super) fn end_ref(thread: u64, space: &str, number: u64) -> String {
    format!("refs/nimbeam/{thread}/{space}end-{number}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreKind {
    Added,
    Changed,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreFile {
    pub path: String,
    pub kind: RestoreKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub thread: u64,
    pub number: u64,
    pub count: u64,
    pub files: Vec<RestoreFile>,
    /// What changes in each repository, if the folder holds several.
    #[serde(default)]
    pub parts: Vec<(String, Preview)>,
    before: String,
    target: String,
    prefix: String,
}

impl Preview {
    pub(super) fn of(thread: u64, number: u64) -> Self {
        Self {
            thread,
            number,
            count: 0,
            files: Vec::new(),
            parts: Vec::new(),
            before: String::new(),
            target: String::new(),
            prefix: String::new(),
        }
    }
}

/// What is in the files of a folder. Both are empty when it is not known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderState {
    pub now: String,
    /// At the end of a run.
    pub ended: String,
    /// What has happened to the files of the last commit, without files that are new.
    #[serde(default)]
    pub known: String,
    /// A number for each new file and what is in it.
    #[serde(default)]
    pub added: Vec<u64>,
}

/// Reads the state of a folder, and the one at the end of the run with this checkpoint.
pub fn folder_state(folder: &str, thread: u64, number: u64) -> Result<FolderState, GitError> {
    there(
        folder,
        || Call::State(thread, number),
        || git_command(folder, None)?.states(thread, number),
    )?
}

/// Monotonic nanoseconds for checkpoint deadlines.
pub fn checkpoint_now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// The state of a folder, and the paths whose files are not in it.
pub(super) struct Snapshot {
    pub tree: String,
    pub(super) skipped: Vec<Vec<u8>>,
}

/// A path that differs between two trees, with its entry in the first one.
struct Difference {
    mode: String,
    id: String,
    kind: RestoreKind,
    path: Vec<u8>,
}

fn time_left(until: u64) -> Result<Option<Duration>, GitError> {
    if until == 0 {
        return Ok(None);
    }
    match until.saturating_sub(checkpoint_now()) {
        0 => Err(GitError::new(t!("Checkpoint timed out."))),
        left => Ok(Some(Duration::from_nanos(left))),
    }
}

impl Repository {
    pub(super) fn within(
        &self,
        until: u64,
        args: &[&str],
        index: &str,
    ) -> Result<String, GitError> {
        self.run_timed(args, index, time_left(until)?)
    }

    /// Whether a rule keeps the folder and all its files out of the repository around it.
    pub(super) fn ignored(&self, until: u64) -> Result<bool, GitError> {
        self.matches_rule(until, &["--", "."])
    }

    fn matches_rule(&self, until: u64, rest: &[&str]) -> Result<bool, GitError> {
        let args = [&["--no-literal-pathspecs", "check-ignore", "-q"], rest].concat();
        let out = self.execute(&args, "", Vec::new(), time_left(until)?)?;
        Ok(out.status.success())
    }

    /// Whether git can record the files of the folder.
    pub(super) fn tracked(&self, until: u64) -> Result<bool, GitError> {
        let args = ["rev-parse", "--is-inside-work-tree"];
        let out = match self.execute(&args, "", Vec::new(), time_left(until)?) {
            Err(e) if e.is_io() => return Ok(false),
            out => out?,
        };
        Ok(read_text(&args, out).is_ok_and(|s| s == "true") && !self.ignored(until)?)
    }

    pub(super) fn snapshot(
        &self,
        real: &str,
        index: &str,
        until: u64,
    ) -> Result<Snapshot, GitError> {
        if Path::new(real)
            .try_exists()
            .map_err(|_| GitError::access(real))?
        {
            // Git reads files again that changed in the second its index was written. WSL 1 sometimes
            // fails to copy a file in the kernel, as `fs::copy` does.
            fs::metadata(real)
                .and_then(|m| m.modified())
                .and_then(|time| {
                    let mut copy = fs::File::create(index)?;
                    copy.write_all(&fs::read(real)?)?;
                    copy.set_modified(time)
                })
                .map_err(|_| GitError::access(real))?;
        } else {
            self.within(until, &["read-tree", "--empty"], index)?;
        }
        self.record_modules(index, until)?;
        let add = ["add", "-A", "--ignore-errors", "--", "."];
        let out = self.execute(&add, index, Vec::new(), time_left(until)?)?;
        let mut skipped = Vec::new();
        // Git adds nothing in a folder that a rule ignores, even with tracked files in it.
        let partly = out.status.code() == Some(1)
            && !self.matches_rule(until, &["--no-index", "--", "."])?;
        if partly {
            let rest = [
                "ls-files",
                "--others",
                "--modified",
                "--exclude-standard",
                "--full-name",
                "-z",
                "--",
                ".",
            ];
            let out = self.execute(&rest, index, Vec::new(), time_left(until)?)?;
            skipped = split_paths(&read_bytes(&rest, out)?)
        } else {
            read_text(&add, out)?;
        }
        let tree = self.within(until, &["write-tree"], index)?;
        Ok(Snapshot { tree, skipped })
    }

    /// Records the commits of the repositories inside this one and marks them as unchanged, so that
    /// git does not look for changes in them, which would start programs their settings name.
    fn record_modules(&self, index: &str, until: u64) -> Result<(), GitError> {
        let missing = |path: &[u8]| {
            std::str::from_utf8(path).is_ok_and(|p| !Path::new(&self.cwd).join(p).is_dir())
        };
        let (mut rest, mut modules) = (Vec::new(), Vec::new());
        self.stream(&["ls-files", "--stage", "-z"], "", |bytes| {
            rest.extend_from_slice(bytes);
            if let Some(end) = rest.iter().rposition(|b| *b == 0) {
                for entry in rest[..end].split(|b| *b == 0) {
                    if entry.starts_with(b"160000 ")
                        && let Some(at) = entry.iter().position(|b| *b == b'\t')
                        && !missing(&entry[at + 1..])
                    {
                        modules.extend_from_slice(&entry[at + 1..]);
                        modules.push(0)
                    }
                }
                rest.drain(..=end);
            }
            true
        })?;
        if modules.is_empty() {
            return Ok(());
        }
        let record = ["update-index", "-z", "--stdin"];
        let mark = ["update-index", "--assume-unchanged", "-z", "--stdin"];
        for args in [&record[..], &mark] {
            read_text(
                args,
                self.execute(args, index, modules.clone(), time_left(until)?)?,
            )?;
        }
        Ok(())
    }

    pub(super) fn commit_tree(
        &self,
        tree: &str,
        parents: &[&str],
        details: &str,
        until: u64,
    ) -> Result<String, GitError> {
        let mut args = vec![
            "-c",
            "user.name=Nimbeam",
            "-c",
            "user.email=nimbeam@localhost",
            "commit-tree",
            "--no-gpg-sign",
            tree,
            "-F",
            "-",
        ];
        for parent in parents {
            args.extend(["-p", parent])
        }
        let mut message = "Nimbeam checkpoint".to_owned();
        if !details.is_empty() {
            message += "\n\n";
            message += details
        }
        let out = self.execute(&args, "", message.into_bytes(), time_left(until)?)?;
        read_text(&args, out)
    }

    fn pin(
        &self,
        snapshot: &Snapshot,
        thread: u64,
        number: u64,
        until: u64,
        end: bool,
    ) -> Result<(), GitError> {
        let mut message = String::new();
        if !snapshot.skipped.is_empty() {
            let skipped = serde_json::to_string(&snapshot.skipped);
            message = skipped.map_err(|e| GitError::new(e.to_string()))?
        }
        let commit = self.commit_tree(&snapshot.tree, &[], &message, until)?;
        let name = if end {
            end_ref(thread, &self.space, number)
        } else {
            checkpoint_ref(thread, &self.space, number)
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
        if !self.tracked(until)? {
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
        let [real, objects] = self.git_paths(until)?;
        let (staged, staging) = self.staged(&objects)?;
        let snapshot = staged.snapshot(&real, &temp.path, until)?;
        staging.keep()?;
        self.pin(&snapshot, thread, number, until, end)?;
        Ok(GitReply::Captured {
            thread,
            until,
            number,
            error: String::new(),
        })
    }

    /// The state of the folder with those of the repositories below it.
    fn states(&self, thread: u64, number: u64) -> Result<FolderState, GitError> {
        let names = self.parts()?;
        if names.is_empty() {
            return self.state(thread, number);
        }
        let states = self.each(&names, |r| r.state(thread, number))?;
        let known = states.iter().all(|(_, state)| !state.ended.is_empty());
        let all = |of: fn(&FolderState) -> &str| {
            let lines = states.iter().map(|(name, s)| format!("{name} {}\n", of(s)));
            lines.collect::<String>()
        };
        Ok(FolderState {
            now: all(|s| &s.now),
            known: all(|s| &s.known),
            added: states.iter().flat_map(|(_, s)| &s.added).copied().collect(),
            ended: if known {
                all(|s| &s.ended)
            } else {
                String::new()
            },
        })
    }

    fn state(&self, thread: u64, number: u64) -> Result<FolderState, GitError> {
        if !self.tracked(0)? {
            return Ok(FolderState::default());
        }
        let prefix = self.run(&["rev-parse", "--show-prefix"], "")?;
        let prefix = prefix.trim_end_matches('/');
        let temp = TempFile::create()?;
        let [real, objects] = self.git_paths(0)?;
        let (staged, _staging) = self.staged(&objects)?;
        let snapshot = staged.snapshot(&real, &temp.path, 0)?;
        let tree = |repo: &Self, of: &str| {
            let name = format!("{of}:{prefix}");
            repo.run(&["rev-parse", "-q", "--verify", &name], "")
        };
        // Omitting the revision uses the empty tree before the first commit.
        let known = [
            "diff",
            "--cached",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--",
            ".",
        ];
        let changes = staged.run(&known, &temp.path)?;
        let is_new = |line: &&str| line.split('\t').next().is_some_and(|l| l.ends_with(" A"));
        let (new, old): (Vec<_>, Vec<_>) = changes.lines().partition(is_new);
        let mark = |lines: &[&str]| {
            let mut hash = DefaultHasher::new();
            (&self.cwd, lines).hash(&mut hash);
            hash.finish()
        };
        Ok(FolderState {
            known: format!("{:x}", mark(&old)),
            added: new.iter().map(|line| mark(&[line])).collect(),
            now: tree(&staged, &snapshot.tree)?,
            ended: tree(self, &end_ref(thread, &self.space, number)).unwrap_or_default(),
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
        let top = self.at(self.run(&["rev-parse", "--show-toplevel"], "")?);
        self.git
            .inspect(&self.trust_root())
            .map_err(GitError::new)?;
        let temp = TempFile::create()?;
        let index = &temp.path;
        let [real, objects] = self.git_paths(0)?;
        let (staged, staging) = self.staged(&objects)?;
        let root = staged.at(top.cwd.clone());
        let mut now = staged.snapshot(&real, index, 0)?;
        let name = checkpoint_ref(thread, &self.space, number);
        let mut target = root.run(&["rev-parse", "--verify", &format!("{name}^{{tree}}")], "")?;
        now.skipped.extend(root.skipped(&name)?);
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
        names.extend([
            "--raw",
            "--no-abbrev",
            "-z",
            &now.tree,
            &target,
            "--",
            &folder,
        ]);
        let raw = read_bytes(&names, root.execute(&names, index, Vec::new(), None)?)?;
        let differences = read_differences(&raw)?;
        let removed: Vec<_> = differences
            .iter()
            .filter(|d| d.kind == RestoreKind::Removed)
            .map(|d| d.path.as_slice())
            .collect();
        now.skipped.extend(root.ignored_by(&target, &removed)?);
        let paths = now.skipped.iter();
        let alone = paths.map(|p| p.strip_suffix(b"/").unwrap_or(p)).collect();
        let (kept, changed): (Vec<_>, Vec<_>) =
            differences.iter().partition(|d| covers(&alone, &d.path));
        if !kept.is_empty() {
            target = root.with_entries(&target, &kept)?
        }
        let files: Vec<_> = changed
            .iter()
            .map(|d| RestoreFile {
                path: String::from_utf8_lossy(&d.path).into_owned(),
                kind: d.kind,
            })
            .collect();
        let preview = Preview {
            count: files.len() as u64,
            files,
            before: now.tree.clone(),
            target,
            prefix,
            ..Preview::of(thread, number)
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
        staging.keep()?;
        top.pin(&now, thread, undo, 0, false)?;
        apply.extend(["--apply", &patch.path]);
        let error = top
            .run(&apply, index)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        Ok(GitReply::Restored { undo, error })
    }

    /// The paths that a checkpoint was made without.
    fn skipped(&self, name: &str) -> Result<Vec<Vec<u8>>, GitError> {
        let commit = self.run(&["cat-file", "commit", name], "")?;
        let last = commit.rsplit("\n\n").next().unwrap_or_default();
        Ok(serde_json::from_str(last).unwrap_or_default())
    }

    /// The paths that the rules in a tree ignore.
    fn ignored_by(&self, tree: &str, paths: &[&[u8]]) -> Result<Vec<Vec<u8>>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let temp = TempFile::create()?;
        let index = &temp.path;
        self.run(&["read-tree", tree], index)?;
        let rules = [
            "--no-literal-pathspecs",
            "ls-files",
            "-z",
            "--",
            ":(glob)**/.gitignore",
        ];
        let rules = read_bytes(&rules, self.execute(&rules, index, Vec::new(), None)?)?;
        let folder = TempFile {
            path: format!("{index}.rules"),
        };
        fs::create_dir(&folder.path).map_err(|_| GitError::access(&folder.path))?;
        let prefix = format!("--prefix={}/", folder.path);
        let write = ["checkout-index", "-z", "--stdin", &prefix];
        read_text(&write, self.execute(&write, index, rules, None)?)?;
        let dir = self.run(&["rev-parse", "--absolute-git-dir"], "")?;
        let dir = format!("--git-dir={dir}");
        let check = [
            "--no-literal-pathspecs",
            &dir,
            "--work-tree=.",
            "check-ignore",
            "--no-index",
            "-z",
            "--stdin",
        ];
        let paths: Vec<_> = paths.iter().map(|p| [b"./", *p].concat()).collect();
        let out = self
            .at(folder.path.clone())
            .execute(&check, "", paths.join(&0), None)?;
        if out.status.code() == Some(1) {
            return Ok(Vec::new());
        }
        let found = split_paths(&read_bytes(&check, out)?);
        Ok(found
            .iter()
            .filter_map(|p| Some(p.strip_prefix(b"./")?.to_vec()))
            .collect())
    }

    /// The tree with these paths as they were on the first side of the comparison.
    fn with_entries(&self, tree: &str, entries: &[&Difference]) -> Result<String, GitError> {
        let temp = TempFile::create()?;
        let index = &temp.path;
        self.run(&["read-tree", tree], index)?;
        let mut lines = Vec::new();
        for Difference { mode, id, path, .. } in entries {
            lines.extend_from_slice(format!("{mode} {id}\t").as_bytes());
            lines.extend_from_slice(path);
            lines.push(0);
        }
        let update = ["update-index", "-z", "--index-info"];
        read_text(&update, self.execute(&update, index, lines, None)?)?;
        self.run(&["write-tree"], index)
    }

    pub fn prune(&self, thread: u64) -> Result<GitReply, GitError> {
        if self
            .run(&["rev-parse", "--is-inside-work-tree"], "")
            .unwrap_or_default()
            != "true"
        {
            return Ok(GitReply::Pruned(String::new()));
        }
        self.remove_copies(thread)?;
        let prefix = format!("refs/nimbeam/{thread}/{}", self.space);
        let refs = self.run(&["for-each-ref", "--format=%(refname)", &prefix], "")?;
        let names: Vec<_> = refs.lines().filter(|n| n.starts_with(&prefix)).collect();
        if !names.is_empty() {
            self.require_trust()?;
            for name in names {
                self.run(&["update-ref", "--no-deref", "-d", name], "")?;
            }
        }
        Ok(GitReply::Pruned(String::new()))
    }
}

fn split_paths(list: &[u8]) -> Vec<Vec<u8>> {
    list.split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// Whether the path is one of these or in a folder among them.
fn covers(paths: &HashSet<&[u8]>, path: &[u8]) -> bool {
    let mut ends = path.iter().enumerate().filter(|(_, b)| **b == b'/');
    paths.contains(path) || ends.any(|(at, _)| paths.contains(&path[..at]))
}

fn read_differences(raw: &[u8]) -> Result<Vec<Difference>, GitError> {
    let mut fields = raw.split(|b| *b == 0);
    let mut all = Vec::new();
    while let Some(entry) = fields.next().filter(|entry| !entry.is_empty()) {
        let entry = String::from_utf8_lossy(entry);
        let parts: Vec<_> = entry.trim_start_matches(':').split(' ').collect();
        let [mode, _, id, _, status] = parts[..] else {
            return Err(GitError::new(t!("Could not identify a file change.")));
        };
        let kind = match status {
            "A" => RestoreKind::Added,
            "D" => RestoreKind::Removed,
            "M" | "T" => RestoreKind::Changed,
            _ => return Err(GitError::new(t!("Could not identify a file change."))),
        };
        let path = fields
            .next()
            .ok_or_else(|| GitError::new(t!("Missing file path.")))?
            .to_vec();
        all.push(Difference {
            mode: mode.into(),
            id: id.into(),
            kind,
            path,
        });
    }
    Ok(all)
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
                return Err(GitError::new(t!(
                    "Restoring {path} would replace an ignored file.",
                    path
                )));
            }
            path = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }
    Ok(())
}
