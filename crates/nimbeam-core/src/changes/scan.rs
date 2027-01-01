use super::{
    Change, GitError, Repository,
    checkpoint::end_ref,
    checkpoint_ref,
    diff::boundary,
    git::{TempFile, git_command},
    process::{BytesOutput, read_text},
    read_diff,
    search::PATCH_LIMIT,
};
use crate::{
    files::FILE_LIMIT,
    remote::{Call, there},
};
use nimbeam_locale::t;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::Path,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    #[default]
    Working,
    Staged,
    Last,
    Prompt(u64),
    Branch,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Comparison {
    pub root: String,
    /// The folder of the project below the root.
    pub prefix: String,
    /// Whether changes outside of that folder count too.
    whole: bool,
    base: String,
    target: String,
    cached: bool,
    ignore: bool,
}

impl Comparison {
    /// The compared folder, seen from the root.
    fn folder(&self) -> String {
        format!("./{}", if self.whole { "" } else { &self.prefix })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub tracked: bool,
    pub changes: Vec<Change>,
    pub head: String,
    pub branch: String,
    pub ahead: u64,
    /// Where a push goes, as the remote and the full name of the reference there.
    pub push: Option<(String, String)>,
    pub staged: bool,
    #[serde(default)]
    pub staged_only: usize,
    pub merge_base: String,
    pub checkpoints: Vec<u64>,
    pub scope: Scope,
    pub comparison: Comparison,
}
impl Default for Report {
    fn default() -> Self {
        Self {
            tracked: true,
            changes: Vec::new(),
            head: String::new(),
            branch: String::new(),
            ahead: 0,
            push: None,
            staged: false,
            staged_only: 0,
            merge_base: String::new(),
            checkpoints: Vec::new(),
            scope: Scope::Working,
            comparison: Comparison::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Sources {
    pub thread: u64,
    pub prompts: Vec<u64>,
    pub last: u64,
    pub original: String,
    pub scope: Scope,
    pub ignore: bool,
    /// Set for one of several repositories in a folder.
    #[serde(default)]
    pub space: String,
}

pub fn reader(folder: &str) -> Result<Repository, GitError> {
    reader_with_path(folder, None)
}
pub fn reader_with_path(folder: &str, path: Option<&str>) -> Result<Repository, GitError> {
    git_command(folder, path)
}

/// Lists the changes in a folder, also in one of a host.
pub fn list_changes(folder: &str, src: &Sources) -> Result<Report, GitError> {
    there(
        folder,
        || Call::Changes(src.clone()),
        || reader(folder)?.list_changes(src),
    )?
}

pub fn load_change(folder: &str, c: &Comparison, file: &Change) -> Result<Change, GitError> {
    there(
        folder,
        || Call::Change(c.clone(), file.clone()),
        || reader(folder)?.load_change(c, file),
    )?
}

#[derive(Serialize, Deserialize)]
pub struct ReviewFile {
    pub change: Change,
    pub lines: u64,
    #[serde(default)]
    pub old_lines: Option<u64>,
    pub text: Option<String>,
}

/// Returns the right side only for an expansion of this exact patch.
pub fn load_review(
    folder: &str,
    c: &Comparison,
    file: &Change,
    expand: &str,
) -> Result<ReviewFile, GitError> {
    there(
        folder,
        || Call::Review(c.clone(), file.summary(), expand.into()),
        || {
            let root = reader(folder)?.at(c.root.clone());
            let mut change = root.load_change(c, file)?;
            let mut lines = 0;
            let mut text = None;
            if change.has_context() {
                let expanding = !expand.is_empty() && change.mark() == expand;
                let working = !c.cached && c.target.is_empty() && !c.ignore;
                let source = if expanding {
                    Some(root.review_text(c, &change)?)
                } else if working {
                    root.review_text(c, &change).ok()
                } else {
                    None
                };
                if let Some(value) = source {
                    if working {
                        change.check_copies(&value);
                    }
                    lines = value.lines().count() as u64;
                    text = expanding.then_some(value);
                } else if change.runs.last().is_some_and(|run| {
                    run.kind == super::LineKind::Same && run.text.lines().nth(2).is_some()
                }) {
                    lines = root.review_lines(c, &change).unwrap_or(0);
                }
            }
            let old_lines = (c.ignore && lines > 0).then(|| {
                root.run(
                    &["grep", "-h", "-c", "-e", "^", &c.base, "--", &change.path],
                    "",
                )
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
            });
            Ok(ReviewFile {
                change,
                lines,
                old_lines,
                text,
            })
        },
    )?
}

/// Loads all files at once and without their lines. A file that is no longer changed is left out.
pub fn load_marks(folder: &str, c: &Comparison, files: &[Change]) -> Result<Vec<Change>, GitError> {
    there(
        folder,
        || Call::Marks(c.clone(), files.to_vec()),
        || reader(folder)?.load_marks(c, files),
    )?
}

impl Repository {
    fn review_lines(&self, c: &Comparison, file: &Change) -> Option<u64> {
        let size = if c.cached || !c.target.is_empty() {
            self.run(&["cat-file", "-s", &file.right_blob], "")
                .ok()?
                .parse()
                .ok()?
        } else {
            Path::new(&c.root)
                .join(&file.path)
                .symlink_metadata()
                .ok()?
                .len()
        };
        if size > FILE_LIMIT {
            return None;
        }
        let mut args = vec!["grep", "-h", "-c", "-e", "^"];
        if c.cached {
            args.push("--cached");
        } else if !c.target.is_empty() {
            args.push(&c.target);
        } else if file.replaced {
            args.push("--untracked");
        }
        args.extend(["--", &file.path]);
        self.run(&args, "").ok()?.parse().ok()
    }

    fn review_text(&self, c: &Comparison, file: &Change) -> Result<String, GitError> {
        let changed = || GitError::new(t!("The file changed. Refresh Changes."));
        let large = || GitError::new(t!("File larger than 2 MB"));
        let bytes = if c.cached || !c.target.is_empty() {
            let blob = self.output(
                &["cat-file", "blob", &file.right_blob],
                "",
                false,
                Some(FILE_LIMIT),
            )?;
            if blob.truncated {
                return Err(large());
            }
            blob.stdout
        } else {
            let path = Path::new(&c.root).join(&file.path);
            if path.symlink_metadata().is_ok_and(|m| m.len() > FILE_LIMIT) {
                return Err(large());
            }
            let bytes = crate::bounded(&path, FILE_LIMIT, true).ok_or_else(changed)?;
            let args = ["hash-object", "--stdin", &format!("--path={}", file.path)];
            if read_text(&args, self.execute(&args, "", bytes.clone(), None)?)? != file.right_blob {
                return Err(changed());
            }
            bytes
        };
        String::from_utf8(bytes).map_err(|_| GitError::new(t!("Could not read changes.")))
    }

    fn default_ref(&self, remotes: &str) -> String {
        let mut names = remotes.lines();
        let remote = match (names.next(), names.next()) {
            (Some(name), None) => name,
            _ => "origin",
        };
        let name = self
            .run(
                &["symbolic-ref", "-q", &format!("refs/remotes/{remote}/HEAD")],
                "",
            )
            .unwrap_or_default();
        if !name.is_empty() {
            return name;
        }
        let local = self
            .run(&["var", "GIT_DEFAULT_BRANCH"], "")
            .or_else(|_| self.run(&["config", "--get", "init.defaultBranch"], ""))
            .unwrap_or_default();
        if local.is_empty() {
            String::new()
        } else {
            format!("refs/heads/{local}")
        }
    }

    fn branches(&self, report: &mut Report, original: &str) -> Result<(), GitError> {
        let root = Path::new(&self.cwd);
        report.head = self
            .run(&["rev-parse", "-q", "--verify", "HEAD"], "")
            .unwrap_or_default();
        report.branch = self.git.current_branch(root).unwrap_or_default();
        if report.head.is_empty() {
            return Ok(());
        }
        let remotes = self.git.remotes(root).map_err(GitError::new)?.join("\n");
        let default;
        let base = if original.is_empty() {
            default = self.default_ref(&remotes);
            &default
        } else {
            original
        };
        if base.starts_with("refs/") {
            report.merge_base = self
                .git
                .merge_base(root, &report.head, base)
                .unwrap_or_default();
        }
        if !remotes.is_empty() && !report.branch.is_empty() {
            let count = self
                .run(&["rev-list", "--count", "@{upstream}..HEAD"], "")
                .or_else(|_| self.run(&["rev-list", "--count", "HEAD", "--not", "--remotes"], ""))
                .unwrap_or_default();
            report.ahead = count.parse().unwrap_or_default();
            if report.ahead > 0 {
                report.push = self.push_target(&report.branch)
            }
        }
        Ok(())
    }

    // A later prompt can supply the end tree when the current prompt has no end ref.
    fn sources(&self, src: &Sources, report: &mut Report) -> Result<(), GitError> {
        let mut refs = HashMap::new();
        let raw;
        if src.last != 0 || !src.prompts.is_empty() {
            raw = self.run(
                &[
                    "for-each-ref",
                    "--format=%(refname) %(objectname)",
                    &format!("refs/nimbeam/{}/", src.thread),
                ],
                "",
            )?;
            for line in raw.lines() {
                if let Some((name, id)) = line.split_once(' ')
                    && !id.contains(' ')
                {
                    refs.insert(name, id);
                }
            }
        }
        let last = if refs.contains_key(checkpoint_ref(src.thread, &src.space, src.last).as_str()) {
            src.last
        } else {
            0
        };
        let number = match src.scope {
            Scope::Last => last,
            Scope::Prompt(n) => n,
            _ => 0,
        };
        let cmp = &mut report.comparison;
        if last != 0 {
            report.checkpoints.push(last);
        }
        let mut next = "";
        for &n in &src.prompts {
            let Some(&start) = refs.get(checkpoint_ref(src.thread, &src.space, n).as_str()) else {
                continue;
            };
            if n != last {
                report.checkpoints.push(n);
            }
            if number == n {
                cmp.base = start.to_owned();
                cmp.target = refs
                    .get(end_ref(src.thread, &src.space, n).as_str())
                    .copied()
                    .unwrap_or(next)
                    .to_owned();
            }
            next = start;
        }
        if number == last && last != 0 && cmp.base.is_empty() {
            cmp.base = refs
                .get(checkpoint_ref(src.thread, &src.space, last).as_str())
                .copied()
                .unwrap_or_default()
                .to_owned();
            cmp.target = refs
                .get(end_ref(src.thread, &src.space, last).as_str())
                .copied()
                .unwrap_or_default()
                .to_owned();
        }
        if !cmp.base.is_empty() {
            report.scope = src.scope;
        } else if src.scope == Scope::Branch && !report.merge_base.is_empty() {
            report.scope = Scope::Branch;
            cmp.base = report.merge_base.clone();
            cmp.target = report.head.clone();
        } else {
            cmp.base = if report.head.is_empty() {
                self.git
                    .empty_tree(Path::new(&self.cwd))
                    .map_err(GitError::new)?
            } else {
                report.head.clone()
            };
            if src.scope == Scope::Staged && report.staged {
                report.scope = Scope::Staged;
                cmp.cached = true;
            }
        }
        Ok(())
    }

    fn names(&self, args: &[&str]) -> Result<String, GitError> {
        String::from_utf8(self.output(args, "", false, None)?.stdout)
            .map_err(|_| GitError::new(t!("A file name is not valid UTF-8.")))
    }

    // A staged deletion can leave a working file at the same path.
    fn extras(&self, report: &mut Report, folder: &str) -> Result<(), GitError> {
        let paths = self.names(&[
            "ls-files",
            "-z",
            "--others",
            "--exclude-standard",
            "--",
            folder,
        ])?;
        if paths.is_empty() {
            return Ok(());
        }
        let known: HashMap<_, _> = report
            .changes
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path.clone(), i))
            .collect();
        let c = &report.comparison;
        for path in paths
            .split('\0')
            .filter(|p| !p.is_empty() && !p.ends_with('/'))
        {
            let old = known.get(path);
            let mut file = Change {
                path: path.to_owned(),
                extra: old.is_none(),
                replaced: old.is_some(),
                ..Default::default()
            };
            if old.is_none()
                && let Some(added) = new_file(&format!("{}/{path}", c.root), c.ignore)
            {
                file.added = added;
                report.changes.push(file);
                continue;
            }
            let args = file.arguments(c, true);
            let link = file.extra && is_link(c, path);
            let raw = match self.output(&args, "", file.extra, None) {
                Ok(result) => String::from_utf8_lossy(&result.stdout).into_owned(),
                // A file that cannot be read has no counts.
                Err(e) if e.is_io() || !file.extra => return Err(e),
                Err(_) => {
                    report.changes.push(file);
                    continue;
                }
            };
            if !raw.is_empty() {
                counts(&raw, &mut file)?;
            } else if link {
                file.added = 1
            }
            if let Some(&i) = old {
                if raw.is_empty() {
                    file.path.clear();
                }
                report.changes[i] = file;
            } else if !raw.is_empty() || link {
                report.changes.push(file);
            }
        }
        report.changes.retain(|f| !f.path.is_empty());
        Ok(())
    }

    pub fn list_changes(&self, src: &Sources) -> Result<Report, GitError> {
        let mut report = Report::default();
        if self.ignored(0)? {
            report.tracked = false;
            return Ok(report);
        }
        report.comparison.prefix = self.run(&["rev-parse", "--show-prefix"], "")?;
        report.comparison.root = self.run(&["rev-parse", "--show-toplevel"], "")?;
        report.comparison.ignore = src.ignore;
        let root = self.at(report.comparison.root.clone());
        let _ = root
            .git()
            .inspect(&root.trust_root())
            .map_err(GitError::new)?;
        // A copy is merged and removed as a whole.
        report.comparison.whole = !src.original.is_empty();
        let folder = report.comparison.folder();
        root.branches(&mut report, &src.original)?;
        let staged = root.names(&[
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--ignore-submodules=dirty",
            "--name-only",
            "-z",
            "--",
            &folder,
        ])?;
        report.staged = !staged.is_empty();
        root.sources(src, &mut report)?;
        let mut args = diff_args(&report.comparison, true, false, &report.comparison.base);
        args.push(&folder);
        scan_report(&root.names(&args)?, &mut report)?;
        if report.comparison.target.is_empty() && !report.comparison.cached {
            root.extras(&mut report, &folder)?;
        }
        if report.scope == Scope::Working && report.staged {
            let listed: HashSet<_> = report.changes.iter().map(|f| f.path.as_str()).collect();
            report.staged_only = staged
                .split_terminator('\0')
                .filter(|p| !listed.contains(p))
                .count();
        }
        Ok(report)
    }

    /// The change that adds a link, whatever the link points to.
    fn read_link(&self, c: &Comparison, file: &Change) -> Result<BytesOutput, GitError> {
        let temp = TempFile::create()?;
        let index = &temp.path;
        let [_, objects] = self.git_paths(0)?;
        let (staged, _staging) = self.staged(&objects)?;
        staged.run(&["read-tree", "--empty"], index)?;
        staged.run(&["add", "--", &file.path], index)?;
        let mut args = diff_args(c, false, false, &c.base);
        args.insert(args.len() - 2, "--cached");
        args.push(&file.path);
        staged.output(&args, index, false, Some(PATCH_LIMIT))
    }

    pub fn load_change(&self, c: &Comparison, file: &Change) -> Result<Change, GitError> {
        let root = self.at(c.root.clone());
        let result = if file.extra && is_link(c, &file.path) {
            root.read_link(c, file)?
        } else {
            root.output(&file.arguments(c, false), "", file.extra, Some(PATCH_LIMIT))?
        };
        if result.truncated {
            return Ok(Change {
                large: true,
                ..file.summary()
            });
        }
        let mut changes = read_diff(&result.stdout, false).into_iter();
        let Some(mut change) = changes.next() else {
            return Err(GitError::new(t!("The file changed. Refresh Changes.")));
        };
        if changes.next().is_some() {
            return Err(GitError::new(t!("The path now contains several changes.")));
        }
        change.path.clone_from(&file.path);
        change.extra = file.extra;
        change.replaced = file.replaced;
        Ok(change)
    }

    /// Collects the files of a diff by their first line. Those that are large or there twice have
    /// no mark.
    fn read_marks(
        &self,
        args: &[&str],
        index: &str,
        found: &mut HashMap<String, Change>,
    ) -> Result<(), GitError> {
        const LIMIT: usize = PATCH_LIMIT as usize;
        const NEXT: &[u8] = b"\ndiff --git ";
        let unread = || Change {
            large: true,
            ..Default::default()
        };
        let mut add = |file: &[u8]| {
            // Git names a conflict before the file that has it.
            let own = &file[..boundary(file, b"\n* Unmerged path ")];
            let change = read_diff(own, false).pop();
            let mut change = change.filter(|_| own.len() <= LIMIT).unwrap_or_else(unread);
            change.fold();
            change.hunks.clear();
            let first = own.split(|&b| b == b'\n').next().unwrap_or_default();
            found
                .entry(String::from_utf8_lossy(first).into_owned())
                .and_modify(|twice| *twice = unread())
                .or_insert(change);
        };
        let (mut buf, mut from) = (Vec::new(), 0);
        let status = self.stream(args, index, |bytes| {
            buf.extend_from_slice(bytes);
            loop {
                let end = from + boundary(&buf[from..], NEXT);
                if end == buf.len() {
                    break;
                }
                add(&buf[..end]);
                buf.drain(..end);
                from = 0;
            }
            from = buf.len().saturating_sub(NEXT.len() - 1);
            if from > LIMIT {
                buf.drain(LIMIT + 1..from);
                from = LIMIT + 1
            }
            true
        })?;
        add(&buf);
        if status.is_some_and(|s| s.success()) {
            Ok(())
        } else {
            Err(GitError::new(t!("Could not read changes.")))
        }
    }

    pub fn load_marks(&self, c: &Comparison, files: &[Change]) -> Result<Vec<Change>, GitError> {
        let root = self.at(c.root.clone());
        // Git writes such a name in quotes.
        let quoted = |b: u8| b.is_ascii_control() || matches!(b, b'"' | b'\\');
        let alone = |f: &Change| f.replaced || f.path.bytes().any(quoted);
        let mut found = HashMap::new();
        if files.iter().any(|f| !f.extra) {
            let folder = c.folder();
            let mut args = diff_args(c, false, false, &c.base);
            args.push(&folder);
            root.read_marks(&args, "", &mut found)?;
        }
        let extra = files.iter().filter(|f| f.extra && !alone(f));
        if extra.clone().next().is_some() {
            let temp = TempFile::create()?;
            let index = &temp.path;
            let tree = root
                .git
                .empty_tree(Path::new(&root.cwd))
                .map_err(GitError::new)?;
            root.run(&["read-tree", "--empty"], index)?;
            // Git compares the files themselves, because the entries have no file times.
            let entries = extra.map(|f| format!("100644 {tree}\t{}\0", f.path));
            let entries = entries.collect::<String>().into_bytes();
            let args = ["update-index", "-z", "--index-info"];
            read_text(&args, root.execute(&args, index, entries, None)?)?;
            // The other diff of a new file always shows whether it is executable.
            let mut args = vec!["-c", "core.fileMode=true"];
            args.extend(diff_args(c, false, false, &tree));
            root.read_marks(&args, index, &mut found)?;
        }
        let mut all = Vec::new();
        for file in files {
            if alone(file) {
                match root.load_change(c, file) {
                    Ok(mut change) => {
                        change.fold();
                        change.hunks.clear();
                        all.push(change)
                    }
                    Err(e) if e.is_io() => return Err(e),
                    Err(_) => {}
                }
            } else if let Some(read) = found.get(&format!("diff --git a/{0} b/{0}", file.path)) {
                let known = if read.large { file } else { read };
                all.push(Change {
                    path: file.path.clone(),
                    extra: file.extra,
                    replaced: file.replaced,
                    large: read.large,
                    ..known.clone()
                })
            }
        }
        Ok(all)
    }
}

fn diff_args<'a>(c: &'a Comparison, stats: bool, extra: bool, base: &'a str) -> Vec<&'a str> {
    let mut args = vec![
        "-c",
        "core.quotepath=off",
        "-c",
        "diff.suppressBlankEmpty=false",
        "--no-pager",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--no-renames",
        "--submodule=short",
        "--full-index",
    ];
    if stats {
        args.extend(["--numstat", "-z"]);
    } else {
        args.push("-U3");
    }
    if c.ignore {
        args.extend(["--ignore-all-space", "--ignore-blank-lines"]);
    }
    if extra {
        args.extend(["--no-index", "--", "/dev/null"]);
    } else {
        args.push("--ignore-submodules=dirty");
        if c.cached {
            args.push("--cached");
        }
        args.push(base);
        if !c.target.is_empty() {
            args.push(&c.target);
        }
        args.push("--");
    }
    args
}

impl Change {
    pub fn arguments(&self, c: &Comparison, stats: bool) -> Vec<String> {
        let replaced;
        let base = if self.replaced {
            replaced = format!("{}:{}", c.base, self.path);
            &replaced
        } else {
            &c.base
        };
        let mut args = diff_args(c, stats, self.extra, base);
        args.push(&self.path);
        args.into_iter().map(str::to_owned).collect()
    }
}

fn counts(raw: &str, change: &mut Change) -> Result<(), GitError> {
    let Some((added, rest)) = raw.split_once('\t') else {
        return Err(GitError::new(t!("Could not read file counts.")));
    };
    let Some((removed, path)) = rest.split_once('\t') else {
        return Err(GitError::new(t!("Could not read file counts.")));
    };
    change.added = added.parse().unwrap_or_default();
    change.removed = removed.parse().unwrap_or_default();
    if change.path.is_empty() {
        change.path = path.to_owned();
    }
    Ok(())
}

pub(super) fn scan_report(raw: &str, report: &mut Report) -> Result<(), GitError> {
    for record in raw.split('\0').filter(|s| !s.is_empty()) {
        let mut file = Change::default();
        counts(record, &mut file)?;
        if file.path.is_empty() {
            return Err(GitError::new(t!("Missing file name in changes.")));
        }
        report.changes.push(file);
    }
    Ok(())
}

fn is_link(c: &Comparison, path: &str) -> bool {
    fs::symlink_metadata(Path::new(&c.root).join(path)).is_ok_and(|m| m.is_symlink())
}

/// The number of lines in a new file. With `ignore`, a file of blank lines has none.
fn new_file(path: &str, ignore: bool) -> Option<u64> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000);
    }
    let file = opts.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > PATCH_LIMIT {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    file.take(PATCH_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > PATCH_LIMIT {
        return None;
    }
    let blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    if bytes.is_empty() || bytes.contains(&0) || ignore && bytes.iter().all(blank) {
        return Some(0);
    }
    Some(
        bytes.iter().filter(|&&b| b == b'\n').count() as u64
            + u64::from(bytes.last() != Some(&b'\n')),
    )
}
