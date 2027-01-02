use super::*;
pub fn news_for(s: &State, id: u64) -> Option<News> {
    if s.stage.question(id).is_some() || s.asks_in_words(id) {
        return Some(News::Asks);
    }
    s.unread
        .get(&id)
        .map(|&n| if n == News::Asks { News::Unread } else { n })
}
impl State {
    /// Whether the last reply of an active thread asks the user something.
    pub fn asks_in_words(&self, id: u64) -> bool {
        let t = self.stage.find(id).map(|i| &self.stage.threads[i]);
        t.is_some_and(|t| t.inbox.asks && t.inbox.place == Place::Active)
    }

    /// The threads that wait for an answer, the ones with a request of an agent first.
    pub fn waiting_threads(&self) -> Vec<u64> {
        let mut ids = Vec::new();
        let questions = self.stage.questions.iter().map(|q| q.seat.thread);
        let threads = self.stage.threads.iter();
        let words = threads.filter(|t| t.inbox.asks && t.inbox.place == Place::Active);
        for id in questions.chain(words.map(|t| t.id)) {
            if !ids.contains(&id) {
                ids.push(id)
            }
        }
        ids
    }
}
/// The most threads that are listed as waiting for an answer.
const WAITING_ROWS: usize = 5;

/// How many threads the first two groups of the list have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heads {
    /// Other threads that wait for an answer.
    pub waiting: usize,
    pub pins: usize,
}

impl Heads {
    pub fn all(self) -> usize {
        self.waiting + self.pins
    }
}

/// The order before grouping forks, also held while the pointer is over the list.
fn flat_order(s: &State, waiting: &[u64]) -> (Vec<usize>, Heads) {
    let threads = &s.stage.threads;
    let active = threads
        .iter()
        .enumerate()
        .filter(|(_, t)| t.inbox.place == Place::Active);
    if let Some(held) = &s.held {
        let mut rows = vec![];
        let mut positions: HashMap<_, _> = active.map(|(i, t)| (t.id, i)).collect();
        let mut heads = Heads::default();
        for (k, id) in held.ids.iter().enumerate() {
            if let Some(i) = positions.remove(id) {
                rows.push(i);
                if k < held.heads.waiting {
                    heads.waiting += 1
                } else if k < held.heads.all() {
                    heads.pins += 1
                }
            }
        }
        for (i, t) in threads.iter().enumerate().rev() {
            if positions.is_empty() {
                break;
            }
            if positions.remove(&t.id).is_some() {
                rows.push(i)
            }
        }
        return (rows, heads);
    }
    let mut rows = Vec::with_capacity(threads.len());
    let mut groups = HashMap::new();
    let mut heads = Heads::default();
    let others = waiting.iter().filter(|&&id| s.current != Some(id));
    let others = others.filter(|_| s.settings.prefs.modules.waiting);
    let first: HashMap<_, _> = others.take(WAITING_ROWS).zip(0..).collect();
    for (i, t) in active {
        rows.push(i);
        if first.contains_key(&t.id) {
            heads.waiting += 1;
        } else if t.pinned {
            heads.pins += 1;
        }
        if !t.pinned {
            let next = groups.len();
            groups.entry(t.home()).or_insert(next);
        }
    }
    let places: HashMap<_, _> = s
        .settings
        .prefs
        .pins
        .iter()
        .enumerate()
        .map(|(k, &id)| (id, k))
        .collect();
    rows.sort_by_cached_key(|&i| {
        let t = &threads[i];
        if let Some(&k) = first.get(&t.id) {
            return (0, Some(k));
        }
        if t.pinned {
            return (1, places.get(&t.id).copied());
        }
        let rank = if waiting.contains(&t.id) {
            0
        } else if s.unread.contains_key(&t.id) {
            1
        } else {
            2
        };
        (2 + groups[t.home()], Some(rank))
    });
    (rows, heads)
}

#[derive(Clone, Copy, Default)]
pub struct ThreadRow {
    pub i: usize,
    pub parent: Option<usize>,
    pub depth: usize,
    pub children: usize,
    pub folded: bool,
    pub shown: bool,
}

