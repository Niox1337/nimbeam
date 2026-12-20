//! 有变化的文件的文本增删行数，供提交视图显示。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use super::*;

/// 有变化的已跟踪文件、未跟踪文件各自多于该数目时，该类文件不统计增删行数。
const LINE_COUNT_FILES: usize = 1_000;

/// 统计增删行数时，大于该大小（字节）的文件按二进制处理、不计行数。
const LINE_COUNT_BIG_FILE: u64 = 1 << 20;

/// 工作区与暂存区各文件的文本增删行数，由 [`Git::line_counts`] 统计。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineCounts {
    pub staged: HashMap<PathBuf, (usize, usize)>,
    pub unstaged: HashMap<PathBuf, (usize, usize)>,
    pub combined: HashMap<PathBuf, (usize, usize)>,
}

impl LineCounts {
    pub fn staged_of(&self, entry: &Entry) -> Option<(usize, usize)> {
        if entry.conflicted() || entry.staged.is_none() {
            return None;
        }
        self.staged.get(&entry.path).copied()
    }

    pub fn unstaged_of(&self, entry: &Entry) -> Option<(usize, usize)> {
        if entry.conflicted() || entry.unstaged.is_none() {
            return None;
        }
        self.unstaged.get(&entry.path).copied()
    }

    pub fn whole_of(&self, entry: &Entry) -> Option<(usize, usize)> {
        if entry.conflicted() {
            return None;
        }
        match (entry.staged.is_some(), entry.unstaged.is_some()) {
            (true, true) => self.combined.get(&entry.path).copied(),
            (true, false) => self.staged.get(&entry.path).copied(),
            (false, true) => self.unstaged.get(&entry.path).copied(),
            (false, false) => None,
        }
    }
}

/// 未跟踪文件的行数缓存，按绝对路径索引，供 [`Git::line_counts`] 只重新统计有变化的文件。
#[derive(Debug, Default)]
pub struct UntrackedLines(Mutex<HashMap<PathBuf, (SystemTime, u64, usize)>>);

impl Git {
    /// 统计 `status` 中各文件的文本增删行数，应在后台线程调用。
    pub fn line_counts(
        &self,
        root: &Path,
        status: &Status,
        cache: &UntrackedLines,
        cancel: &Cancel,
    ) -> LineCounts {
        let mut staged_paths = Vec::new();
        let mut unstaged_paths = Vec::new();
        let mut partial = Vec::new();
        let mut tracked: Vec<_> = (status.entries.iter())
            .filter(|e| !e.conflicted() && !e.untracked())
            .take(LINE_COUNT_FILES + 1)
            .collect();
        if tracked.len() > LINE_COUNT_FILES {
            tracked.clear();
        }
        for entry in tracked {
            let paths = std::iter::once(&entry.path).chain(&entry.from);
            if entry.staged.is_some() {
                staged_paths.extend(paths.clone().cloned());
            }
            if entry.unstaged.is_some() {
                unstaged_paths.push(entry.path.clone());
            }
            if entry.staged.is_some() && entry.unstaged.is_some() {
                partial.extend(paths.cloned());
            }
        }
        let mut untracked: Vec<_> = (status.entries.iter())
            .filter(|e| e.untracked() && !e.is_dir)
            .take(LINE_COUNT_FILES + 1)
            .map(|e| e.path.clone())
            .collect();
        if untracked.len() > LINE_COUNT_FILES {
            untracked.clear();
        }
        let head = status.oid.is_some();
        let (staged, mut unstaged, mut combined, added) = std::thread::scope(|scope| {
            let staged = (!staged_paths.is_empty()).then(|| {
                let paths = &staged_paths;
                scope.spawn(move || self.numstat(root, &["--cached", "-M"], paths, cancel))
            });
            let unstaged = (!unstaged_paths.is_empty()).then(|| {
                let paths = &unstaged_paths;
                scope.spawn(move || self.numstat(root, &[], paths, cancel))
            });
            let combined = (!partial.is_empty()).then(|| {
                let paths = &partial;
                scope.spawn(move || self.numstat_against_head(root, head, paths, cancel))
            });
            let added = (!untracked.is_empty()).then(|| {
                let paths = &untracked;
                scope.spawn(move || self.untracked_line_counts(root, paths, cache, cancel))
            });
            let take = |h: Option<
                std::thread::ScopedJoinHandle<'_, HashMap<PathBuf, (usize, usize)>>,
            >| { h.and_then(|h| h.join().ok()).unwrap_or_default() };
            (take(staged), take(unstaged), take(combined), take(added))
        });
        unstaged.extend(added);
        for entry in &status.entries {
            if entry.staged == Some(Change::Renamed)
                && entry.unstaged == Some(Change::Deleted)
                && !combined.contains_key(&entry.path)
                && let Some(from) = &entry.from
                && !status.entries.iter().any(|e| &e.path == from)
                && let Some(&counts) = combined.get(from)
            {
                combined.insert(entry.path.clone(), counts);
            }
        }
        LineCounts {
            staged,
            unstaged,
            combined,
        }
    }

