use super::*;
use nimbeam_link::Hit;

pub(super) struct Search {
    id: String,
    text: Arc<String>,
    remaining: VecDeque<u64>,
    hits: Vec<Hit>,
    worker: Option<Worker<Vec<Hit>>>,
}

impl Search {
    pub fn new(s: &State, id: String, text: &str) -> Self {
        Self {
            id,
            text: Arc::new(crate::folded_text(text.trim())),
            remaining: s.stage.threads.iter().map(|t| t.id).collect(),
            hits: vec![],
            worker: None,
        }
    }

    pub fn poll(&mut self, s: &State, dir: &str, notify: &Notify) -> Option<Update> {
        let answer = |found| Update::Found {
            id: self.id.clone(),
            found,
        };
        let failed = || answer(Found::Nothing(t!("Search stopped.").into()));
        if let Some(worker) = &self.worker {
            let Ok(hits) = finished(worker)? else {
                return Some(failed());
            };
            self.hits.extend(hits);
            self.worker = None;
        }
        let room = 40 - self.hits.len();
        let mut batch = vec![];
        if room > 0 {
            let threads: HashMap<_, _> = s.stage.threads.iter().map(|t| (t.id, t)).collect();
            while let Some(id) = self.remaining.pop_front() {
                let Some(&t) = threads.get(&id) else { continue };
                let project = project_name(&s.settings, t.home()).into_owned();
                batch.push((t.clone(), project));
                if t.away.is_none() || batch.len() == 128 {
                    break;
                }
            }
        }
        if batch.is_empty() {
            return Some(answer(Found::Threads(take(&mut self.hits))));
        }
        let query = self.text.clone();
        let dir = dir.to_owned();
        let scan = move || {
            let cancelled = || Arc::strong_count(&query) == 1;
            let mut hits = vec![];
            for (mut t, project) in batch {
                if cancelled() {
                    break;
                }
                let excerpt = if [&t.title, &project, t.home()]
                    .iter()
                    .any(|text| crate::match_at(text, &query).is_some())
                {
                    String::new()
                } else {
                    if t.read_entries(&dir).is_err() {
                        continue;
                    }
                    let Some(hit) = crate::scan_entries(&t, &project, &query, cancelled).next()
                    else {
                        continue;
                    };
                    hit.excerpt
                };
                hits.push(Hit {
                    thread: t.id,
                    title: t.title,
                    project,
                    logo: logo(t.conductor),
                    excerpt,
                });
                if hits.len() == room {
                    break;
                }
            }
            hits
        };
        self.worker = Worker::start(notify, scan).ok();
        self.worker.is_none().then(failed)
    }
}
