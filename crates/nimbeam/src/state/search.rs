use super::*;
use std::hash::{Hash, Hasher};
#[derive(Default, Clone, Copy)]
pub struct Match {
    pub start: usize,
    pub end: usize,
    pub rank: u64,
}
#[derive(Default)]
pub struct Hit {
    pub id: u64,
    pub title: String,
    /// The English name of an action.
    pub name: String,
    pub folder: String,
    pub found: Match,
    pub mark: &'static str,
    pub prompt: Option<u64>,
    pub target: Option<u64>,
    pub agent: Option<Agent>,
    pub news: Option<News>,
    pub excerpt: String,
    pub entry: usize,
    /// The excerpt is the path of a file listed below the entry.
    pub file: bool,
}
pub fn visit(h: &Hit) -> Msg {
    let range = h.found.start..h.found.end;
    if let Some(id) = h.prompt {
        let text = if h.found.end > 0 {
            h.title.get(range).unwrap_or_default()
        } else {
            h.title.trim()
        };
        return Msg::Search(SearchMsg::Find(id, h.id as usize, text.into()));
    }
    if h.file {
        return Msg::Search(SearchMsg::Find(h.id, h.entry, String::new()));
    }
    if !h.excerpt.is_empty() {
        return Msg::Search(SearchMsg::Find(
            h.id,
            h.entry,
            h.excerpt.get(range).unwrap_or_default().into(),
        ));
    }
    if h.mark.is_empty() {
        return Msg::Open(h.id);
    }
    Msg::Commands(if let Some(id) = h.target {
        CommandMsg::Thread(id, h.name.clone())
    } else {
        CommandMsg::Run(h.name.clone())
    })
}
pub enum SearchMsg {
    Query(String),
    Toggle(Filter),
    Select(usize, bool),
    Visit,
    Find(u64, usize, String),
}
#[derive(Default)]
pub struct Search {
    pub open: bool,
    pub prompts: Option<u64>,
    pub filters: Vec<Filter>,
    pub shown: Vec<Filter>,
    pub filtered: Vec<u64>,
    pub field: String,
    pub hits: Vec<Hit>,
    pub selected: usize,
    pub reveal: bool,
    pub now_ms: u64,
    pub query: String,
    pub pending: bool,
    pub waiting: bool,
    pub next: Vec<Hit>,
    pub actions: Vec<Hit>,
    pub locate: Option<usize>,
    pub(super) worker: Option<SearchWorker>,
    pub(super) remaining: VecDeque<u64>,
}
pub fn update_search(s: &mut State, msg: SearchMsg) {
    let q = &mut s.timeline.search;
    if !q.open {
        return;
    }
    match msg {
        SearchMsg::Query(change) => {
            q.field = change;
            begin_search(s)
        }
        SearchMsg::Toggle(f) => {
            if q.prompts.is_some() {
                return;
            }
            q.toggle_filter(f);
            begin_search(s);
            s.focus(Focus::Menu("query"))
        }
        SearchMsg::Select(at, reveal) => {
            if at >= q.hits.len() {
                return;
            }
            q.selected = at;
            q.reveal = reveal
        }
        SearchMsg::Visit => {
            if !q.waiting
                && let Some(h) = q.hits.get(q.selected)
            {
                let msg = visit(h);
                s.send(msg)
            }
        }
        SearchMsg::Find(id, entry, mut text) => {
            let Some(i) = s.stage.find(id) else { return };
            let Some(e) = s.stage.threads[i].entries.get(entry) else {
                return;
            };
            if q.prompts.is_some() {
                if s.current != Some(id) || e.kind != EntryKind::Prompt {
                    return;
                }
                if q.query.is_empty() {
                    text = headline(&e.text[..e.text.floor_char_boundary(256)], 96)
                }
            }
            s.update(Msg::Open(id));
            s.timeline.restore = None;
            s.to_end = false;
            s.reading.search = Find {
                reveal: true,
                field: text,
                ..Default::default()
            };
            s.timeline.search.locate = Some(entry);
            if !s.reading.search.field.is_empty() {
                s.update(Msg::Read(Read::Find))
            }
        }
    }
}
pub(super) fn top(items: &mut Vec<Hit>, hit: Hit, limit: usize) {
    let at = items.partition_point(|h| h.found.rank <= hit.found.rank);
    if at < limit {
        items.insert(at, hit);
        items.truncate(limit)
    }
}
pub fn begin_search(s: &mut State) {
    let old = &mut s.timeline.search;
    old.worker = None;
    let field = take(&mut old.field);
    let mut q = Search {
        open: true,
        query: folded_text(field.trim()),
        field,
        now_ms: s.now_ms,
        waiting: true,
        prompts: old.prompts,
        ..Default::default()
    };
    if let Some(id) = q.prompts {
        if s.stage.find(id).is_some() {
            q.remaining.push_back(id);
            q.pending = true
        }
        s.timeline.search = q;
        return;
    }
    q.parse_filters();
    (q.shown, q.filtered) = search_filters(s, &q.filters);
    if q.filters.is_empty() {
        q.hits = take(&mut s.timeline.search.hits);
        let context = if s.review.open {
            "Changes"
        } else if s.current.is_some() {
            "Find in thread"
        } else {
            "Model and effort"
        };
        for item in actions(s) {
            if q.query.is_empty() {
                if s.in_settings && q.actions.len() == 3 {
                    break;
                }
                if !s.in_settings
                    && !matches!(
                        item.msg,
                        Msg::New | Msg::Timeline(TimelineMsg::Question | TimelineMsg::Prompts)
                    )
                    && item.name != "Settings"
                    && item.name != context
                {
                    continue;
                }
            }
            let Some(found) = title_match(&item.title, &q.query).or_else(|| {
                let Msg::Preference(Preference::Show(section)) = item.msg else {
                    return None;
                };
                if item.name == "Settings" {
                    return None;
                }
                let matches = |name: &str| match_at(name, &q.query).is_some();
                (matches(&item.name)
                    || section
                        .controls()
                        .iter()
                        .any(|name| matches(name) || matches(tr(name))))
                .then_some(Match::default())
            }) else {
                continue;
            };
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            item.name.hash(&mut hasher);
            top(
                &mut q.actions,
                Hit {
                    id: hasher.finish(),
                    folder: shortcut(s, &item.name),
                    title: item.title,
                    name: item.name,
                    mark: item.mark,
                    found,
                    target: s.current,
                    ..Default::default()
                },
                50,
            )
        }
    }
    let threads = &s.stage.threads;
    let limit = if q.query.is_empty() && q.filters.is_empty() {
        6
    } else {
        threads.len()
    };
    let accepted: HashSet<_> = q.filtered.iter().copied().collect();
    let included = |t: &&Thread| q.filters.is_empty() || accepted.contains(&t.id);
    for t in threads.iter().take(limit).filter(included) {
        if let Some(found) = title_match(&t.title, &q.query) {
            top(
                &mut q.next,
                thread_hit(t, &project_name(&s.settings, t.home()), found),
                50,
            );
            if q.next.len() == 50 && q.next[49].found.rank == 0 {
                break;
            }
        } else if let Some(label) = place_match(&s.settings, t, &q.query) {
            let h = thread_hit(
                t,
                &label,
                Match {
                    rank: 3,
                    ..Default::default()
                },
            );
            top(&mut q.next, h, 50)
        }
    }
    if !q.query.is_empty() && q.next.len() + q.actions.len() < 50 {
        q.remaining = threads.iter().filter(included).map(|t| t.id).collect()
    }
    q.order();
    q.pending = !q.remaining.is_empty();
    if !q.pending && q.waiting {
        q.publish()
    }
    s.timeline.search = q;
    hit_status(s);
}
pub fn search_status(s: &mut State) -> bool {
    let q = &s.timeline.search;
    if !q.open || q.prompts.is_some() {
        return false;
    }
    let (shown, filtered) = search_filters(s, &q.filters);
    if filtered != q.filtered {
        let previous = q.hits.get(q.selected).map(|h| h.id);
        begin_search(s);
        let q = &mut s.timeline.search;
        if let Some(i) = q.hits.iter().rposition(|h| Some(h.id) == previous) {
            q.selected = i
        }
        return true;
    }
    let changed = shown != q.shown;
    if changed {
        s.timeline.search.shown = shown
    }
    hit_status(s) || changed
}
pub fn hit_status(s: &mut State) -> bool {
    let mut changed = s.timeline.search.now_ms / 60000 != s.now_ms / 60000;
    if changed {
        s.timeline.search.now_ms = s.now_ms
    }
    for i in 0..s.timeline.search.hits.len() {
        let h = &s.timeline.search.hits[i];
        if !h.mark.is_empty() {
            continue;
        }
        let mut news = news_for(s, h.id);
        if let Some(k) = s.stage.find(h.id) {
            if thread_filter(s, k) == Some(Filter::Failed) {
                news = Some(News::Failed)
            } else if news == Some(News::Failed) {
                news = None
            }
        }
        if h.news != news {
            s.timeline.search.hits[i].news = news;
            changed = true
        }
    }
    changed
}
pub fn thread_hit(t: &Thread, folder: &str, found: Match) -> Hit {
    Hit {
        id: t.id,
        title: t.title.clone(),
        folder: folder.into(),
        agent: Some(t.conductor),
        found,
        ..Default::default()
    }
}
impl Search {
    fn order(&mut self) {
        if self
            .actions
            .first()
            .zip(self.next.first())
            .is_some_and(|(a, b)| a.found.rank < b.found.rank)
        {
            std::mem::swap(&mut self.next, &mut self.actions)
        }
        self.next.append(&mut self.actions);
        if !self.next.is_empty() {
            self.publish()
        }
    }
    pub fn publish(&mut self) {
        self.waiting = false;
        self.hits = take(&mut self.next);
        self.selected = 0;
        self.reveal = true
    }
}
pub fn folder_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
}
fn place_match(settings: &Settings, t: &Thread, query: &str) -> Option<String> {
    for name in [
        project_name(settings, t.home()),
        folder_name(t.home()).into(),
    ] {
        if match_at(&name, query).is_some() {
            return Some(name.into());
        }
    }
    let branch = &t.worktree.as_ref()?.branch;
    match_at(branch, query).map(|_| branch.clone())
}
pub(super) fn title_match(text: &str, query: &str) -> Option<Match> {
    if query.is_empty() {
        return Some(Match::default());
    }
    let folded = folded_text(text);
    let first = folded.find(query)?;
    let mut at = first;
    let mut rank = u64::from(at > 0);
    while folded
        .get(..at)?
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
    {
        let Some(next) = position(&folded, query, at + 1) else {
            rank = 2;
            at = first;
            break;
        };
        at = next
    }
    let start = original_offset(text, &folded, at)?;
    Some(Match {
        start,
        end: match_end(text, start, query),
        rank,
    })
}
