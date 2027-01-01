use crate::*;
use nimbeam_core::{
    Change, Comparison, DiffHit, EntryKind, GitError, Report, Sources, below, list_changes,
    list_parts, load_change, load_marks, load_review, search_changes,
};
use nimbeam_locale::t;
use std::collections::HashSet;
#[derive(Default)]
pub struct DiffFind {
    pub open: bool,
    pub field: String,
    /// Hits in the open file use grid lines. Folded files use patch lines.
    pub hits: Vec<DiffHit>,
    patch: Option<Vec<DiffHit>>,
    pub current: usize,
    pub next: usize,
    pub keep_place: bool,
}
impl DiffFind {
    pub fn restart(&mut self) {
        self.hits = Vec::new();
        self.patch = None;
        self.current = 0;
        self.keep_place = false;
        self.next = 0
    }
    pub fn set_grid(&mut self, file: usize, old: Option<&DiffGrid>, grid: Option<&DiffGrid>) {
        if self.field.is_empty() || file >= self.next {
            return;
        }
        let file = file as u64;
        let start = self.hits.partition_point(|h| h.file < file);
        let end = self.hits.partition_point(|h| h.file <= file);

        let hits = if let Some(grid) = grid {
            if self.patch.is_none()
                && grid.context.shown.is_empty()
                && !grid.hidden.iter().skip(1).any(|n| *n == Some(0))
            {
                return;
            }
            let patch = self
                .patch
                .get_or_insert_with(|| self.hits[start..end].to_vec());
            grid.search(file, &self.field, patch)
        } else if let Some(patch) = self.patch.take() {
            patch
        } else {
            return;
        };
        if let Some(old) = old
            && let Some(hit) = self.hits.get(self.current)
        {
            if hit.file > file {
                self.current = self.current - (end - start) + hits.len();
            } else if hit.file == file {
                let line = hit.line as usize;
                self.current = start
                    + if let Some(grid) = grid {
                        let at = old
                            .lines
                            .get(line)
                            .and_then(|l| {
                                grid.lines.iter().position(|g| {
                                    (g.run, g.kind, g.index) == (l.run, l.kind, l.index)
                                })
                            })
                            .unwrap_or_else(|| grid.patch_line(line));
                        hits.partition_point(|h| (h.line as usize, h.at) < (at, hit.at))
                    } else {
                        hits.partition_point(|h| {
                            (old.patch_line(h.line as usize), h.at) < (line, hit.at)
                        })
                    };
            }
        }
        self.hits.splice(start..end, hits);
        self.current = self.current.min(self.hits.len().saturating_sub(1));
    }
}
impl DiffGrid {
    fn search(&self, file: u64, query: &str, patch: &[DiffHit]) -> Vec<DiffHit> {
        let mut hits = Vec::new();
        for mut hit in patch.iter().copied() {
            hit.line = self.patch_line(hit.line as usize) as u64;
            if !self
                .lines
                .get(hit.line as usize)
                .is_some_and(|l| self.joined(l))
            {
                hits.push(hit);
            }
        }
        let needle = query.to_ascii_lowercase();
        for line in self.inserted() {
            let text = self.lines[line].raw[1..].to_ascii_lowercase();
            for (at, _) in text.match_indices(&needle) {
                hits.push(DiffHit {
                    file,
                    line: line as u64,
                    at: (at + 1) as u64,
                });
            }
        }
        hits.sort_unstable_by_key(|h| (h.line, h.at));
        hits
    }
}
enum ReviewRequest {
    /// With the marks of what the user has reviewed, the repository that was shown and the original
    /// branch of each repository, if the folder is a copy of several.
    List(Sources, HashSet<String>, String, Vec<(String, String)>),
    File(Comparison, usize, Change, DiffContext),
    Mark(Comparison, usize, Change),
    Find(Comparison, String, usize, Vec<Change>),
}
pub enum ReviewResult {
    /// With the files that were reviewed.
    List(Listed, HashSet<String>),
    File(usize, Change, DiffGrid),
    Refresh(usize, String),
    Mark(usize, Change),
    Found(String, usize, Vec<DiffHit>),
    Failed(String),
}
/// The changes in a folder, or in one of the repositories below it.
pub struct Listed {
    pub report: Report,
    /// The repository below the folder, or nothing if the folder is in one.
    pub repo: String,
    /// All repositories below the folder with the number of files changed in each.
    pub repos: Vec<(String, usize)>,
}
/// Lists the changes in a folder. If it is in no repository, takes the one below it that was shown
/// before, or the first with changes.
pub fn list_folder(
    folder: &str,
    shown: &str,
    sources: impl Fn(&str) -> Sources + Sync,
) -> Result<Listed, GitError> {
    if shown.is_empty() {
        let report = list_changes(folder, &sources(folder));
        if report.as_ref().is_ok_and(|report| report.tracked) {
            return Ok(Listed {
                report: report?,
                repo: String::new(),
                repos: vec![],
            });
        }
    }
    let mut parts = list_parts(folder, |name| sources(&below(folder, name)))?;
    let count = |report: &Result<Report, GitError>| {
        report
            .as_ref()
            .map_or(0, |r| r.changes.len() + r.staged_only)
    };
    let repos: Vec<_> = parts
        .iter()
        .map(|(name, r)| (name.clone(), count(r)))
        .collect();
    let before = repos.iter().position(|(name, _)| name == shown);
    let k = before.or_else(|| repos.iter().position(|(_, n)| *n > 0));
    if parts.is_empty() {
        return Ok(Listed {
            report: list_changes(folder, &sources(folder))?,
            repo: String::new(),
            repos,
        });
    }
    let (repo, report) = parts.swap_remove(k.unwrap_or(0));
    Ok(Listed {
        report: report?,
        repo,
        repos,
    })
}
fn read_changes(folder: String, action: ReviewRequest) -> ReviewResult {
    let run = || -> Result<ReviewResult, GitError> {
        Ok(match action {
            ReviewRequest::List(src, marks, shown, bases) => {
                let mut listed = list_folder(&folder, &shown, |at| {
                    let base = bases.iter().find(|(path, _)| path == at);
                    let mut src = src.clone();
                    if let Some((_, base)) = base {
                        src.original.clone_from(base)
                    }
                    src
                })?;
                let folder = below(&folder, &listed.repo);
                let report = &mut listed.report;
                let mut seen = HashSet::new();
                if !marks.is_empty() && !report.changes.is_empty() {
                    let files = load_marks(&folder, &report.comparison, &report.changes)?;
                    for file in files {
                        if !file.mark().is_empty()
                            && marks.contains(&own_mark(&listed.repo, file.mark()))
                            && let Some(k) = report.changes.iter().position(|c| c.path == file.path)
                        {
                            seen.insert(file.path.clone());
                            // A commit takes the file only as it was reviewed.
                            report.changes[k] = file
                        }
                    }
                }
                ReviewResult::List(listed, seen)
            }
            ReviewRequest::Mark(c, k, file) => {
                ReviewResult::Mark(k, load_change(&folder, &c, &file)?)
            }
            ReviewRequest::File(c, k, file, mut context) => {
                let expand = if context.text.is_none() && !context.shown.is_empty() {
                    &context.mark
                } else {
                    ""
                };
                let read = load_review(&folder, &c, &file, expand).and_then(|read| {
                    if !context.shown.is_empty()
                        && read.change.has_context()
                        && context.mark != read.change.mark()
                    {
                        load_review(&folder, &c, &file, read.change.mark())
                    } else {
                        Ok(read)
                    }
                });
                let read = match read {
                    Err(e) if !context.shown.is_empty() => {
                        return Ok(ReviewResult::Refresh(k, e.to_string()));
                    }
                    read => read?,
                };
                let change = read.change;
                if context.mark != change.mark() || context.text.is_none() {
                    context.mark = change.mark().into();
                    context.total = read.lines;
                    context.old_total = read.old_lines;
                    context.text = read.text.map(Into::into);
                    if context.text.is_none() {
                        context.shown.clear();
                    }
                }
                let mut grid = DiffGrid::default();
                grid.context = context;
                grid.read(&change);
                ReviewResult::File(k, change, grid)
            }
            ReviewRequest::Find(c, query, first, files) => {
                let needle = query.to_ascii_lowercase();
                let hits = search_changes(&folder, &c, &needle, first as u64, &files)?;
                ReviewResult::Found(query, first + files.len(), hits)
            }
        })
    };
    run().unwrap_or_else(|e| {
        ReviewResult::Failed(if e.is_io() {
            t!("Could not read changes.").into()
        } else {
            e.to_string()
        })
    })
}
fn scan_request(s: &mut State, i: usize) -> Option<ReviewRequest> {
    let r = &mut s.review;
    if std::mem::take(&mut r.wanted) {
        r.loading = true;
        let t = &s.stage.threads[i];
        let mut copies = s.stage.threads.iter().filter_map(|t| t.worktree.as_ref());
        let copy = copies.find(|c| c.folder() == t.folder);
        let original = copy.map(|c| c.base.clone()).unwrap_or_default();
        let parts = copy.iter().flat_map(|c| &c.repos);
        let bases = parts.map(|c| (c.path.clone(), c.base.clone())).collect();
        let prompts = t
            .entries
            .iter()
            .rev()
            .filter(|e| e.kind == EntryKind::Prompt && e.checkpoint != 0)
            .map(|e| e.checkpoint)
            .collect();
        let sources = Sources {
            thread: t.id,
            last: t.last_checkpoint,
            scope: r.scope,
            ignore: r.ignore,
            original,
            prompts,
            space: String::new(),
        };
        let marks = t.accepted.iter().cloned().collect();
        return Some(ReviewRequest::List(sources, marks, r.repo.clone(), bases));
    }
    let report = &r.report;
    let marked = |path: String| report.changes.iter().position(|c| c.path == path);
    if !r.marking.is_empty()
        && let Some(k) = marked(r.marking.remove(0))
    {
        let file = &report.changes[k];
        let comparison = report.comparison.clone();
        return Some(ReviewRequest::Mark(comparison, k, file.summary()));
    }
    if let Some(k) = r.load.take() {
        return Some(ReviewRequest::File(
            report.comparison.clone(),
            k,
            report.changes.get(k)?.summary(),
            r.grid.context.clone(),
        ));
    }
    let first = r.find.next;
    if r.find.field.is_empty() || first >= report.changes.len() {
        return None;
    }
    let files = report.changes[first..]
        .iter()
        .take(24)
        .map(Change::summary)
        .collect();
    Some(ReviewRequest::Find(
        report.comparison.clone(),
        r.find.field.clone(),
        first,
        files,
    ))
}
pub fn scanned(s: &mut State, result: ReviewResult) {
    let Some(i) = s.at() else { return };
    let r = &mut s.review;
    match result {
        ReviewResult::List(listed, seen) => {
            r.seen = seen;
            if r.repo != listed.repo {
                keep_comment(s);
                s.review.change_repo(listed.repo);
                s.review.marking.clear()
            }
            s.review.repos = listed.repos;
            s.show_report(listed.report)
        }
        ReviewResult::Mark(k, change) => s.file_marked(k, &change),
        ReviewResult::Refresh(k, message) => {
            if r.selected == Some(k) {
                r.grid.context = DiffContext::default();
                r.wanted = true;
                s.notice = message;
            }
        }
        ReviewResult::File(k, change, mut grid) => {
            if r.selected != Some(k) || r.load.is_some() {
                return;
            }
            let Some(file) = r.report.changes.get_mut(k) else {
                return;
            };
            let mark = own_mark(&r.repo, change.mark());
            if !change.mark().is_empty() && !s.stage.threads[i].accepted.contains(&mark) {
                r.seen.remove(&change.path);
            }
            if file.loaded() && file.mark() != change.mark() {
                r.find.restart();
            }
            *file = change;
            s.composer.drafts.dirty |= r.close_saved_edits(s.stage.threads[i].id, k);
            grid.columns = r.grid.columns;
            grid.split = r.grid.split;
            let expanding = !r.grid.rows.is_empty();
            let first = r.find.hits.is_empty();
            r.find.set_grid(k, Some(&r.grid), Some(&grid));
            r.grid = grid;
            s.layout_review();
            let r = &mut s.review;
            r.reveal = r.back.take().or(r.reveal);
            if let Some(h) = r
                .saved
                .take()
                .and_then(|h| r.report.changes[k].hunks.get(h))
            {
                s.focus = Some(Focus::Change(h.id.clone()))
            }
            if (!expanding || first)
                && r.find
                    .hits
                    .get(r.find.current)
                    .is_some_and(|hit| hit.file == k as u64)
            {
                r.goto_hit()
            }
        }
        ReviewResult::Found(query, next, hits) => {
            if r.find.field != query {
                return;
            }
            let first = r.find.hits.is_empty();
            let start = r.find.next;
            r.find.next = next;
            r.find.hits.extend(hits);
            if let Some(k) = r.selected
                && (start..next).contains(&k)
            {
                r.find.set_grid(k, None, Some(&r.grid));
            }
            if first && !r.find.keep_place {
                r.goto_hit()
            }
        }
        ReviewResult::Failed(message) => {
            if r.loading {
                let scope = r.scope;
                s.show_report(Report {
                    scope,
                    ..untracked()
                });
                s.review.failed = true
            }
            s.review.find.next = s.review.report.changes.len();
            s.notice = message
        }
    }
}
pub fn look(s: &mut State, scans: &mut Option<Worker<ReviewResult>>, notify: &Notify) {
    if let Some(worker) = scans {
        match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            result => {
                if s.review.open && !s.review.wanted {
                    scanned(
                        s,
                        result.unwrap_or_else(|_| {
                            ReviewResult::Failed(t!("Could not read changes.").into())
                        }),
                    )
                }
            }
        }
        *scans = None
    }
    s.review.scanning = false;
    if !s.review.open {
        return;
    }
    let Some(i) = s.at() else { return };
    let Some(action) = scan_request(s, i) else {
        return;
    };
    let folder = match action {
        ReviewRequest::List(..) => s.stage.threads[i].folder.clone(),
        _ => s.review_folder(i),
    };
    match Worker::start(notify, move || read_changes(folder, action)) {
        Ok(worker) => {
            s.review.scanning = true;
            *scans = Some(worker)
        }
        Err(_) => scanned(
            s,
            ReviewResult::Failed(t!("Could not start the review.").into()),
        ),
    }
}