impl ThreadRow {
    pub fn plain(i: usize) -> Self {
        Self {
            i,
            shown: true,
            ..Default::default()
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Links {
    first: Option<usize>,
    next: Option<usize>,
    root: usize,
    visited: bool,
    emitted: bool,
}

fn families(s: &State, rows: &mut [ThreadRow], order: &[usize], out: &mut Vec<ThreadRow>) {
    let threads = &s.stage.threads;
    let ids: HashMap<_, _> = threads.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let mut links = vec![Links::default(); threads.len()];
    // Visit roots first, then any cycles in the order of the list.
    let mut stack: Vec<_> = order.iter().rev().map(|&i| (i, false)).collect();
    for (i, t) in threads.iter().enumerate() {
        if let Some(&p) = t.origin.and_then(|id| ids.get(&id)) {
            links[i].next = links[p].first.replace(i);
        } else {
            stack.push((i, false))
        }
    }

    // The path holds the nearest listed ancestor in each folder.
    let mut path = HashMap::new();
    let mut open = s.current;
    while let Some((i, leaving)) = stack.pop() {
        let t = &threads[i];
        if leaving {
            if open == Some(t.id) {
                rows[i].shown = true;
                open = rows[i].parent.map(|p| threads[p].id);
            }
            if let Some(p) = rows[i].parent {
                path.insert(t.home(), p);
                rows[p].children += 1 + rows[i].children;
            } else {
                path.remove(t.home());
            }
            continue;
        }
        if std::mem::replace(&mut links[i].visited, true) {
            continue;
        }
        links[i].root = i;
        if rows[i].shown && !t.pinned {
            stack.push((i, true));
            if let Some(p) = path.insert(t.home(), i) {
                rows[i].parent = Some(p);
                rows[i].depth = rows[p].depth + 1;
                rows[i].shown = rows[p].shown && !rows[p].folded;
                links[i].root = links[p].root;
            }
        }
        let mut child = links[i].first.take();
        while let Some(c) = child {
            stack.push((c, false));
            child = links[c].next;
        }
    }

    // Relink the listed siblings and place each family at its first member.
    for &i in order.iter().rev() {
        links[i].next = rows[i].parent.and_then(|p| links[p].first.replace(i));
    }
    let mut pending = Vec::new();
    for &i in order {
        let root = links[i].root;
        if std::mem::replace(&mut links[root].emitted, true) {
            continue;
        }
        pending.push(root);
        while let Some(i) = pending.pop() {
            out.push(rows[i]);
            pending.extend(links[i].next);
            pending.extend(links[i].first);
        }
    }
}

pub fn thread_order(s: &State) -> (Vec<ThreadRow>, Heads) {
    let threads = &s.stage.threads;
    let waiting = s.waiting_threads();
    let (order, heads) = flat_order(s, &waiting);
    let folded: HashSet<_> = s.settings.prefs.folded.iter().map(String::as_str).collect();
    let mut rows = vec![ThreadRow::default(); threads.len()];
    let mut out = Vec::with_capacity(order.len());
    let open_family = s
        .current
        .filter(|&id| threads.iter().any(|t| t.origin == Some(id)));
    for &i in &order[..heads.all()] {
        out.push(ThreadRow::plain(i));
    }
    let rest = &order[heads.all()..];
    let mut forks = false;
    for &i in rest {
        let t = &threads[i];
        forks |= t.origin.is_some();
        rows[i] = ThreadRow {
            shown: !folded.contains(t.home())
                || waiting.contains(&t.id)
                || s.unread.contains_key(&t.id)
                || s.held.as_ref().is_some_and(|h| h.news.contains(&t.id))
                || open_family == Some(t.id)
                || (t.origin.is_some() && s.current == Some(t.id)),
            folded: s.settings.prefs.folded_threads.contains(&t.id),
            ..ThreadRow::plain(i)
        };
    }
    if forks {
        families(s, &mut rows, rest, &mut out);
    } else {
        out.extend(rest.iter().map(|&i| rows[i]));
    }
    (out, heads)
}
fn pin_place(s: &State, id: u64) -> Option<usize> {
    s.settings.prefs.pins.iter().position(|&p| p == id)
}
/// Moves a pinned thread before or after another one.
fn arrange_pin(s: &mut State, id: u64, beside: u64, after: bool) {
    if id == beside {
        return;
    }
    let threads = s.stage.threads.iter().filter(|t| t.pinned);
    let mut pins: Vec<_> = threads.map(|t| t.id).collect();
    pins.sort_by_key(|&id| pin_place(s, id));
    let shown = s.held.iter_mut().map(|held| &mut held.ids);
    for list in shown.chain([&mut pins]) {
        let Some(from) = list.iter().position(|&p| p == id) else {
            continue;
        };
        list.remove(from);
        let to = list.iter().position(|&p| p == beside);
        list.insert(to.map_or(from, |k| k + usize::from(after)), id)
    }
    s.settings.prefs.pins = pins;
    s.save_settings = true
}
pub fn hold_timeline(s: &State) -> HeldTimeline {
    let waiting = s.waiting_threads();
    let (rows, heads) = thread_order(s);
    let ids: Vec<_> = rows.into_iter().map(|r| s.stage.threads[r.i].id).collect();
    let news = ids
        .iter()
        .copied()
        .filter(|id| waiting.contains(id) || s.unread.contains_key(id));
    HeldTimeline {
        news: news.collect(),
        ids,
        heads,
    }
}
pub fn timeline(s: &State) -> Vec<usize> {
    let (active, _) = thread_order(s);
    let mut rows: Vec<_> = active.iter().filter(|r| r.shown).map(|r| r.i).collect();
    if s.inbox.snoozed {
        rows.extend(away_rows(s, true))
    }
    if s.inbox.settled {
        rows.extend(away_rows(s, false))
    }
    rows
}
pub fn away_rows(s: &State, snoozed: bool) -> Vec<usize> {
    let mut rows: Vec<_> = s
        .stage
        .threads
        .iter()
        .enumerate()
        .filter_map(|(i, t)| match t.inbox.place {
            Place::Snoozed(at) if snoozed => Some((i, at)),
            Place::Settled(at) if !snoozed => Some((i, at)),
            _ => None,
        })
        .collect();
    if snoozed && s.inbox.snoozed {
        rows.sort_by_key(|&(_, t)| t)
    }
    if !snoozed && s.inbox.settled {
        rows.sort_by_key(|&(_, t)| std::cmp::Reverse(t))
    }
    rows.into_iter().map(|(i, _)| i).collect()
}
#[derive(Default)]
pub struct Timeline {
    pub width: Option<f32>,
    pub reveal: Option<u64>,
    pub hidden: bool,
    pub menu: Option<u64>,
    pub times: bool,
    pub editing: bool,
    pub confirm: bool,
    pub renaming: Option<u64>,
    pub in_tab: bool,
    pub field: String,
    pub search: Search,
    pub question: Option<u64>,
    pub places: HashMap<u64, Passage>,
    pub restore: Option<Passage>,
    pub exporting: Option<u64>,
    pub deleting: Option<u64>,
}
pub enum TimelineMsg {
    Hide,
    Focus(u64),
    Fold(String),
    FoldThread(u64),
    Start(String),
    More(u64),
    Pin,
    /// Moves a pinned thread before another one, or after it.
    Arrange(u64, u64, bool),
    /// The width of the sidebar while its edge is dragged.
    Width(f32),
    KeepWidth,
    Rename,
    Edit(String),
    Save,
    Export,
    Delete,
    Confirm,
    Search,
    Question,
    Prompts,
    Number(usize),
    Next(bool),
}
impl Timeline {
    pub fn close(&mut self) {
        self.reveal = None;
        self.menu = None;
        self.times = false;
        self.confirm = false;
        self.renaming = None;
        self.in_tab = false;
        if self.search.open {
            self.search = Search::default()
        }
    }
}
pub fn update_timeline(s: &mut State, action: TimelineMsg) {
    let t = &mut s.timeline;
    match action {
        TimelineMsg::Question => next_question(s),
        TimelineMsg::Prompts | TimelineMsg::Search => {
            let prompts = matches!(action, TimelineMsg::Prompts);
            if prompts && s.current.is_none() {
                return;
            }
            t.close();
            if prompts {
                t.search.prompts = s.current
            } else {
                s.composer.dismiss()
            }
            begin_search(s);
            s.focus(Focus::Menu("query"))
        }
        TimelineMsg::Focus(id) => t.reveal = Some(id),
        TimelineMsg::Hide => {
            t.close();
            s.held = None;
            t.hidden = !t.hidden
        }
        TimelineMsg::Fold(path) => {
            t.close();
            let f = &mut s.settings.prefs.folded;
            if f.contains(&path) {
                f.retain(|p| p != &path)
            } else {
                f.push(path)
            }
            s.save_settings = true
        }
        TimelineMsg::FoldThread(id) => {
            t.close();
            let folded = &mut s.settings.prefs.folded_threads;
            if !folded.remove(&id) {
                folded.insert(id);
            }
            s.save_settings = true
        }
        TimelineMsg::Start(path) => {
            s.page.launch = Some(path);
            s.update(Msg::New)
        }
        TimelineMsg::More(id) => {
            t.close();
            t.menu = Some(id);
            s.focus(Focus::Menu("pin"))
        }
        TimelineMsg::Arrange(id, beside, after) => arrange_pin(s, id, beside, after),
        TimelineMsg::Width(width) => t.width = Some(width.round().clamp(200., 360.)),
        TimelineMsg::KeepWidth => {
            if let Some(width) = t.width.take() {
                s.settings.appearance.sidebar_width = width as u64;
                s.save_settings = true
            }
        }
        TimelineMsg::Pin => {
            let tab = s.tabs.menu.take().and_then(|m| m.thread);
            let Some(id) = tab.or(t.menu) else { return };
            t.close();
            let Some(i) = s.stage.find(id) else { return };
            let item = &mut s.stage.threads[i];
            item.pinned = !item.pinned;
            if !item.pinned {
                s.inbox.offer(Undo {
                    id,
                    action: PutAway::Unpinned,
                    before: Inbox::default(),
                })
            } else if s.inbox.undo.is_some_and(|u| u.action == PutAway::Unpinned) {
                s.inbox.forget(id)
            }
            s.stage.saves.push(id)
        }
        TimelineMsg::Rename => {
            let tab = s.tabs.menu.take().and_then(|m| m.thread);
            let Some(id) = tab.or(t.menu) else { return };
            t.close();
            let Some(i) = s.stage.find(id) else { return };
            t.in_tab = tab.is_some();
            if !t.in_tab {
                t.hidden = false;
                t.reveal = Some(id);
            }
            t.renaming = Some(id);
            t.field.clone_from(&s.stage.threads[i].title);
            let target = if t.in_tab {
                Focus::Tab(id)
            } else {
                Focus::Thread(id, true)
            };
            s.focus(target)
        }
        TimelineMsg::Edit(change) => t.field = change,
        TimelineMsg::Save => {
            let Some(id) = t.renaming.take() else { return };
            let title = t.field.trim();
            if !title.is_empty()
                && let Some(i) = s.stage.find(id)
            {
                s.stage.threads[i].title = title.into();
                s.stage.saves.push(id)
            }
            if take(&mut t.in_tab) {
                s.focus(Focus::Tab(id))
            } else {
                t.reveal = Some(id);
                s.focus(Focus::Thread(id, false))
            }
        }
        TimelineMsg::Export => {
            t.exporting = t.menu;
            t.close()
        }
        TimelineMsg::Delete => {
            let Some(id) = t.menu else { return };
            if s.stage.busy(id) {
                return;
            }
            if s.settings.prefs.confirm_delete || s.has_thread_edits(id) {
                s.timeline.confirm = true;
                s.focus(Focus::Menu("cancel"))
            } else {
                s.timeline.deleting = Some(id);
                s.timeline.close()
            }
        }
        TimelineMsg::Confirm => {
            if t.confirm {
                t.deleting = t.menu;
                t.close()
            }
        }
        TimelineMsg::Number(n) => {
            if let Some(&i) = timeline(s).get(n) {
                let id = s.stage.threads[i].id;
                s.send(Msg::Open(id));
                s.send(Msg::Timeline(TimelineMsg::Focus(id)))
            }
        }
        TimelineMsg::Next(forward) => {
            let rows = timeline(s);
            if rows.is_empty() {
                return;
            }
            let at = rows
                .iter()
                .position(|&i| Some(s.stage.threads[i].id) == s.current)
                .map_or(if forward { 0 } else { rows.len() - 1 }, |k| {
                    cycle(k, rows.len(), forward)
                });
            s.send(Msg::Open(s.stage.threads[rows[at]].id))
        }
    }
}
