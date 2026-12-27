use crate::*;
use nimbeam_core::{Change, Comparison, DiffHit, EntryKind, GitError, Report, Sources, reader};
#[derive(Default)]
pub struct DiffFind {
    pub open: bool,
    pub field: String,
    pub hits: Vec<DiffHit>,
    pub current: usize,
    pub next: usize,
}
impl DiffFind {
    pub fn restart(&mut self) {
        self.hits = Vec::new();
        self.current = 0;
        self.next = 0
    }
}
enum ReviewRequest {
    List(Sources),
    File(Comparison, usize, Change),
    Find(Comparison, String, usize, Vec<Change>),
}
pub enum ReviewResult {
    List(Report),
    File(usize, Change, DiffGrid),
    Found(String, usize, Vec<DiffHit>),
    Failed(String),
}
fn read_changes(folder: String, action: ReviewRequest) -> ReviewResult {
    let Ok(repo) = reader(&folder) else {
        return ReviewResult::Failed("Could not start the review.".into());
    };
    let run = || -> Result<ReviewResult, GitError> {
        Ok(match action {
            ReviewRequest::List(src) => ReviewResult::List(repo.list_changes(&src)?),
            ReviewRequest::File(c, k, file) => {
                let change = repo.load_change(&c, &file)?;
                let mut grid = DiffGrid::default();
                grid.read(&change);
                ReviewResult::File(k, change, grid)
            }
            ReviewRequest::Find(c, query, first, files) => {
                let mut hits = Vec::new();
                let needle = query.to_ascii_lowercase();
                for (i, file) in files.iter().enumerate() {
                    repo.search_change(&c, file, (first + i) as u64, &needle, &mut hits)?
                }
                ReviewResult::Found(query, first + files.len(), hits)
            }
        })
    };
    run().unwrap_or_else(|e| {
        ReviewResult::Failed(if e.is_io() {
            "Could not read changes.".into()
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
        let original = s
            .stage
            .threads
            .iter()
            .filter_map(|t| t.worktree.as_ref())
            .find(|c| c.path == t.folder)
            .map(|c| c.base.clone())
            .unwrap_or_default();
        let prompts = t
            .entries
            .iter()
            .rev()
            .filter(|e| e.kind == EntryKind::Prompt && e.checkpoint != 0)
            .map(|e| e.checkpoint)
            .collect();
        return Some(ReviewRequest::List(Sources {
            thread: t.id,
            last: t.last_checkpoint,
            scope: r.scope,
            ignore: r.ignore,
            original,
            prompts,
        }));
    }
    let report = &r.report;
    if let Some(k) = r.load.take() {
        return Some(ReviewRequest::File(
            report.comparison.clone(),
            k,
            report.changes.get(k)?.summary(),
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
    let r = &mut s.review;
    match result {
        ReviewResult::List(report) => s.show_report(report),
        ReviewResult::File(k, change, mut grid) => {
            if r.selected != Some(k) {
                return;
            }
            let Some(file) = r.report.changes.get_mut(k) else {
                return;
            };
            *file = change;
            grid.columns = r.grid.columns;
            grid.split = r.grid.split;
            r.grid = grid;
            s.layout_review();
            let r = &mut s.review;
            if r.find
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
            let first = r.find.hits.is_empty() && !hits.is_empty();
            r.find.next = next;
            r.find.hits.extend(hits);
            if first {
                r.goto_hit()
            }
        }
        ReviewResult::Failed(message) => {
            if r.loading {
                s.show_report(untracked())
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
                            ReviewResult::Failed("Could not read changes.".into())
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
    let folder = s.stage.threads[i].folder.clone();
    match Worker::start(notify, move || read_changes(folder, action)) {
        Ok(worker) => {
            s.review.scanning = true;
            *scans = Some(worker)
        }
        Err(_) => scanned(
            s,
            ReviewResult::Failed("Could not start the review.".into()),
        ),
    }
}