    fn untracked_line_counts(
        &self,
        root: &Path,
        paths: &[PathBuf],
        cache: &UntrackedLines,
        cancel: &Cancel,
    ) -> HashMap<PathBuf, (usize, usize)> {
        let counted =
            |m: &std::fs::Metadata| m.is_file() && (1..=LINE_COUNT_BIG_FILE).contains(&m.len());
        let files: Vec<_> = paths
            .iter()
            .filter_map(|path| {
                let m = std::fs::metadata(path).ok().filter(counted)?;
                Some((path.clone(), m.modified().ok().map(|at| (at, m.len()))))
            })
            .collect();
        let mut stats = HashMap::new();
        let mut fresh = HashMap::new();
        let mut stale = Vec::new();
        {
            let known = cache.0.lock().unwrap_or_else(PoisonError::into_inner);
            for (path, stamp) in &files {
                match known
                    .get(path)
                    .filter(|(at, len, _)| Some((*at, *len)) == *stamp)
                {
                    Some(&(at, len, lines)) => {
                        if lines > 0 {
                            stats.insert(path.clone(), (lines, 0));
                        }
                        fresh.insert(path.clone(), (at, len, lines));
                    }
                    None => stale.push((path.clone(), *stamp)),
                }
            }
        }
        let mut complete = true;
        let stale_paths: Vec<PathBuf> = stale.iter().map(|(path, _)| path.clone()).collect();
        let batches = if stale.is_empty() {
            Vec::new()
        } else {
            path_batches(root, &stale_paths)
        };
        for batch in batches {
            if cancel.is_cancelled() {
                complete = false;
                break;
            }
            let mut command = self.command(root);
            command.args([
                "grep",
                "--untracked",
                "--no-recurse-submodules",
                "--no-textconv",
            ]);
            command.args(["--no-color", "-I", "-H", "-c", "-z", "-G", "-e", "^", "--"]);
            command.args(batch);
            match self.run(&mut command, STATUS_TIMEOUT, cancel) {
                Ok(stdout) => stats.extend(parse_grep_counts(&stdout, root)),
                Err(_) => complete = false,
            }
        }
        for (path, stamp) in stale {
            let lines = stats.get(&path).map(|&(added, _)| added);
            if let (Some((at, len)), Some(lines)) = (stamp, lines.or(complete.then_some(0))) {
                fresh.insert(path, (at, len, lines));
            }
        }
        let mut known = cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|path, _| !path.starts_with(root));
        known.extend(fresh);
        stats
    }

    fn numstat(
        &self,
        root: &Path,
        extra: &[&str],
        paths: &[PathBuf],
        cancel: &Cancel,
    ) -> HashMap<PathBuf, (usize, usize)> {
        let mut stats = HashMap::new();
        let threshold = format!("core.bigFileThreshold={LINE_COUNT_BIG_FILE}");
        for batch in path_batches(root, paths) {
            if cancel.is_cancelled() {
                break;
            }
            let mut command = self.command(root);
            command.args([
                "-c",
                &threshold,
                "diff",
                "--numstat",
                "-z",
                "--no-textconv",
                "--no-ext-diff",
                "--ignore-submodules=dirty",
            ]);
            command.args(extra).arg("--").args(batch);
            if let Ok(stdout) = self.run(&mut command, STATUS_TIMEOUT, cancel) {
                stats.extend(parse_numstat(&stdout, root));
            }
        }
        stats
    }

    fn numstat_against_head(
        &self,
        root: &Path,
        has_head: bool,
        paths: &[PathBuf],
        cancel: &Cancel,
    ) -> HashMap<PathBuf, (usize, usize)> {
        if has_head {
            return self.numstat(root, &["-M", "HEAD"], paths, cancel);
        }
        let Ok(empty) = self.empty_tree(root, cancel) else {
            return HashMap::new();
        };
        self.numstat(root, &["-M", empty.as_str()], paths, cancel)
    }
}
