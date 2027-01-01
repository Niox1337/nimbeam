use super::*;
use std::sync::{Arc, mpsc};
pub(super) struct SearchWorker {
    _alive: Arc<()>,
    results: mpsc::Receiver<Vec<Hit>>,
}
/// Start a batch or collect it on the wake sent by its worker.
pub fn scan_files(
    s: &mut State,
    dir: &str,
    wake: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let q = &mut s.timeline.search;
    if !q.open || !q.pending {
        return Ok(());
    }
    if let Some(worker) = &q.worker {
        let batch = match worker.results.try_recv() {
            Ok(batch) => batch,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => {
                q.pending = false;
                q.worker = None;
                if q.waiting {
                    q.publish()
                }
                return Err(io::Error::other("Search stopped"));
            }
        };
        q.worker = None;
        if q.waiting && !batch.is_empty() {
            q.publish()
        }
        q.hits.extend(batch);
        if !q.waiting && q.hits.len() >= 50 {
            q.remaining.clear()
        }
    }
    let mut histories = vec![];
    if !q.remaining.is_empty() {
        let positions: HashMap<_, _> = s.stage.threads.iter().map(|t| (t.id, t)).collect();
        while let Some(&id) = q.remaining.front() {
            let Some(&t) = positions.get(&id) else {
                q.remaining.pop_front();
                continue;
            };
            if t.away.is_none() && !histories.is_empty() {
                break;
            }
            q.remaining.pop_front();
            let folder = project_name(&s.settings, t.home()).into_owned();
            histories.push((t.clone(), folder));
            if t.away.is_none() || histories.len() == 256 {
                break;
            }
        }
    }
    if histories.is_empty() {
        if q.waiting {
            q.publish()
        }
        q.pending = false;
        hit_status(s);
        return Ok(());
    }
    let dir = dir.to_owned();
    let query = q.query.clone();
    let prompts = q.prompts.is_some();
    let room = if q.waiting {
        50
    } else {
        50usize.saturating_sub(q.hits.len())
    };
    let (tx, results) = mpsc::channel();
    let alive = Arc::new(());
    let weak = Arc::downgrade(&alive);
    let spawned = std::thread::Builder::new().spawn(move || {
        let cancelled = || weak.strong_count() == 0;
        let mut hits = vec![];
        for (mut t, folder) in histories {
            if cancelled() {
                return;
            }
            if t.read_entries(&dir).is_err() {
                continue;
            }
            if prompts {
                hits = scan_prompts(&t, &query, cancelled);
                break;
            }
            hits.extend(scan_entries(&t, &folder, &query, cancelled).take(room - hits.len()));
            if hits.len() == room {
                break;
            }
        }
        if !cancelled() && tx.send(hits).is_ok() {
            wake()
        }
    });
    if let Err(e) = spawned {
        q.pending = false;
        if q.waiting {
            q.publish()
        }
        return Err(e);
    }
    q.worker = Some(SearchWorker {
        _alive: alive,
        results,
    });
    hit_status(s);
    Ok(())
}
fn file_hits(t: &Thread, folder: &str, query: &str) -> Vec<Hit> {
    let mut files = Vec::<Hit>::new();
    for (entry, e) in t.entries.iter().enumerate().rev() {
        for output in &e.outputs {
            let name = folder_name(&output.path);
            let Some(mut found) = title_match(name, query) else {
                continue;
            };
            if files.iter().any(|h| h.excerpt == output.path) {
                continue;
            }
            let offset = output.path.len() - name.len();
            found.start += offset;
            found.end += offset;
            top(
                &mut files,
                Hit {
                    entry,
                    excerpt: output.path.clone(),
                    file: true,
                    ..thread_hit(t, folder, found)
                },
                5,
            );
        }
    }
    files
}
pub fn scan_entries(
    t: &Thread,
    folder: &str,
    query: &str,
    cancelled: impl Fn() -> bool,
) -> impl Iterator<Item = Hit> {
    let mut files = file_hits(t, folder, query);
    let rest = files.split_off(files.partition_point(|h| h.found.rank == 0));
    let message = std::iter::once_with(move || {
        if title_match(&t.title, query).is_some() {
            return None;
        }
        message_hit(t, folder, query, cancelled)
    });
    files.into_iter().chain(message.flatten()).chain(rest)
}
fn message_hit(t: &Thread, folder: &str, query: &str, cancelled: impl Fn() -> bool) -> Option<Hit> {
    for (entry, e) in t.entries.iter().enumerate() {
        if cancelled() {
            return None;
        }
        if !matches!(e.kind, EntryKind::Prompt | EntryKind::Reply) {
            continue;
        }
        let mut offset = 0usize;
        loop {
            if cancelled() {
                return None;
            }
            let text = e.reply();
            let start = text.floor_char_boundary(offset.saturating_sub(48));
            let next = text.floor_char_boundary(offset + 32768);
            let end =
                text.floor_char_boundary((next + 48).saturating_add(query.len().saturating_mul(4)));
            let chunk = text.get(start..end)?;
            let result = if e.kind == EntryKind::Reply
                && (chunk.contains("**") || chunk.contains('`') || chunk.contains("]("))
            {
                let body = plain_reply(chunk);
                match_at(&body, query).and_then(|at| excerpt(&body, at, query))
            } else {
                match_at(chunk, query).and_then(|at| excerpt(text, start + at, query))
            };
            if let Some((excerpt, found)) = result {
                return Some(Hit {
                    entry,
                    excerpt,
                    ..thread_hit(t, folder, found)
                });
            }
            if end == text.len() {
                break;
            }
            offset = next
        }
    }
    None
}
